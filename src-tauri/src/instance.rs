//! One Folio per user on Linux and macOS. Launching Folio again ("Open with",
//! a double-click, the app menu) hands the file to the window that is already
//! open, so two copies never write the same library.
//!
//! The running copy listens on a socket in its data folder; a new copy sends
//! it the path (or nothing, to just come forward) and exits.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, OnceLock};

static INBOX: OnceLock<Mutex<Receiver<Option<PathBuf>>>> = OnceLock::new();
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

#[cfg(unix)]
fn socket() -> PathBuf {
    crate::paths::data_dir().join("folio.sock")
}

/// Pass `file` to a Folio that is already running. True if one took it.
#[cfg(unix)]
pub fn forward(file: Option<&std::path::Path>) -> bool {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    let Ok(mut s) = std::os::unix::net::UnixStream::connect(socket()) else { return false };
    let bytes = file.map(|f| f.as_os_str().as_bytes().to_vec()).unwrap_or_default();
    s.write_all(&bytes).is_ok()
}

/// Wait (up to a few seconds) for the running copy to close.
#[cfg(unix)]
pub fn wait_gone() {
    for _ in 0..60 {
        if std::os::unix::net::UnixStream::connect(socket()).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(not(unix))]
pub fn wait_gone() {
    std::thread::sleep(std::time::Duration::from_millis(800));
}

#[cfg(not(unix))]
pub fn forward(_file: Option<&std::path::Path>) -> bool {
    false
}

/// Start taking files from later launches.
#[cfg(unix)]
pub fn listen() {
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    let path = socket();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Nobody answered `forward`, so a socket left here is stale.
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else { return };
    let (tx, rx) = channel();
    let _ = INBOX.set(Mutex::new(rx));
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = Vec::new();
            if s.read_to_end(&mut buf).is_err() {
                continue;
            }
            let file = (!buf.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&buf)));
            if tx.send(file).is_err() {
                break;
            }
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
        }
    });
}

#[cfg(not(unix))]
pub fn listen() {}

/// Lets the listener wake the window when a file arrives.
pub fn set_ctx(ctx: &eframe::egui::Context) {
    let _ = CTX.set(ctx.clone());
}

/// The next launch that came in: `Some(None)` means "just come forward".
pub fn take() -> Option<Option<PathBuf>> {
    INBOX.get()?.lock().ok()?.try_recv().ok()
}

/// The PDF named on the command line: a path or a file:// address.
pub fn file_arg() -> Option<PathBuf> {
    std::env::args_os().skip(1).filter_map(|a| {
        let s = a.to_string_lossy();
        if s.starts_with('-') {
            return None;
        }
        let p = match s.strip_prefix("file://") {
            Some(rest) => PathBuf::from(percent_decode(rest)),
            None => PathBuf::from(&a),
        };
        p.is_file().then_some(p)
    })
    .find(|p| is_pdf(p))
}

/// A .pdf name, or a file that starts like a PDF (downloads without one).
fn is_pdf(p: &std::path::Path) -> bool {
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return true;
    }
    let mut head = [0u8; 5];
    std::fs::File::open(p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && &head == b"%PDF-"
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(h) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(h);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    #[test]
    fn decodes_file_addresses() {
        assert_eq!(percent_decode("/home/a/My%20Book.pdf"), "/home/a/My Book.pdf");
        assert_eq!(percent_decode("/x/100%"), "/x/100%");
        assert_eq!(percent_decode("/x/%zz"), "/x/%zz");
    }
}
