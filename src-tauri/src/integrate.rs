//! First-run desktop integration.
//!
//! Registers Folio with the OS application menu so it can be found and launched
//! by name, without any separate installer — the moment the extracted binary is
//! run once, it shows up. Best-effort, idempotent and per-user (no elevation).
//!
//! On Windows it only registers the name (App Paths), not a shortcut: see
//! `windows_register`.
//!
//! macOS is deliberately a no-op: Spotlight and Launchpad index `.app` bundles,
//! so dragging `Folio.app` to /Applications *is* the registration. See
//! `scripts/bundle-macos.sh`, which builds that bundle.

#[cfg(any(all(unix, not(any(target_os = "macos", target_os = "android"))), target_os = "windows"))]
use std::path::Path;

/// Register the app in the OS launcher if not already done. Safe to call every
/// startup: it only writes when something is missing or has changed.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn ensure_registered() {
    let Ok(exe) = std::env::current_exe() else { return };
    // A development build registers only where Folio isn't installed, so
    // running it doesn't take over the launcher of the installed copy.
    let dev = crate::update::is_dev_build(&exe.canonicalize().unwrap_or_else(|_| exe.clone()));
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    linux_register(&exe, dev);
    #[cfg(target_os = "windows")]
    windows_register(&exe, dev);
    let _ = (exe, dev);
}

/// Write `bytes` to `path` when absent or different (icon upgrades, another
/// accent). Returns whether it wrote.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn write_if_changed(path: &Path, bytes: &[u8]) -> bool {
    if std::fs::read(path).is_ok_and(|b| b == bytes) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, bytes).is_ok()
}

/// Install the launcher icons (Linux: hicolor PNGs under `~/.local/share`),
/// each passed through `paint` first: the app gives them its accent colour
/// (`app/accent.rs`). Called by the app at start-up and when the accent
/// changes, so it only writes what differs. Windows and macOS take the
/// launcher icon from the executable or the bundle: a no-op there.
#[cfg_attr(not(all(unix, not(any(target_os = "macos", target_os = "android")))), allow(unused_variables))]
pub fn launcher_icons(paint: &dyn Fn(&'static [u8]) -> std::borrow::Cow<'static, [u8]>) {
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    {
        let Some(data) = dirs::data_dir() else { return };
        let hicolor = data.join("icons").join("hicolor");
        let icons: [(&str, &'static [u8]); 3] = [
            ("128x128/apps/folio.png", include_bytes!("../icons/128x128.png")),
            ("256x256/apps/folio.png", include_bytes!("../icons/128x128@2x.png")),
            ("32x32/apps/folio.png", include_bytes!("../icons/32x32.png")),
        ];
        let mut wrote = false;
        for (rel, png) in icons {
            wrote |= write_if_changed(&hicolor.join(rel), &paint(png));
        }
        // GTK ignores a cache older than the icons, but refresh one if it is
        // there, so menus and docks pick the new icon up sooner.
        if wrote && hicolor.join("icon-theme.cache").exists() {
            let _ = std::process::Command::new("gtk-update-icon-cache").args(["-f", "-t", "-q"]).arg(&hicolor).spawn();
        }
    }
}

/// Install a `.desktop` entry and hicolor icons under `~/.local/share`.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
fn linux_register(exe: &Path, dev: bool) {
    let Some(data) = dirs::data_dir() else { return };
    let exec = exe.display().to_string();
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=Folio\n\
         GenericName=PDF Reader\n\
         Comment=PDF reader and library manager\n\
         Exec=\"{exec}\" %f\n\
         Icon=folio\n\
         Terminal=false\n\
         Categories=Office;Viewer;\n\
         MimeType=application/pdf;application/epub+zip;image/vnd.djvu;image/x-djvu;\n\
         StartupWMClass=folio\n\
         Keywords=PDF;EPUB;DjVu;ebook;reader;library;documents;\n"
    );
    let desktop = data.join("applications").join("folio.desktop");
    if dev && desktop.exists() {
        return;
    }
    // Rewrite when missing, when the executable moved to a new path, or
    // when it predates EPUB and DjVu.
    let up_to_date = std::fs::read_to_string(&desktop)
        .map(|s| s.contains(&format!("Exec=\"{exec}\" %f\n")) && s.contains("application/epub+zip"))
        .unwrap_or(false);
    if !up_to_date {
        if let Some(parent) = desktop.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&desktop, entry);
    }
    // File managers find "Open with" apps through this index; without
    // Folio in it, Folio isn't offered for PDFs.
    if let Some(dir) = desktop.parent() {
        let indexed = std::fs::read_to_string(dir.join("mimeinfo.cache")).is_ok_and(|s| s.contains("folio.desktop"));
        if !up_to_date || !indexed {
            let _ = std::process::Command::new("update-desktop-database").arg(dir).spawn();
        }
    }
    // The icons are installed by the app, in its accent: `launcher_icons`.
}

/// Make `folio` launchable by name on Windows (Win+R, `start folio`) through
/// the per-user App Paths key.
///
/// Folio no longer writes a Start Menu shortcut. Smart App Control tags
/// every file a downloaded program writes as coming from the web, and it
/// blocks a `.lnk` with that tag ("Dangerous file extension from the web"),
/// so the shortcut Folio made, and any taskbar pin copied from it, would not
/// open. A registry value is not a file, so it isn't affected. Pins that
/// Windows itself makes (right-click the taskbar button, or Pin to Start on
/// folio.exe) are fine.
#[cfg(target_os = "windows")]
fn windows_register(exe: &Path, dev: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // The shortcut older versions wrote: blocked, so take it away.
    if let Some(appdata) = dirs::data_dir() {
        let lnk = appdata.join("Microsoft").join("Windows").join("Start Menu").join("Programs").join("Folio.lnk");
        let _ = std::fs::remove_file(lnk);
    }
    if dev {
        return;
    }
    let target = exe.display().to_string();
    // `reg` waits for nothing but is a process start: keep it off the UI
    // thread, and write only when the path changed (Folio was moved).
    std::thread::spawn(move || {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\folio.exe";
        let current = std::process::Command::new("reg")
            .args(["query", key, "/ve"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if current.lines().any(|l| l.trim_end().ends_with(&target)) {
            return;
        }
        let _ = std::process::Command::new("reg")
            .args(["add", key, "/ve", "/d", &target, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}
