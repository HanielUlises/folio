//! Android entry point: hands the activity to the shared Folio app.

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("folio"));
    std::panic::set_hook(Box::new(|info| log::error!("panic: {info}")));
    if let Err(e) = folio::run_android(app) {
        log::error!("Folio stopped: {e}");
    }
}
