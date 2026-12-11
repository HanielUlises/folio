//! First-run desktop integration.
//!
//! Registers Folio with the OS application menu so it can be found and launched
//! by name, without any separate installer — the moment the extracted binary is
//! run once, it shows up. Best-effort, idempotent and per-user (no elevation).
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
    windows_register(&exe);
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

/// Create a Start Menu shortcut so Folio appears in Windows search.
#[cfg(target_os = "windows")]
fn windows_register(exe: &Path) {
    let Some(appdata) = dirs::data_dir() else { return }; // %APPDATA%\Roaming
    let lnk = appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Folio.lnk");
    if lnk.exists() {
        return;
    }
    if let Some(parent) = lnk.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let target = exe.display().to_string();
    let lnk_s = lnk.display().to_string();
    // Build the .lnk via the WScript.Shell COM object; the exe's embedded icon
    // (from build.rs) is used for the shortcut.
    let ps = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk_s}'); \
         $s.TargetPath='{target}'; $s.IconLocation='{target},0'; \
         $s.Description='PDF reader and library manager'; $s.Save()"
    );
    let _ = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .spawn();
}
