//! Updates. Folio asks GitHub for its newest release. On Linux and Windows it
//! can put the new version in place of its own executable (the file the app
//! menu launches), so the next start runs it. On macOS and Android it opens
//! the download instead: a disk image or an APK has to be installed by hand.
//!
//! Everything slow happens on a background thread; the UI reads [`State`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where releases are published.
const REPO: &str = "HanielUlises/folio";

/// A published version.
#[derive(Clone, Debug)]
pub struct Release {
    /// "0.14.0" (no "v").
    pub version: String,
    /// The release's web page.
    pub page: String,
    /// The download for this system, if there is one: (file name, address).
    pub asset: Option<(String, String)>,
}

#[derive(Clone, Debug)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing(Release),
    /// Installed; it runs from the next start.
    Installed(Release),
    Failed(String),
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
}

impl Default for Updater {
    fn default() -> Self {
        Self { state: Arc::new(Mutex::new(State::Idle)) }
    }
}

impl Updater {
    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or(State::Idle)
    }

    fn set(&self, s: State) {
        if let Ok(mut g) = self.state.lock() {
            *g = s;
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state(), State::Checking | State::Installing(_))
    }

    /// Ask GitHub for the newest release, in the background.
    pub fn check(&self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        self.set(State::Checking);
        let me = self.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let s = match latest() {
                Ok(r) if newer(&r.version, env!("CARGO_PKG_VERSION")) => State::Available(r),
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            me.set(s);
            ctx.request_repaint();
        });
    }

    /// Whether this system can put an update in place by itself.
    pub fn can_install(r: &Release) -> bool {
        cfg!(any(target_os = "linux", target_os = "windows")) && r.asset.is_some()
    }

    /// Download `r` and put it in place of the running executable.
    pub fn install(&self, ctx: &egui::Context, r: Release) {
        if self.busy() {
            return;
        }
        self.set(State::Installing(r.clone()));
        let me = self.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let s = match install(&r) {
                Ok(()) => State::Installed(r),
                Err(e) => State::Failed(e),
            };
            me.set(s);
            ctx.request_repaint();
        });
    }
}

