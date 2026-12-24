//! The few things that differ between desktop and Android: choosing files,
//! file-access permission, the on-screen keyboard and documents handed over by
//! other apps.
//!
//! On desktops, files are chosen with the system's native dialogs. Android has
//! no such dialog for a native app, so Folio shows its own file browser
//! (`app::FileBrowser`) over shared storage, which needs the "All files access"
//! permission.

use crate::i18n::tr;
use std::path::{Path, PathBuf};

/// True when Folio picks files with its own browser rather than native
/// dialogs: always on Android; on desktops when `FOLIO_BUILTIN_PICKER` is set
/// (handy for trying the touch UI).
pub fn builtin_picker() -> bool {
    cfg!(target_os = "android") || std::env::var_os("FOLIO_BUILTIN_PICKER").is_some()
}

/// True on a phone or tablet: use the touch layout.
pub fn is_mobile() -> bool {
    is_phone() || COMPACT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Running on a phone (or previewing one with `FOLIO_MOBILE=1`), as opposed
/// to a desktop window that is merely narrow enough for the touch layout.
pub fn is_phone() -> bool {
    cfg!(target_os = "android") || std::env::var_os("FOLIO_MOBILE").is_some()
}

static COMPACT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A desktop window too narrow for the desktop layout (a laptop turned
/// upright, a window tiled to a third of the screen) uses the touch layout.
pub fn set_compact(on: bool) {
    COMPACT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Where the file browser starts.
pub fn storage_root() -> PathBuf {
    if cfg!(target_os = "android") {
        PathBuf::from("/storage/emulated/0")
    } else {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
    }
}

/// Shortcuts shown at the top of the file browser: `(label, folder)`.
pub fn quick_places() -> Vec<(&'static str, PathBuf)> {
    let root = storage_root();
    let mut v = vec![(tr("Downloads"), root.join("Download")), (tr("Documents"), root.join("Documents"))];
    if !cfg!(target_os = "android") {
        v[0].1 = dirs::download_dir().unwrap_or_else(|| root.join("Downloads"));
        v[1].1 = dirs::document_dir().unwrap_or_else(|| root.join("Documents"));
    }
    v.push((if cfg!(target_os = "android") { tr("Phone") } else { tr("Home") }, root));
    v.retain(|(_, p)| p.is_dir());
    v
}

// ── Native dialogs (desktop) ─────────────────────────────────────────────────

/// A file dialog that shows the documents Folio reads (PDF, EPUB, DjVu),
/// all together first, then each kind on its own.
#[cfg(not(target_os = "android"))]
fn documents_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new()
        .add_filter(tr("Documents"), &["pdf", "epub", "djvu", "djv", "PDF", "EPUB", "DJVU", "DJV"])
        .add_filter("PDF", &["pdf"])
        .add_filter("EPUB", &["epub"])
        .add_filter("DjVu", &["djvu", "djv"])
}

#[cfg(not(target_os = "android"))]
pub fn pick_pdf() -> Option<PathBuf> {
    documents_dialog().pick_file()
}

#[cfg(not(target_os = "android"))]
pub fn pick_pdfs() -> Option<Vec<PathBuf>> {
    documents_dialog().pick_files()
}

/// Ask where to save a file. `ext` is the extension without a dot.
#[cfg(not(target_os = "android"))]
pub fn save_as(name: &str, kind: &str, ext: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().add_filter(kind, &[ext]).set_file_name(name);
    if let Some(dir) = dir {
        d = d.set_directory(dir);
    }
    d.save_file()
}

#[cfg(not(target_os = "android"))]
pub fn pick_json() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file()
}

// ── Android ──────────────────────────────────────────────────────────────────

#[cfg(target_os = "android")]
pub fn pick_pdf() -> Option<PathBuf> {
    None
}

#[cfg(target_os = "android")]
pub fn pick_pdfs() -> Option<Vec<PathBuf>> {
    None
}

/// No save dialog on Android: save next to `dir` (or in Downloads) under a
/// name that doesn't overwrite anything.
#[cfg(target_os = "android")]
pub fn save_as(name: &str, _kind: &str, _ext: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let dir = dir.map(Path::to_path_buf).unwrap_or_else(|| storage_root().join("Download"));
    Some(unique_path(&dir, name))
}

#[cfg(target_os = "android")]
pub fn pick_json() -> Option<PathBuf> {
    None
}

/// `dir/name`, or `dir/name (2)` … if that is taken.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let mut out = dir.join(name);
    let mut n = 2;
    while out.exists() {
        out = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    out
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use winit::platform::android::activity::AndroidApp;

    pub static APP: OnceLock<AndroidApp> = OnceLock::new();

    /// Run `f` with a JNI environment and the activity. Any Java exception is
    /// cleared and reported as `None`.
    pub fn with_env<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<R>) -> Option<R> {
        let ctx = ndk_context::android_context();
        // SAFETY: android-activity initialises ndk-context with the process's
        // JavaVM before `android_main` runs, and the activity handle stays
        // valid for the life of the app.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        // Prefer the Activity itself (needed for startActivity and
        // moveTaskToBack); ndk-context only offers the application context.
        let raw = APP.get().map(|a| a.activity_as_ptr()).unwrap_or(ctx.context());
        let activity = unsafe { JObject::from_raw(raw.cast()) };
        let mut guard = vm.attach_current_thread().ok()?;
        let env: &mut JNIEnv = &mut guard;
        let r = f(env, &activity);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        r.ok()
    }

    pub fn string(env: &mut JNIEnv, o: JObject) -> jni::errors::Result<String> {
        if o.is_null() {
            return Ok(String::new());
        }
        Ok(env.get_string(&JString::from(o))?.into())
    }

    /// The document another app asked Folio to open ("Open with"), copied into
    /// the cache when it is only reachable through a content:// address. Each
    /// request is handed out once: the intent is cleared after reading it.
    pub fn take_view_intent() -> Option<PathBuf> {
        with_env(|env, act| {
            let intent = env.call_method(act, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
            if intent.is_null() {
                return Ok(None);
            }
            let uri = env.call_method(&intent, "getData", "()Landroid/net/Uri;", &[])?.l()?;
            if uri.is_null() {
                return Ok(None);
            }
            // Read once. FolioActivity (android/java) puts the next "Open
            // with" here when Folio is already running.
            let empty = env.new_object("android/content/Intent", "()V", &[])?;
            env.call_method(act, "setIntent", "(Landroid/content/Intent;)V", &[JValue::Object(&empty)])?;
            let scheme = env.call_method(&uri, "getScheme", "()Ljava/lang/String;", &[])?.l()?;
            let scheme = string(env, scheme)?;
            if scheme == "file" {
                let p = env.call_method(&uri, "getPath", "()Ljava/lang/String;", &[])?.l()?;
                return Ok(Some(PathBuf::from(string(env, p)?)));
            }
            let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
            // The name the other app shows ("Notes.pdf"), not the address's
            // last part (often a number).
            let shown = display_name(env, &resolver, &uri).unwrap_or_default();
            let seg = if shown.is_empty() {
                let seg = env.call_method(&uri, "getLastPathSegment", "()Ljava/lang/String;", &[])?.l()?;
                string(env, seg)?
            } else {
                shown
            };
            let mut name: String = seg
                .rsplit(['/', ':'])
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !matches!(c, '/' | '\\' | '\0'))
                .collect();
            if name.is_empty() {
                name = "document".into();
            }
            let named = crate::doc::Kind::by_name(std::path::Path::new(&name));
            let input = env
                .call_method(&resolver, "openInputStream", "(Landroid/net/Uri;)Ljava/io/InputStream;", &[JValue::Object(&uri)])?
                .l()?;
            let buf = env.new_byte_array(1 << 16)?;
            let mut chunk = vec![0i8; 1 << 16];
            let mut bytes = Vec::new();
            loop {
                let n = env.call_method(&input, "read", "([B)I", &[JValue::Object(&buf)])?.i()?;
                if n < 0 {
                    break;
                }
                let n = n as usize;
                env.get_byte_array_region(&buf, 0, &mut chunk[..n])?;
                bytes.extend(chunk[..n].iter().map(|&b| b as u8));
            }
            env.call_method(&input, "close", "()V", &[])?;
            // The name must say what the file is (PDF, EPUB or DjVu): by
            // its contents when the name doesn't.
            if named.is_none() {
                let kind = crate::doc::Kind::sniff(&bytes[..bytes.len().min(64)]).unwrap_or(crate::doc::Kind::Pdf);
                name.push('.');
                name.push_str(kind.ext());
            }
            let dir = crate::paths::cache_dir().join("incoming");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(name);
            Ok(std::fs::write(&path, bytes).ok().map(|_| path))
        })
        .flatten()
    }

    /// A content:// document's display name, from its provider.
    fn display_name(env: &mut JNIEnv, resolver: &JObject, uri: &JObject) -> jni::errors::Result<String> {
        let null = JObject::null();
        let cursor = env
            .call_method(
                resolver,
                "query",
                "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
                &[JValue::Object(uri), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)],
            )?
            .l()?;
        if cursor.is_null() {
            return Ok(String::new());
        }
        let mut name = String::new();
        if env.call_method(&cursor, "moveToFirst", "()Z", &[])?.z()? {
            let col = env.new_string("_display_name")?;
            let i = env.call_method(&cursor, "getColumnIndex", "(Ljava/lang/String;)I", &[JValue::Object(&col)])?.i()?;
            if i >= 0 {
                let s = env.call_method(&cursor, "getString", "(I)Ljava/lang/String;", &[JValue::Int(i)])?.l()?;
                name = string(env, s)?;
            }
        }
        env.call_method(&cursor, "close", "()V", &[])?;
        Ok(name)
    }
}

