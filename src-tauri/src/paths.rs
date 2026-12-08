//! Where Folio keeps its library file and caches. On desktops these are the
//! usual per-user folders; on Android, the app's private storage (set at
//! startup with [`set`]).

use std::{path::PathBuf, sync::OnceLock};

static OVERRIDE: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

/// Use `data` and `cache` instead of the platform folders.
pub fn set(data: PathBuf, cache: PathBuf) {
    let _ = OVERRIDE.set((data, cache));
}

/// Folio's own data folder (holds `folio-data.json`).
pub fn data_dir() -> PathBuf {
    match OVERRIDE.get() {
        Some((d, _)) => d.clone(),
        None => dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("com.folio.pdf"),
    }
}

/// Folio's cache folder (covers, extracted libraries).
pub fn cache_dir() -> PathBuf {
    match OVERRIDE.get() {
        Some((_, c)) => c.clone(),
        None => dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("com.folio.pdf"),
    }
}