/// Is version `a` newer than `b`? ("0.14.0" > "0.13.4")
pub fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect() };
    let (a, b) = (parse(a), parse(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The download meant for this system, among a release's files.
fn pick_asset(names: &[(String, String)]) -> Option<(String, String)> {
    let want = |n: &str| -> bool {
        if cfg!(target_os = "android") {
            n.ends_with(".apk")
        } else if cfg!(target_os = "windows") {
            n.ends_with(".exe")
        } else if cfg!(target_os = "macos") {
            n.ends_with(".dmg")
        } else {
            n.contains("linux") && n.contains(std::env::consts::ARCH) && n.ends_with(".tar.gz")
        }
    };
    names.iter().find(|(n, _)| want(n)).cloned()
}

#[cfg(feature = "update")]
fn latest() -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = ureq::get(&url)
        .set("User-Agent", "Folio-updater")
        .set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(20))
        .call()
        .map_err(|e| net_error(&e))?;
    let v: serde_json::Value = serde_json::from_reader(resp.into_reader()).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().ok_or("no version in the reply")?;
    let page = v["html_url"].as_str().unwrap_or_default().to_string();
    let names: Vec<(String, String)> = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| Some((x["name"].as_str()?.to_string(), x["browser_download_url"].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Ok(Release { version: tag.trim_start_matches('v').to_string(), page, asset: pick_asset(&names) })
}

#[cfg(not(feature = "update"))]
fn latest() -> Result<Release, String> {
    let _ = (REPO, pick_asset as fn(&[(String, String)]) -> Option<(String, String)>);
    Err(crate::i18n::tr("This build of Folio doesn't check for updates.").to_string())
}

#[cfg(feature = "update")]
fn net_error(e: &ureq::Error) -> String {
    use crate::i18n::tr;
    // The cause (no permission, DNS, TLS…) goes to the log: logcat on Android,
    // stderr on desktop.
    log::warn!("update check failed: {e}");
    eprintln!("Folio: update check failed: {e}");
    match e {
        ureq::Error::Status(code, _) => format!("{} ({code})", tr("The update server didn't answer")),
        ureq::Error::Transport(_) => tr("Couldn't reach the update server. Are you online?").to_string(),
    }
}

/// Download a release's file to `dest`.
#[cfg(feature = "update")]
fn download(url: &str, dest: &Path) -> Result<(), String> {
    let resp = ureq::get(url)
        .set("User-Agent", "Folio-updater")
        .timeout(std::time::Duration::from_secs(300))
        .call()
        .map_err(|e| net_error(&e))?;
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    std::io::copy(&mut resp.into_reader(), &mut file).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(feature = "update"))]
fn download(_url: &str, _dest: &Path) -> Result<(), String> {
    Err(crate::i18n::tr("This build of Folio doesn't check for updates.").to_string())
}

/// The running executable and the folder it's in. A build run from Cargo's
/// target folder is a development build and isn't replaced.
fn own_exe() -> Result<(PathBuf, PathBuf), String> {
    use crate::i18n::tr;
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no folder")?.to_path_buf();
    if is_dev_build(&exe) {
        return Err(tr("This is a development build, so it isn't replaced.").to_string());
    }
    Ok((exe, dir))
}

/// Anything under a Cargo project's target folder (builds, tests).
pub fn is_dev_build(exe: &Path) -> bool {
    exe.ancestors().any(|a| a.file_name().is_some_and(|n| n == "target") && a.parent().is_some_and(|p| p.join("Cargo.toml").is_file()))
}

/// Put release `r` in place of the running executable.
fn install(r: &Release) -> Result<(), String> {
    use crate::i18n::tr;
    use crate::trf;
    let Some((name, url)) = &r.asset else { return Err(tr("There's no download for this system.").to_string()) };
    let (exe, dir) = own_exe()?;
    // Work next to the executable, so the final step is a rename on the
    // same disk (all or nothing).
    let work = dir.join(".folio-update");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|_| trf!("Folio can't update itself in {dir}. Download it from the release page.", dir = dir.display()))?;
    let result = (|| {
        let file = work.join(name);
        download(url, &file)?;
        if name.ends_with(".tar.gz") {
            // Linux: folio/folio and folio/libpdfium.so.
            let ok = std::process::Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&work).status().is_ok_and(|s| s.success());
            if !ok {
                return Err(tr("Couldn't unpack the update.").to_string());
            }
            let new_exe = work.join("folio").join("folio");
            if !new_exe.is_file() {
                return Err(tr("Couldn't unpack the update.").to_string());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&new_exe, std::fs::Permissions::from_mode(0o755));
            }
            // The library beside the executable goes too, so the two match.
            let lib = dir.join("libpdfium.so");
            let new_lib = work.join("folio").join("libpdfium.so");
            if lib.exists() && new_lib.is_file() {
                std::fs::rename(&new_lib, &lib).map_err(|e| e.to_string())?;
            }
            // Replacing a running executable is fine on Linux: the old one
            // keeps running from the file it opened.
            std::fs::rename(&new_exe, &exe).map_err(|e| e.to_string())?;
        } else if name.ends_with(".exe") {
            // Windows won't overwrite a running executable, but renames it.
            let old = exe.with_extension("old.exe");
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
            if let Err(e) = std::fs::rename(&file, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(e.to_string());
            }
        } else {
            return Err(tr("There's no download for this system.").to_string());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Remove what an update on Windows left behind (the previous executable).
pub fn clean_up() {
    if let Ok((exe, _)) = own_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    }
}

/// What a restart brings back: where the main window was and how, and the
/// documents that were in windows of their own (id, path, name).
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Comeback {
    /// The main window's place on the screen and its inside size, in points:
    /// `[x, y, width, height]`.
    pub rect: Option<[f32; 4]>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub windows: Vec<(String, String, String)>,
}

/// A restart waiting for this copy to close.
static RESTART: Mutex<Option<Comeback>> = Mutex::new(None);

/// Start the newly installed Folio once this copy has closed, bringing back
/// `back`. False (and nothing is closed) when there is nothing to start.
pub fn restart_after_exit(back: Comeback) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if !live_path(exe).is_file() {
        return false;
    }
    // Windows lets only the window in front give the front to another
    // program: this one is in front now, and the new copy will need it.
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        // SAFETY: a plain Win32 call; ASFW_ANY (all bits set) lets whichever
        // process comes next take the front.
        unsafe {
            AllowSetForegroundWindow(u32::MAX);
        }
    }
    if let Ok(mut r) = RESTART.lock() {
        *r = Some(back);
    }
    true
}