/// Remember the Android app handle (for the soft keyboard).
#[cfg(target_os = "android")]
pub fn set_android_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = android::APP.set(app);
}

/// The document another app asked Folio to open, if any.
#[cfg(target_os = "android")]
pub fn take_view_intent() -> Option<PathBuf> {
    android::take_view_intent()
}

/// Whether Folio may read PDFs in shared storage. Always true on desktops.
/// Height of the on-screen keyboard in physical pixels (0 when hidden).
/// Asked at most every 100 ms: it is read every frame.
pub fn keyboard_px() -> f32 {
    #[cfg(target_os = "android")]
    {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<Option<(Instant, f32)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, px)) = *last {
            if at.elapsed() < Duration::from_millis(100) {
                return px;
            }
        }
        let px = android::with_env(|env, act| {
            use jni::objects::JValue;
            let win = env.call_method(act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
            let decor = env.call_method(&win, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
            let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
            if insets.is_null() {
                return Ok(0.0);
            }
            let ime = env.call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[])?.i()?;
            let r = env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(ime)])?.l()?;
            Ok(env.get_field(&r, "bottom", "I")?.i()? as f32)
        })
        .unwrap_or(0.0);
        *last = Some((Instant::now(), px));
        px
    }
    #[cfg(not(target_os = "android"))]
    0.0
}

