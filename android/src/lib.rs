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

/// `FolioActivity.volumeKey(int)`: a volume button pressed while reading.
/// The JNIEnv and class are not needed.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_folio_pdf_FolioActivity_volumeKey(_env: *mut std::ffi::c_void, _class: *mut std::ffi::c_void, dir: i32) {
    folio::volume_key(dir);
}
