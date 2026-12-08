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
    cfg!(target_os = "android") || std::env::var_os("FOLIO_MOBILE").is_some()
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

#[cfg(not(target_os = "android"))]
pub fn pick_pdf() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file()
}

#[cfg(not(target_os = "android"))]
pub fn pick_pdfs() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_files()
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
    /// the cache when it is only reachable through a content:// address.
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
            let scheme = env.call_method(&uri, "getScheme", "()Ljava/lang/String;", &[])?.l()?;
            let scheme = string(env, scheme)?;
            if scheme == "file" {
                let p = env.call_method(&uri, "getPath", "()Ljava/lang/String;", &[])?.l()?;
                return Ok(Some(PathBuf::from(string(env, p)?)));
            }
            let seg = env.call_method(&uri, "getLastPathSegment", "()Ljava/lang/String;", &[])?.l()?;
            let mut name: String = string(env, seg)?
                .rsplit(['/', ':'])
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !matches!(c, '/' | '\\' | '\0'))
                .collect();
            if name.is_empty() {
                name = "document".into();
            }
            if !name.to_ascii_lowercase().ends_with(".pdf") {
                name.push_str(".pdf");
            }
            let resolver = env.call_method(act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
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
            let dir = crate::paths::cache_dir().join("incoming");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(name);
            Ok(std::fs::write(&path, bytes).ok().map(|_| path))
        })
        .flatten()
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