/// The system language as a BCP 47 tag ("es-MX", "en-US").
pub fn locale() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        android::with_env(|env, _| {
            let l = env.call_static_method("java/util/Locale", "getDefault", "()Ljava/util/Locale;", &[])?.l()?;
            let tag = env.call_method(&l, "toLanguageTag", "()Ljava/lang/String;", &[])?.l()?;
            android::string(env, tag)
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        sys_locale::get_locale()
    }
}

pub fn has_file_access() -> bool {
    #[cfg(target_os = "android")]
    {
        android::with_env(|env, _| env.call_static_method("android/os/Environment", "isExternalStorageManager", "()Z", &[])?.z())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "android"))]
    true
}

/// Open a web address in the default browser.
pub fn open_url(url: &str) {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        android::with_env(|env, act| {
            let s = env.new_string(url)?;
            let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&s)])?.l()?;
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)])?;
            env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
            Ok(())
        });
    }
    // On Windows, `explorer.exe <url>` launches the default browser with the URL
    // intact. `cmd /C start` would split the OAuth URL on its many `&` chars.
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// A profile of an installed Chromium-family browser (Chrome, Brave, Edge…),
/// so a link can open in the one the person is signed into.
#[cfg(feature = "drive")]
#[derive(Clone, Debug)]
pub struct BrowserProfile {
    /// "Chrome", "Brave", …
    pub browser: &'static str,
    /// The profile's own name, as the browser shows it.
    pub name: String,
    /// The Google account signed into it, if any.
    pub email: String,
    /// The profile folder, passed as `--profile-directory`.
    dir: String,
    /// Seconds since the epoch the profile was last in use.
    active: f64,
    /// How to start this browser (program and arguments before the profile).
    launch: Vec<String>,
}