/// This copy has closed (its window, its library saved): start the new one,
/// if a restart is waiting. The new copy waits for this one to be gone (see
/// `instance::wait_gone`), then comes back where this one was.
pub fn finish_restart() {
    let Some(back) = RESTART.lock().ok().and_then(|mut r| r.take()) else { return };
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new(live_path(exe));
    cmd.env("FOLIO_RESTARTED", "1").env("FOLIO_COMEBACK", serde_json::to_string(&back).unwrap_or_default());
    // The launch tokens this copy was started with are spent; a stale one
    // can keep the new window from coming forward.
    cmd.env_remove("DESKTOP_STARTUP_ID").env_remove("XDG_ACTIVATION_TOKEN");
    if let Err(e) = cmd.spawn() {
        log::error!("restart failed: {e}");
    }
}

/// What the copy before this one asked to bring back, if this copy was
/// started by a restart. Read once; later launches don't inherit it.
pub fn comeback() -> Option<Comeback> {
    static BACK: std::sync::OnceLock<Option<Comeback>> = std::sync::OnceLock::new();
    BACK.get_or_init(|| {
        let v = std::env::var("FOLIO_COMEBACK").ok()?;
        std::env::remove_var("FOLIO_COMEBACK");
        serde_json::from_str(&v).ok()
    })
    .clone()
}

/// Once the update has replaced the running file, Linux names it
/// "…/folio (deleted)". The new copy sits at the plain path.
fn live_path(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => PathBuf::from(s),
        None => exe,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        assert!(newer("0.14.0", "0.13.4"));
        assert!(newer("v1.0.0", "0.99.9"));
        assert!(newer("0.13.10", "0.13.9"));
        assert!(!newer("0.13.4", "0.13.4"));
        assert!(!newer("0.13.3", "0.13.4"));
    }

    #[test]
    fn comeback_survives_the_trip() {
        let b = Comeback { rect: Some([10.0, 20.0, 1200.0, 800.0]), maximized: true, fullscreen: false, windows: vec![("a".into(), "/x/a b.pdf".into(), "A “b”".into())] };
        let s = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Comeback>(&s).unwrap(), b);
    }

    #[test]
    fn restarts_the_replaced_file() {
        assert_eq!(live_path(PathBuf::from("/a/folio (deleted)")), PathBuf::from("/a/folio"));
        assert_eq!(live_path(PathBuf::from("/a/folio")), PathBuf::from("/a/folio"));
    }

    #[test]
    fn picks_this_systems_download() {
        let names: Vec<(String, String)> = ["folio-0.14.0.apk", "folio-linux-x86_64.tar.gz", "folio-macos-universal.dmg", "folio.exe"]
            .iter()
            .map(|n| (n.to_string(), format!("https://example.com/{n}")))
            .collect();
        let got = pick_asset(&names).map(|(n, _)| n);
        if cfg!(target_os = "linux") && std::env::consts::ARCH == "x86_64" {
            assert_eq!(got.as_deref(), Some("folio-linux-x86_64.tar.gz"));
        }
    }
}
