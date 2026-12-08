//! Embed the pdfium shared library into the binary.
//!
//! pdfium is loaded dynamically at runtime, so the executable needs the shared
//! library reachable on disk. To ship a single self-contained executable we
//! copy the platform library into `OUT_DIR` here; `src/pdf.rs` then embeds it
//! with `include_bytes!` and extracts it to a cache directory on first run.
//!
//! The library is taken from `$FOLIO_PDFIUM_EMBED` when set, otherwise from the
//! vendored `pdfium/<platform library name>` next to this build script.

use std::{env, fs, path::PathBuf};

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    bake_drive_client();

    // On Android pdfium ships inside the APK (lib/<abi>/libpdfium.so) and is
    // loaded from there by name, so nothing is embedded.
    if target_os == "android" {
        let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("pdfium_embedded.bin");
        fs::write(out, b"").unwrap();
        return;
    }
    let libname = match target_os.as_str() {
        "windows" => "pdfium.dll",
        "macos" => "libpdfium.dylib",
        _ => "libpdfium.so",
    };

    let src = match env::var_os("FOLIO_PDFIUM_EMBED") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("pdfium")
            .join(libname),
    };

    println!("cargo:rerun-if-env-changed=FOLIO_PDFIUM_EMBED");
    println!("cargo:rerun-if-changed={}", src.display());

    // Upstream archive that provides the library for this target, so the error
    // below tells the reader exactly what to download.
    let archive = match (target_os.as_str(), env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default().as_str()) {
        ("windows", _) => "pdfium-win-x64.tgz",
        // The macOS "univ" archive carries both x86_64 and arm64 slices, so one
        // download covers Intel and Apple Silicon builds alike.
        ("macos", _) => "pdfium-mac-univ.tgz",
        (_, "aarch64") => "pdfium-linux-arm64.tgz",
        _ => "pdfium-linux-x64.tgz",
    };

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("pdfium_embedded.bin");
    fs::copy(&src, &out).unwrap_or_else(|e| {
        panic!(
            "failed to read pdfium library for embedding from {} ({e}).\n\
             Place `{libname}` under src-tauri/pdfium/ or point FOLIO_PDFIUM_EMBED at it.\n\
             Prebuilt libraries: https://github.com/bblanchon/pdfium-binaries/releases \
             (this target needs {archive}).",
            src.display()
        )
    });

    // Embed the application icon into folio.exe so Windows shows the Folio logo
    // in Explorer, the taskbar and the title bar. No effect on other platforms.
    if target_os == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=failed to embed Windows icon: {e}");
        }
    }
}

/// Build the Google Drive OAuth client into the app, so connecting is one
/// click on every device (a phone has nowhere handy to put a file).
///
/// Taken from `$FOLIO_GOOGLE_CLIENT_ID` / `$FOLIO_GOOGLE_CLIENT_SECRET` when
/// set, else from a `drive-credentials.json` at `$FOLIO_DRIVE_CREDENTIALS`, in
/// this folder (git-ignored), or in this computer's Folio data folder. Google
/// treats an installed app's client secret as not confidential. Without any
/// of these, the app looks for the file at run time instead.
fn bake_drive_client() {
    println!("cargo:rerun-if-env-changed=FOLIO_GOOGLE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=FOLIO_GOOGLE_CLIENT_SECRET");
    println!("cargo:rerun-if-env-changed=FOLIO_DRIVE_CREDENTIALS");
    if env::var("FOLIO_GOOGLE_CLIENT_ID").is_ok_and(|v| !v.is_empty()) {
        return; // option_env! already sees it
    }
    let home = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    let data = if cfg!(target_os = "windows") {
        env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"))
    };
    let mut candidates = Vec::new();
    if let Some(p) = env::var_os("FOLIO_DRIVE_CREDENTIALS") {
        candidates.push(PathBuf::from(p));
    }
    candidates.push(PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("drive-credentials.json"));
    candidates.push(data.join("com.folio.pdf").join("drive-credentials.json"));
    for path in candidates {
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(text) = fs::read_to_string(&path) else { continue };
        // Either Folio's {"client_id", "client_secret"} or the file Google's
        // console downloads ({"installed": {...}}): the keys are found alike.
        if let (Some(id), Some(secret)) = (json_str(&text, "client_id"), json_str(&text, "client_secret")) {
            println!("cargo:rustc-env=FOLIO_GOOGLE_CLIENT_ID={id}");
            println!("cargo:rustc-env=FOLIO_GOOGLE_CLIENT_SECRET={secret}");
            return;
        }
    }
}

/// The string value of `"key"` in a small JSON document.
fn json_str(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = text[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string()).filter(|v| !v.is_empty())
}