/// Profiles of the installed Chromium-family browsers, most recently used
/// first. Empty on phones.
#[cfg(feature = "drive")]
pub fn browser_profiles() -> Vec<BrowserProfile> {
    #[cfg(target_os = "android")]
    return Vec::new();
    #[cfg(not(target_os = "android"))]
    {
        let mut out = Vec::new();
        for (browser, data, launch) in browsers() {
            let Ok(text) = std::fs::read_to_string(data.join("Local State")) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let Some(cache) = v["profile"]["info_cache"].as_object() else { continue };
            for (dir, info) in cache {
                out.push(BrowserProfile {
                    browser,
                    name: crate::model::one_line(info["name"].as_str().unwrap_or(dir)),
                    email: info["user_name"].as_str().unwrap_or_default().to_string(),
                    dir: dir.clone(),
                    active: info["active_time"].as_f64().unwrap_or(0.0),
                    launch: launch.clone(),
                });
            }
        }
        out.sort_by(|a, b| b.active.total_cmp(&a.active));
        out
    }
}

/// Installed Chromium-family browsers: name, user-data folder, launch command.
#[cfg(feature = "drive")]
#[cfg(not(target_os = "android"))]
fn browsers() -> Vec<(&'static str, std::path::PathBuf, Vec<String>)> {
    use std::path::PathBuf;
    let mut found = Vec::new();
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let on_path = |names: &[&str]| -> Option<String> {
            let path = std::env::var_os("PATH")?;
            names.iter().find_map(|n| std::env::split_paths(&path).map(|d| d.join(n)).find(|p| p.is_file()).map(|p| p.display().to_string()))
        };
        let list: [(&str, &str, &[&str]); 5] = [
            ("Chrome", "google-chrome", &["google-chrome-stable", "google-chrome"]),
            ("Chromium", "chromium", &["chromium", "chromium-browser"]),
            ("Brave", "BraveSoftware/Brave-Browser", &["brave-browser", "brave"]),
            ("Edge", "microsoft-edge", &["microsoft-edge-stable", "microsoft-edge"]),
            ("Vivaldi", "vivaldi", &["vivaldi-stable", "vivaldi"]),
        ];
        for (name, cfg, exes) in list {
            if let Some(exe) = on_path(exes) {
                found.push((name, home.join(".config").join(cfg), vec![exe]));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let list = [
            ("Chrome", "Google/Chrome", "Google Chrome"),
            ("Chromium", "Chromium", "Chromium"),
            ("Brave", "BraveSoftware/Brave-Browser", "Brave Browser"),
            ("Edge", "Microsoft Edge", "Microsoft Edge"),
            ("Vivaldi", "Vivaldi", "Vivaldi"),
        ];
        for (name, data, app) in list {
            if PathBuf::from(format!("/Applications/{app}.app")).exists() {
                let launch = ["open", "-na", app, "--args"].map(String::from).to_vec();
                found.push((name, home.join("Library/Application Support").join(data), launch));
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let local = env("LOCALAPPDATA").unwrap_or_default();
        let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(|k| env(k)).collect();
        let list = [
            ("Chrome", r"Google\Chrome", r"Google\Chrome\Application\chrome.exe"),
            ("Chromium", r"Chromium", r"Chromium\Application\chrome.exe"),
            ("Brave", r"BraveSoftware\Brave-Browser", r"BraveSoftware\Brave-Browser\Application\brave.exe"),
            ("Edge", r"Microsoft\Edge", r"Microsoft\Edge\Application\msedge.exe"),
            ("Vivaldi", r"Vivaldi", r"Vivaldi\Application\vivaldi.exe"),
        ];
        for (name, data, exe) in list {
            if let Some(exe) = roots.iter().map(|r| r.join(exe)).find(|p| p.is_file()) {
                found.push((name, local.join(data).join("User Data"), vec![exe.display().to_string()]));
            }
        }
    }
    found
}

/// Open a web address in one particular browser profile.
#[cfg(feature = "drive")]
pub fn open_url_in(url: &str, profile: &BrowserProfile) {
    #[cfg(not(target_os = "android"))]
    {
        let (prog, args) = profile.launch.split_first().expect("launch command");
        let spawned = std::process::Command::new(prog)
            .args(args)
            .arg(format!("--profile-directory={}", profile.dir))
            .arg(url)
            .spawn();
        if spawned.is_err() {
            open_url(url);
        }
    }
    #[cfg(target_os = "android")]
    {
        let _ = profile;
        open_url(url);
    }
}

/// Open the system screen where the user can grant "All files access".
pub fn request_file_access() {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        android::with_env(|env, act| {
            let pkg = env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
            let pkg = android::string(env, pkg)?;
            let uri_s = env.new_string(format!("package:{pkg}"))?;
            let uri = env
                .call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&uri_s)])?
                .l()?;
            let action = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
            let intent = env.new_object(
                "android/content/Intent",
                "(Ljava/lang/String;Landroid/net/Uri;)V",
                &[JValue::Object(&action), JValue::Object(&uri)],
            )?;
            env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
            Ok(())
        });
    }
}

