//! Folio as a library: the desktop executable (`src/main.rs`) and the Android
//! app (`../android`) both start the same [`app::Folio`].

pub mod app;
#[cfg(feature = "drive")]
mod drive;
mod djvu;
mod doc;
mod engine;
mod epub;
mod icon;
mod i18n;
#[cfg(not(target_os = "android"))]
mod instance;
mod integrate;
mod kinetic;
mod markup;
mod model;
mod organize;
pub mod paths;
mod pdf;
#[cfg(target_os = "linux")]
mod pinch;
mod platform;
mod search;
mod semantic;
mod lab;
mod update;

use eframe::egui;

/// Decode the bundled PNG into an eframe window icon (used for the title bar,
/// taskbar and window-switcher thumbnail on every platform).
pub(crate) fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../icons/128x128.png")).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData { rgba: rgba.into_raw(), width, height })
}

/// Run the desktop app. `folio some.pdf` (also how desktops launch "Open with
/// Folio") opens the file straight away.
#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result<()> {
    // Page bitmaps go straight back to the system when freed. Left alone,
    // glibc starts keeping them once it has seen a few, and Folio's memory
    // only ever grew.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: sets one allocator parameter, before any other thread starts.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
    let startup_open = instance::file_arg();
    // Already open? Hand it the file (or just bring it forward) and stop.
    // Screenshot runs are separate on purpose.
    if std::env::var_os("FOLIO_SCREENSHOT").is_none() {
        // Restarted after an update: the old copy is still closing, so wait
        // for it instead of handing it the launch.
        if std::env::var_os("FOLIO_RESTARTED").is_some() {
            instance::wait_gone();
        } else if instance::forward(startup_open.as_deref()) {
            return Ok(());
        }
        instance::listen();
    }

    update::clean_up();
    // Register in the OS app menu on first run (best-effort, per-user).
    integrate::ensure_registered();

    // `FOLIO_MOBILE=1` previews the touch layout in a phone-sized window.
    // The desktop window can be as narrow as a phone: below a certain width it
    // switches to the touch layout (see `Folio::update`).
    let (size, min) = if platform::is_phone() { ([412.0, 880.0], [320.0, 480.0]) } else { ([1440.0, 900.0], [360.0, 480.0]) };
    let mut viewport = egui::ViewportBuilder::default().with_inner_size(size).with_min_inner_size(min).with_title("Folio");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    // Matches `StartupWMClass` in the desktop entry, so the dock groups the
    // window under Folio's launcher.
    viewport = viewport.with_app_id("folio");
    #[allow(unused_mut)]
    let mut native_options = eframe::NativeOptions { viewport, ..Default::default() };
    // Linux: open the window through XWayland when it's there. On Wayland,
    // winit draws its own bare title bar (GNOME draws none for Wayland apps),
    // can't receive files dropped on the window, and copes poorly with the
    // desktop's window management (tiling, maximise, a screen that rotates).
    // As an X11 window, the desktop draws the title bar and handles all that.
    // `FOLIO_WAYLAND=1` keeps the native Wayland window.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some() && std::env::var_os("FOLIO_WAYLAND").is_none() {
        native_options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }));
    }

    eframe::run_native("Folio", native_options, Box::new(move |cc| Ok(Box::new(app::Folio::new(cc, startup_open)))))
}

/// Run the Android app (called from the `android` crate's `android_main`).
#[cfg(target_os = "android")]
pub fn run_android(app: winit::platform::android::activity::AndroidApp) -> eframe::Result<()> {
    if let Some(data) = app.internal_data_path() {
        let cache = data.join("cache");
        paths::set(data, cache);
    }
    platform::set_android_app(app.clone());
    let startup_open = platform::take_view_intent();
    let native_options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let _ = window_icon; // the launcher icon comes from the APK
    eframe::run_native("Folio", native_options, Box::new(move |cc| Ok(Box::new(app::Folio::new(cc, startup_open)))))
}