/// Height in physical pixels of the system bars Folio must not draw under:
/// `(status bar at the top, navigation bar at the bottom)`. Zero on desktops.
pub fn system_bar_px() -> (f32, f32) {
    #[cfg(target_os = "android")]
    {
        use std::sync::OnceLock;
        static BARS: OnceLock<(f32, f32)> = OnceLock::new();
        *BARS.get_or_init(|| {
            let dimen = |name: &str| {
                android::with_env(|env, act| {
                    use jni::objects::JValue;
                    let res = env.call_method(act, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
                    let (n, t, p) = (env.new_string(name)?, env.new_string("dimen")?, env.new_string("android")?);
                    let id = env
                        .call_method(&res, "getIdentifier", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &[JValue::Object(&n), JValue::Object(&t), JValue::Object(&p)])?
                        .i()?;
                    if id == 0 {
                        return Ok(0);
                    }
                    env.call_method(&res, "getDimensionPixelSize", "(I)I", &[JValue::Int(id)])?.i()
                })
                .unwrap_or(0) as f32
            };
            (dimen("status_bar_height"), dimen("navigation_bar_height"))
        })
    }
    #[cfg(not(target_os = "android"))]
    (0.0, 0.0)
}

/// Open the system share sheet for a PDF (Android). `name` is what the
/// receiving app shows ("Notes.pdf"). False if it couldn't be opened, or on
/// desktops, which share by copying the file or showing it in its folder.
pub fn share(path: &Path, name: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        let path = path.to_string_lossy().into_owned();
        return android::with_env(|env, act| {
            let (p, n) = (env.new_string(path)?, env.new_string(name)?);
            env.call_method(act, "share", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&p), JValue::Object(&n)])?;
            Ok(())
        })
        .is_some();
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (path, name);
        false
    }
}

/// Hold the screen sideways (signing on a phone), or let it turn freely
/// again. No-op on desktops.
pub fn set_landscape(on: bool) {
    #[cfg(target_os = "android")]
    android::with_env(|env, act| {
        env.call_method(act, "setLandscape", "(Z)V", &[jni::objects::JValue::Bool(on as u8)])?;
        Ok(())
    });
    #[cfg(not(target_os = "android"))]
    let _ = on;
}

/// Page turns asked for with the volume buttons, not yet taken (+ forward).
static VOLUME_TURNS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// The UI's context, to wake it when a volume button is pressed while idle.
static WAKE: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// Remember the UI's context, so input from Java can wake it.
pub fn set_wake(ctx: &egui::Context) {
    let _ = WAKE.set(ctx.clone());
}

/// Android: a volume button was pressed in the reader (`dir` 1 for down,
/// the next page; -1 for up). Called from Java on its own thread.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn volume_key(dir: i32) {
    VOLUME_TURNS.fetch_add(dir.signum(), std::sync::atomic::Ordering::Relaxed);
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

/// The page turns asked for with the volume buttons since last asked.
pub fn take_volume_turns() -> i32 {
    VOLUME_TURNS.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// Android: whether the volume buttons turn pages (only while reading; the
/// rest of the time they change the volume, as everywhere).
pub fn set_volume_paging(on: bool) {
    #[cfg(target_os = "android")]
    android::with_env(|env, act| {
        env.call_method(act, "setVolumePaging", "(Z)V", &[jni::objects::JValue::Bool(on as u8)])?;
        Ok(())
    });
    #[cfg(not(target_os = "android"))]
    let _ = on;
    if !on {
        take_volume_turns();
    }
}

/// Android: keep the screen from dimming and locking (while reading).
pub fn set_keep_screen_on(on: bool) {
    #[cfg(target_os = "android")]
    android::with_env(|env, act| {
        env.call_method(act, "setKeepScreenOn", "(Z)V", &[jni::objects::JValue::Bool(on as u8)])?;
        Ok(())
    });
    #[cfg(not(target_os = "android"))]
    let _ = on;
}

/// Android: give the launcher icon the accent ("", "teal", "slate", "lavender" or "terracotta"). It
/// changes once Folio is left, when the launcher can redraw it.
pub fn set_launcher_icon(key: &str) {
    #[cfg(target_os = "android")]
    android::with_env(|env, act| {
        let k = env.new_string(key)?;
        env.call_method(act, "setLauncherIcon", "(Ljava/lang/String;)V", &[jni::objects::JValue::Object(&k)])?;
        Ok(())
    });
    #[cfg(not(target_os = "android"))]
    let _ = key;
}

/// Put a file on the clipboard, to paste into a chat, an email or a folder.
/// False if the system clipboard couldn't take it.
pub fn copy_file(path: &Path) -> bool {
    #[cfg(not(target_os = "android"))]
    {
        use std::sync::{Mutex, OnceLock};
        // Kept for the life of the app: on X11 the clipboard is served by
        // whoever owns it, so it must not go away after copying.
        static CLIP: OnceLock<Option<Mutex<arboard::Clipboard>>> = OnceLock::new();
        let Some(clip) = CLIP.get_or_init(|| arboard::Clipboard::new().ok().map(Mutex::new)) else { return false };
        let Ok(path) = path.canonicalize() else { return false };
        let Ok(mut clip) = clip.lock() else { return false };
        clip.set().file_list(&[path]).is_ok()
    }
    #[cfg(target_os = "android")]
    {
        let _ = path;
        false
    }
}

/// Open the folder holding a file in the system file manager, with the file
/// selected where the system allows it.
pub fn show_in_folder(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        let _ = std::process::Command::new("explorer").arg(arg).spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    {
        // The freedesktop file-manager interface selects the file (Files,
        // Dolphin, Nemo, Thunar…); without it, open the folder.
        let uri = format!("file://{}", uri_escape(&path.to_string_lossy()));
        let shown = std::process::Command::new("gdbus")
            .args(["call", "--session", "--dest", "org.freedesktop.FileManager1", "--object-path", "/org/freedesktop/FileManager1", "--method", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("['{uri}']"))
            .arg("")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !shown {
            if let Some(dir) = path.parent() {
                let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
            }
        }
    }
    #[cfg(target_os = "android")]
    let _ = path;
}

/// Percent-encode a path for a file:// address.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn uri_escape(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Send the app to the background (Back on the home screen).
pub fn move_to_background() {
    #[cfg(target_os = "android")]
    android::with_env(|env, act| {
        env.call_method(act, "moveTaskToBack", "(Z)Z", &[jni::objects::JValue::Bool(1)])?;
        Ok(())
    });
}

/// Show or hide the on-screen keyboard (Android; no-op elsewhere).
pub fn set_keyboard(show: bool) {
    #[cfg(target_os = "android")]
    if let Some(app) = android::APP.get() {
        if show {
            app.show_soft_input(true);
        } else {
            app.hide_soft_input(true);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = show;
}

#[cfg(test)]
mod tests {
    #[test]
    fn volume_buttons_add_up_and_are_taken_once() {
        super::take_volume_turns();
        super::volume_key(1);
        super::volume_key(1);
        super::volume_key(-1);
        assert_eq!(super::take_volume_turns(), 1);
        assert_eq!(super::take_volume_turns(), 0);
        // Leaving the reader forgets presses not yet used.
        super::volume_key(-1);
        super::set_volume_paging(false);
        assert_eq!(super::take_volume_turns(), 0);
    }
}
