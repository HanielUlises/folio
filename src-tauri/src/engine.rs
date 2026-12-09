//! Background PDF engine worker.
//!
//! pdfium is not thread-safe, so *all* pdfium calls are funnelled onto a single
//! dedicated worker thread. The UI thread talks to it purely through channels
//! and never blocks: it fires a `Req`, keeps painting, and later drains `Res`
//! messages (covers, rendered pages, glyph boxes) as they arrive. The worker
//! pings `Context::request_repaint` whenever it produces a result so the UI
//! wakes up to consume it.
//!
//! Covers are additionally cached to disk as PNGs keyed by path + mtime + size,
//! so a library opens instantly on every launch after the first.

use crate::i18n::tr;
use crate::trf;

/// Why saving into a signed PDF is refused (the app checks for this one).
pub const SIGNED: &str = "This PDF is signed. Saving into it would break the signature, so save a copy.";
use crate::pdf::{normalize_query, CharBox, Doc, Engine, OutlineItem};
use eframe::egui::{self, ColorImage};
use std::path::PathBuf;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

/// A highlight to write into a saved PDF: `(0-based page, normalised display
/// rects [x, y, w, h], #rrggbb colour)`.
pub type SaveHighlight = crate::pdf::Mark;

/// One search match: the display-space rectangles (points) it covers.
pub type MatchRects = Vec<(f32, f32, f32, f32)>;

/// How a page's colours are presented.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tone {
    #[default]
    Normal,
    /// Warm paper with brown-black ink.
    Sepia,
    /// Light text on a dark page; hues are preserved, so figures and
    /// highlights keep their colours.
    Night,
}

impl Tone {
    pub fn from_name(s: &str) -> Self {
        match s {
            "sepia" => Tone::Sepia,
            "night" => Tone::Night,
            _ => Tone::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tone::Normal => "normal",
            Tone::Sepia => "sepia",
            Tone::Night => "night",
        }
    }

    /// The colour of blank paper in this tone (used while a page renders).
    pub fn paper(self) -> [u8; 3] {
        match self {
            Tone::Normal => [255, 255, 255],
            Tone::Sepia => [0xf4, 0xec, 0xd8],
            Tone::Night => [0x1e, 0x1e, 0x21],
        }
    }

    /// Recolour an RGBA bitmap in place.
    fn apply(self, rgba: &mut [u8]) {
        let (ink, paper): ([f32; 3], [f32; 3]) = match self {
            Tone::Normal => return,
            Tone::Sepia => ([0x3b as f32, 0x2f as f32, 0x22 as f32], [0xf4 as f32, 0xec as f32, 0xd8 as f32]),
            Tone::Night => ([0xe2 as f32, 0xde as f32, 0xd6 as f32], [0x1e as f32, 0x1e as f32, 0x21 as f32]),
        };
        let night = self == Tone::Night;
        for px in rgba.chunks_exact_mut(4) {
            let mut c = [px[0] as f32, px[1] as f32, px[2] as f32];
            if night {
                // Invert, then rotate hue 180° (CSS hue-rotate matrix) so a
                // red figure stays red while white paper turns dark.
                let i = [255.0 - c[0], 255.0 - c[1], 255.0 - c[2]];
                c = [
                    -0.574 * i[0] + 1.430 * i[1] + 0.144 * i[2],
                    0.426 * i[0] + 0.430 * i[1] + 0.144 * i[2],
                    0.426 * i[0] + 1.430 * i[1] - 0.856 * i[2],
                ];
                // Now dark = paper, bright = ink: map 0..255 onto paper..ink.
                for k in 0..3 {
                    let t = (c[k] / 255.0).clamp(0.0, 1.0);
                    px[k] = (paper[k] + (ink[k] - paper[k]) * t) as u8;
                }
            } else {
                for k in 0..3 {
                    let t = c[k] / 255.0;
                    px[k] = (ink[k] + (paper[k] - ink[k]) * t) as u8;
                }
            }
        }
    }
}

pub enum Req {
    /// Open a document and report its page count + first page size.
    Open(String),
    /// Render `page` (0-based) of `path` at `scale` px/pt. `prefetch` marks a
    /// page just outside the viewport, rendered only after visible pages.
    Render {
        path: String,
        page: u32,
        scale: f32,
        prefetch: bool,
        tone: Tone,
    },
    /// A small preview of `page`, `width_px` wide, for the Pages panel.
    Thumb {
        path: String,
        page: u32,
        width_px: u32,
        tone: Tone,
    },
    /// Search the open document for `query`, streaming `SearchHits` page by
    /// page. A newer `gen` supersedes (cancels) any search in progress; an
    /// empty query just cancels.
    Search { path: String, query: String, gen: u64 },
    /// Write the document with `highlights` embedded as PDF annotations to
    /// `dest` (which may be the document's own path).
    Save {
        path: String,
        dest: String,
        highlights: Vec<SaveHighlight>,
    },
    /// Write a copy of `path` to `dest` with `sig` drawn into its pages at
    /// each `(0-based page, normalised display rect)`.
    SaveSigned {
        path: String,
        dest: String,
        sig: crate::model::Signature,
        places: Vec<(u32, [f32; 4])>,
    },
    /// Extract per-glyph boxes for `page` (0-based) of `path`.
    Chars { path: String, page: u32 },
    /// Render (or load from disk) a library cover for `id`/`path`.
    Cover {
        id: String,
        path: String,
        target_w: u32,
    },
    /// Read what a document is about, for "Organize by topic".
    Profile { id: String, path: String },
    /// Drop the cached reader document.
    Close,
}

pub enum Res {
    /// pdfium could not be initialised; the whole engine is unavailable.
    EngineError(String),
    Opened {
        path: String,
        page_count: u32,
        first_size: (f32, f32),
    },
    Outline {
        path: String,
        items: Vec<OutlineItem>,
    },
    /// Exact size (in points) of every page, so page layout and jump-to-page are
    /// accurate before a page is rendered (page sizing needs no rendering).
    Sizes {
        path: String,
        sizes: Vec<(f32, f32)>,
    },
    OpenFailed {
        path: String,
        err: String,
    },
    Page {
        path: String,
        page: u32,
        scale: f32,
        tone: Tone,
        size_pts: (f32, f32),
        img: ColorImage,
    },
    Thumb {
        path: String,
        page: u32,
        tone: Tone,
        img: ColorImage,
    },
    Chars {
        path: String,
        page: u32,
        chars: Vec<CharBox>,
        links: Vec<crate::pdf::LinkBox>,
    },
    Cover {
        id: String,
        img: Option<ColorImage>,
    },
    /// Highlights previously saved into the file by Folio, read (and removed
    /// from the in-memory copy) when it was opened.
    Imported {
        path: String,
        highlights: Vec<SaveHighlight>,
    },
    SearchHits {
        gen: u64,
        page: u32,
        matches: Vec<MatchRects>,
    },
    SearchDone {
        gen: u64,
    },
    Saved {
        path: String,
        dest: String,
        result: Result<(), String>,
    },
    /// What a document is about (None: it couldn't be read).
    Profile {
        id: String,
        profile: Option<crate::organize::DocProfile>,
    },
    /// A signed copy was written (or not).
    Signed {
        path: String,
        dest: String,
        result: Result<(), String>,
    },
}

/// A search in progress, advanced a few pages at a time between other work so
/// it never holds up rendering.
struct SearchJob {
    path: String,
    needle: Vec<char>,
    gen: u64,
    next_page: u32,
}

pub struct Worker {
    tx: Sender<Req>,
    rx: Receiver<Res>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = channel::<Req>();
        let (res_tx, res_rx) = channel::<Res>();

        // pdfium is bound exactly once, on the worker thread — its handles must
        // never be touched from more than one thread. An init failure comes back
        // asynchronously as `Res::EngineError`.
        std::thread::Builder::new()
            .name("folio-pdf".into())
            .spawn(move || worker_loop(req_rx, res_tx, ctx))
            .expect("spawn pdf worker");

        Self {
            tx: req_tx,
            rx: res_rx,
        }
    }

    pub fn send(&self, req: Req) {
        // Ignore send errors: they only occur if the worker died, in which
        // case the UI simply keeps its placeholders.
        let _ = self.tx.send(req);
    }

    /// Drain everything the worker has produced since last frame.
    pub fn drain(&self) -> Vec<Res> {
        self.rx.try_iter().collect()
    }
}

fn worker_loop(rx: Receiver<Req>, tx: Sender<Res>, ctx: egui::Context) {
    let engine = match Engine::new() {
        Ok(e) => e,
        Err(e) => {
            let _ = tx.send(Res::EngineError(e));
            ctx.request_repaint();
            return;
        }
    };
    // The single reader document is kept open so page/char requests for the
    // book currently on screen never re-parse the file.
    let mut open: Option<(String, Doc)> = None;
    let mut search: Option<SearchJob> = None;
    let mut queue: VecDeque<Req> = VecDeque::new();

    // Reader interactions must never wait behind a backlog of background
    // work. Requests are queued, and before each step everything newly arrived
    // is pulled in; the most urgent request runs next (arrival order within a
    // class). A render request replaces any older one for the same page, so a
    // burst of zoom steps or a fast scroll only renders what is still wanted.
    loop {
        if queue.is_empty() && search.is_none() {
            match rx.recv() {
                Ok(r) => enqueue(&mut queue, r),
                Err(_) => return,
            }
        }
        loop {
            match rx.try_recv() {
                Ok(r) => enqueue(&mut queue, r),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if let Some(i) = (0..queue.len()).min_by_key(|&i| priority(&queue[i])) {
            let req = queue.remove(i).unwrap();
            match req {
                Req::Search { path, query, gen } => {
                    let needle = normalize_query(&query);
                    search = if needle.is_empty() {
                        None
                    } else {
                        Some(SearchJob { path, needle, gen, next_page: 0 })
                    };
                }
                Req::Close => {
                    search = None;
                    open = None;
                }
                other => handle(other, &engine, &mut open, &tx, &ctx),
            }
        } else if let Some(job) = &mut search {
            // Nothing else pending: advance the search by a few pages.
            let done = match current(&open, &job.path) {
                Some(d) => {
                    let end = (job.next_page + 4).min(d.page_count);
                    for page in job.next_page..end {
                        let matches = d.find_in_page(page, &job.needle);
                        if !matches.is_empty() {
                            let _ = tx.send(Res::SearchHits { gen: job.gen, page, matches });
                        }
                    }
                    job.next_page = end;
                    end >= d.page_count
                }
                None => true,
            };
            if done {
                let _ = tx.send(Res::SearchDone { gen: job.gen });
                search = None;
            }
            ctx.request_repaint();
        }
    }
}

/// Queue a request, superseding an older render of the same page.
fn enqueue(queue: &mut VecDeque<Req>, req: Req) {
    match &req {
        Req::Render { path, page, .. } => {
            queue.retain(|q| !matches!(q, Req::Render { path: p, page: n, .. } if p == path && n == page));
        }
        Req::Thumb { path, page, .. } => {
            queue.retain(|q| !matches!(q, Req::Thumb { path: p, page: n, .. } if p == path && n == page));
        }
        _ => {}
    }
    queue.push_back(req);
}

fn priority(req: &Req) -> u8 {
    match req {
        Req::Close => 0,
        Req::Open(_) | Req::Save { .. } | Req::SaveSigned { .. } | Req::Search { .. } => 1,
        Req::Render { prefetch: false, .. } => 1,
        Req::Chars { .. } => 2,
        Req::Render { prefetch: true, .. } => 3,
        Req::Thumb { .. } => 4,
        Req::Cover { .. } | Req::Profile { .. } => 5,
    }
}

fn handle(
    req: Req,
    engine: &Engine,
    open: &mut Option<(String, Doc)>,
    tx: &Sender<Res>,
    ctx: &egui::Context,
) {
    match req {
        Req::Close | Req::Search { .. } => {} // handled by the loop
        Req::Open(path) => {
            // Always re-read from disk: the file may have changed (e.g. been
            // saved) since it was last open.
            *open = None;
            let opened = engine.open(&path).map(|d| {
                // Strip Folio's own saved highlights before anything is
                // rendered, and hand them to the UI to draw as overlays.
                let imported = d.take_folio_highlights();
                *open = Some((path.clone(), d));
                imported
            });
            match opened {
                Ok(imported) => {
                    let d = &open.as_ref().unwrap().1;
                    let first = d.page_size(0).unwrap_or((595.0, 842.0));
                    let items = d.outline();
                    let _ = tx.send(Res::Opened {
                        path: path.clone(),
                        page_count: d.page_count,
                        first_size: first,
                    });
                    // All page sizes up front (fast — no rendering) so jumps and
                    // layout are exact even for pages not yet drawn.
                    let sizes: Vec<(f32, f32)> = (0..d.page_count)
                        .map(|i| d.page_size(i).unwrap_or(first))
                        .collect();
                    let _ = tx.send(Res::Sizes { path: path.clone(), sizes });
                    // Sent even when empty: the UI compares against it to
                    // tell whether the file is missing any highlights.
                    let _ = tx.send(Res::Imported { path: path.clone(), highlights: imported });
                    let _ = tx.send(Res::Outline { path, items });
                }
                Err(e) => {
                    let _ = tx.send(Res::OpenFailed { path, err: e });
                }
            }
            ctx.request_repaint();
        }
        Req::Save { path, dest, highlights } => {
            let in_place = std::fs::canonicalize(&dest).ok() == std::fs::canonicalize(&path).ok();
            let result = ensure_open(engine, open, &path)
                .and_then(|d| {
                    if in_place && d.is_signed() {
                        Err(tr(SIGNED).to_string())
                    } else {
                        // pdfium's own errors are opaque codes; say what failed.
                        d.save_with_highlights(&highlights)
                            .map_err(|e| trf!("Couldn't write the PDF ({e})", e = e))
                    }
                })
                .and_then(|bytes| write_atomically(&dest, &bytes));
            let _ = tx.send(Res::Saved { path, dest, result });
            ctx.request_repaint();
        }
        Req::SaveSigned { path, dest, sig, places } => {
            // A fresh copy of the file, so the reader's document (with its
            // highlights taken out to draw them as overlays) is untouched,
            // and highlights already saved into the file come along.
            let result = engine
                .open(&path)
                .and_then(|d| d.stamp_signature(&sig, &places).map_err(|e| trf!("Couldn't write the PDF ({e})", e = e)))
                .and_then(|bytes| write_atomically(&dest, &bytes));
            let _ = tx.send(Res::Signed { path, dest, result });
            ctx.request_repaint();
        }
        Req::Render { path, page, scale, tone, .. } => {
            // Only for the document on screen: a stale request for a book that
            // was just closed must not evict the one now open.
            if let Some(d) = current(open, &path) {
                let size_pts = d.page_size(page).unwrap_or((595.0, 842.0));
                if let Ok(mut img) = d.render(page, scale) {
                    tone.apply(&mut img.rgba);
                    let color = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let _ = tx.send(Res::Page { path, page, scale, tone, size_pts, img: color });
                    ctx.request_repaint();
                }
            }
        }
        Req::Thumb { path, page, width_px, tone } => {
            if let Some(d) = current(open, &path) {
                let (w, _) = d.page_size(page).unwrap_or((595.0, 842.0));
                if let Ok(mut img) = d.render(page, width_px as f32 / w.max(1.0)) {
                    tone.apply(&mut img.rgba);
                    let color = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let _ = tx.send(Res::Thumb { path, page, tone, img: color });
                    ctx.request_repaint();
                }
            }
        }
        Req::Chars { path, page } => {
            if let Some(d) = current(open, &path) {
                let chars = d.char_boxes(page);
                let links = d.links(page);
                let _ = tx.send(Res::Chars { path, page, chars, links });
                ctx.request_repaint();
            }
        }
        Req::Profile { id, path } => {
            // A separate copy, so the reader's open document stays as it is.
            let profile = engine.open(&path).ok().map(|d| d.profile());
            let _ = tx.send(Res::Profile { id, profile });
            ctx.request_repaint();
        }
        Req::Cover { id, path, target_w } => {
            let img = load_or_render_cover(engine, &path, target_w);
            let _ = tx.send(Res::Cover { id, img });
            ctx.request_repaint();
        }
    }
}

/// Ensure `open` holds the document for `path`, opening it if necessary.
/// Folio's own saved highlights are always stripped from a freshly opened
/// copy, so they are never drawn twice (see `Doc::take_folio_highlights`).
fn ensure_open<'a>(
    engine: &Engine,
    open: &'a mut Option<(String, Doc)>,
    path: &str,
) -> Result<&'a mut Doc, String> {
    let need = !matches!(open, Some((p, _)) if p == path);
    if need {
        let doc = engine.open(path)?;
        doc.take_folio_highlights();
        *open = Some((path.to_string(), doc));
    }
    Ok(&mut open.as_mut().unwrap().1)
}

/// The open document, if it is the one at `path`.
fn current<'a>(open: &'a Option<(String, Doc)>, path: &str) -> Option<&'a Doc> {
    open.as_ref().filter(|(p, _)| p == path).map(|(_, d)| d)
}

/// Write `bytes` to `dest` via a temporary file in the same directory, renamed
/// into place only once fully written — a crash or a full disk mid-save can
/// never leave a truncated PDF behind.
fn write_atomically(dest: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = std::path::Path::new(dest);
    let name = dest.file_name().ok_or(tr("That file name won't work."))?.to_string_lossy();
    let tmp = dest.with_file_name(format!(".{name}.folio-tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_message(&e)
    })?;
    // Keep the original file's permissions.
    if let Ok(meta) = std::fs::metadata(dest) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_message(&e)
    })
}

/// A plain-language explanation of a file-system error.
fn io_message(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied => tr("Folio can't write there").to_string(),
        ReadOnlyFilesystem => tr("That place is read-only").to_string(),
        StorageFull => tr("The disk is full").to_string(),
        NotFound => tr("That folder is gone").to_string(),
        _ => trf!("Couldn't write the file ({e})", e = e),
    }
}

// ── Cover disk cache ─────────────────────────────────────────────────────────

fn cover_cache_dir() -> PathBuf {
    crate::paths::cache_dir().join("covers")
}

/// Cache key: a stable hash of path + mtime + size, so a replaced file
/// re-renders rather than showing a stale cover.
fn cover_key(path: &str) -> String {
    let meta = std::fs::metadata(path).ok();
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    // FNV-1a over the discriminating fields.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path
        .as_bytes()
        .iter()
        .chain(&mtime.to_le_bytes())
        .chain(&size.to_le_bytes())
    {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn load_or_render_cover(engine: &Engine, path: &str, target_w: u32) -> Option<ColorImage> {
    let dir = cover_cache_dir();
    let file = dir.join(format!("{}.png", cover_key(path)));

    // Fast path: decode the cached PNG.
    if let Ok(bytes) = std::fs::read(&file) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
            return Some(ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw()));
        }
    }

    // Slow path: render page 0 and persist it.
    let img = engine.thumbnail(path, target_w).ok()?;
    let _ = std::fs::create_dir_all(&dir);
    if let Some(buf) =
        image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.rgba.clone())
    {
        let _ = buf.save(&file);
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [img.width, img.height],
        &img.rgba,
    ))
}

/// Wipe a single cover from the on-disk cache (used when removing a PDF).
pub fn forget_cover(path: &str) {
    let file = cover_cache_dir().join(format!("{}.png", cover_key(path)));
    let _ = std::fs::remove_file(file);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// pdfium may only be initialised once per process, so *all* engine
    /// behaviour is validated through a single `Worker` — exactly the path the
    /// UI uses. Set `FOLIO_TEST_PDF` to a PDF path to run it (otherwise it
    /// no-ops, keeping fixture-less CI green).
    fn test_pdf() -> Option<String> {
        std::env::var("FOLIO_TEST_PDF")
            .ok()
            .filter(|p| std::path::Path::new(p).exists())
    }

    /// Poll the worker until it emits at least one message (or we time out).
    fn wait_for(worker: &Worker, timeout: Duration) -> Vec<Res> {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        while Instant::now() < deadline {
            out.extend(worker.drain());
            if !out.is_empty() {
                std::thread::sleep(Duration::from_millis(20));
                out.extend(worker.drain());
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        out
    }

    #[test]
    fn cover_key_is_stable() {
        let Some(path) = test_pdf() else { return };
        assert_eq!(cover_key(&path), cover_key(&path));
    }

    #[test]
    fn worker_end_to_end() {
        let Some(path) = test_pdf() else { return };
        let worker = Worker::spawn(egui::Context::default());
        let long = Duration::from_secs(15);

        // Open → page count + first size.
        worker.send(Req::Open(path.clone()));
        let opened = wait_for(&worker, long);
        if opened.iter().any(|r| matches!(r, Res::EngineError(_))) {
            return; // pdfium unavailable in this environment
        }
        let page_count = opened
            .iter()
            .find_map(|r| match r {
                Res::Opened { page_count, .. } => Some(*page_count),
                _ => None,
            })
            .expect("document opened with a page count");
        assert!(page_count > 0, "document has pages");
        let page_h = opened
            .iter()
            .find_map(|r| match r {
                Res::Opened { first_size, .. } => Some(first_size.1),
                _ => None,
            })
            .unwrap_or(792.0);

        // Render page 0 → non-empty image.
        worker.send(Req::Render { path: path.clone(), page: 0, scale: 1.0, prefetch: false, tone: Tone::Normal });
        let rendered = wait_for(&worker, long);
        let page_ok = rendered.iter().any(|r| {
            matches!(r, Res::Page { page: 0, img, .. } if img.width() > 0 && img.height() > 0)
        });
        assert!(page_ok, "page 0 rendered to a bitmap");

        // Extract glyph boxes for page 0 → non-empty.
        worker.send(Req::Chars { path: path.clone(), page: 0 });
        let charred = wait_for(&worker, long);
        let chars_ok = charred
            .iter()
            .any(|r| matches!(r, Res::Chars { page: 0, chars, .. } if !chars.is_empty()));
        assert!(chars_ok, "page 0 produced glyph boxes");

        // Cover: first call renders + caches, second hits the disk cache.
        forget_cover(&path);
        worker.send(Req::Cover { id: "t".into(), path: path.clone(), target_w: 200 });
        let cover1 = wait_for(&worker, long);
        assert!(
            cover1.iter().any(|r| matches!(r, Res::Cover { img: Some(_), .. })),
            "cover rendered"
        );
        worker.send(Req::Cover { id: "t".into(), path: path.clone(), target_w: 200 });
        let cover2 = wait_for(&worker, long);
        assert!(
            cover2.iter().any(|r| matches!(r, Res::Cover { img: Some(_), .. })),
            "cover served from disk cache"
        );

        // ── Search: a word taken from page 0 must be found on page 0. ────────
        let page0: String = charred
            .iter()
            .find_map(|r| match r {
                Res::Chars { page: 0, chars, .. } => Some(chars.iter().map(|c| c.ch).collect()),
                _ => None,
            })
            .unwrap();
        let word = page0
            .split(|c: char| !c.is_alphabetic())
            .find(|w| w.chars().count() >= 4)
            .expect("page 0 has a word")
            .to_uppercase(); // search is case-insensitive
        worker.send(Req::Search { path: path.clone(), query: word.clone(), gen: 7 });
        let found = wait_until(&worker, long, |r| matches!(r, Res::SearchDone { gen: 7 }));
        let on_page0 = found.iter().any(|r| {
            matches!(r, Res::SearchHits { gen: 7, page: 0, matches } if !matches.is_empty() && matches.iter().all(|m| !m.is_empty()))
        });
        assert!(on_page0, "search for {word:?} found it on page 0");

        // ── Save highlights into a copy, reopen it, and read them back. ──────
        let dir = std::env::temp_dir().join(format!("folio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("annotated.pdf").to_string_lossy().into_owned();
        let rect = [0.12f32, 0.2, 0.3, 0.04];
        let hl = SaveHighlight { page: 0, rects: vec![rect, [0.12, 0.25, 0.2, 0.04]], color: "#7de87d".into(), note: "Check this — ¿sí?\nSecond line".into(), ..Default::default() };
        let pin_rect = [0.5f32, 0.6, 0.03, 0.025];
        let pin = SaveHighlight { page: 0, rects: vec![pin_rect], color: "#6cb4ff".into(), note: "A note on the page".into(), kind: crate::model::MarkKind::Note, ..Default::default() };
        // A text box of two lines at 14 pt: its height follows the shared layout.
        let tb_h = crate::model::text_box_height(2, 14.0);
        let tb = SaveHighlight { page: 0, rects: vec![[0.1, 0.7, 0.5, 0.0]], color: "#1d4ed8".into(), note: "Written on the page\nsegunda línea".into(), kind: crate::model::MarkKind::Text, size: 14.0, ..Default::default() };
        let tb = {
            let mut tb = tb;
            tb.rects[0][3] = tb_h / page_h;
            tb
        };
        // A second text box: serif, bold, centred, narrow enough to wrap.
        let styled = SaveHighlight {
            page: 0,
            rects: vec![[0.1, 0.3, 0.2, 0.05]],
            color: "#c62828".into(),
            note: "A sentence long enough to wrap in its box".into(),
            kind: crate::model::MarkKind::Text,
            size: 12.0,
            style: crate::model::TextStyle { font: crate::model::TextFont::Serif, bold: true, align: crate::model::TextAlign::Center, wrap: true, ..Default::default() },
        };
        worker.send(Req::Save { path: path.clone(), dest: copy.clone(), highlights: vec![hl, pin, tb, styled] });
        let saved = wait_until(&worker, long, |r| matches!(r, Res::Saved { .. }));
        assert!(
            saved.iter().any(|r| matches!(r, Res::Saved { result: Ok(()), .. })),
            "saved a copy"
        );
        let imported = |worker: &Worker, p: &str| -> Vec<SaveHighlight> {
            worker.send(Req::Open(p.to_string()));
            wait_until(worker, long, |r| matches!(r, Res::Imported { .. }))
                .into_iter()
                .find_map(|r| match r {
                    Res::Imported { highlights, .. } => Some(highlights),
                    _ => None,
                })
                .expect("import report")
        };
        let back = imported(&worker, &copy);
        assert_eq!(back.len(), 4, "a highlight, a note and two text boxes in the saved copy: {back:?}");
        let h = back.iter().find(|m| m.kind.is_highlight()).expect("the highlight");
        assert_eq!(h.page, 0);
        assert_eq!(h.color, "#7de87d");
        assert_eq!(h.note, "Check this — ¿sí?\nSecond line", "the highlight's note survives");
        assert_eq!(h.rects.len(), 2);
        for (a, b) in h.rects[0].iter().zip(rect) {
            assert!((a - b).abs() < 0.003, "rect survives the round trip: {:?}", h.rects);
        }
        let s = back.iter().find(|m| m.kind == crate::model::MarkKind::Text && m.color == "#c62828").expect("the styled text box");
        assert_eq!(s.style, crate::model::TextStyle { font: crate::model::TextFont::Serif, bold: true, align: crate::model::TextAlign::Center, wrap: true, ..Default::default() }, "its style survives");
        assert!((s.size - 12.0).abs() < 0.2, "the styled text keeps its size: {}", s.size);
        assert!((s.rects[0][2] - 0.2).abs() < 0.003, "it keeps its width: {:?}", s.rects);
        let t = back.iter().find(|m| m.kind == crate::model::MarkKind::Text && m.color == "#1d4ed8").expect("the text box");
        assert_eq!(t.style, Default::default(), "a plain box stays plain");
        assert_eq!((t.color.as_str(), t.note.as_str()), ("#1d4ed8", "Written on the page\nsegunda línea"));
        assert!((t.size - 14.0).abs() < 0.2, "the text keeps its size: {}", t.size);
        assert!((t.rects[0][0] - 0.1).abs() < 0.003 && (t.rects[0][1] - 0.7).abs() < 0.003, "the box stays put: {:?}", t.rects);
        let n = back.iter().find(|m| m.kind == crate::model::MarkKind::Note).expect("the note");
        assert_eq!((n.page, n.color.as_str(), n.note.as_str()), (0, "#6cb4ff", "A note on the page"));
        for (a, b) in n.rects[0].iter().zip(pin_rect) {
            assert!((a - b).abs() < 0.003, "the note stays where it was put: {:?}", n.rects);
        }
        // The original is untouched by saving a copy.
        assert!(imported(&worker, &path).is_empty(), "original has no Folio highlights");

        // Saving the copy over itself with no highlights removes them (the
        // open copy had them stripped, so nothing lingers).
        let _ = imported(&worker, &copy);
        worker.send(Req::Save { path: copy.clone(), dest: copy.clone(), highlights: vec![] });
        let resaved = wait_until(&worker, long, |r| matches!(r, Res::Saved { .. }));
        assert!(resaved.iter().any(|r| matches!(r, Res::Saved { result: Ok(()), .. })));
        assert!(imported(&worker, &copy).is_empty(), "highlights removed on re-save");

        // ── Sign a copy: ink appears where the signature was placed, and the
        // original file is left alone. ──────────────────────────────────────
        // A zig-zag across the box, plus a dot.
        let strokes = vec![vec![[0.0, 0.0], [10.0, 10.0], [20.0, 0.0], [30.0, 10.0], [40.0, 0.0]], vec![[45.0, 5.0]]];
        let sig = crate::model::Signature::from_strokes(&strokes, 1.5, "#000000").expect("signature");
        let place = [0.3, 0.4, 0.4, 0.1];
        let original = std::fs::read(&path).unwrap();
        let signed = dir.join("signed.pdf").to_string_lossy().into_owned();
        worker.send(Req::SaveSigned { path: path.clone(), dest: signed.clone(), sig, places: vec![(0, place)] });
        let done = wait_until(&worker, long, |r| matches!(r, Res::Signed { .. }));
        assert!(done.iter().any(|r| matches!(r, Res::Signed { result: Ok(()), .. })), "signed copy written");
        assert_eq!(std::fs::read(&path).unwrap(), original, "original untouched");
        // Dark pixels inside the placed box, before and after.
        let dark = |worker: &Worker, p: &str| -> usize {
            worker.send(Req::Open(p.to_string()));
            let _ = wait_until(worker, long, |r| matches!(r, Res::Outline { .. } | Res::OpenFailed { .. }));
            worker.send(Req::Render { path: p.to_string(), page: 0, scale: 1.0, prefetch: false, tone: Tone::Normal });
            let got = wait_until(worker, long, |r| matches!(r, Res::Page { .. }));
            let img = got.into_iter().find_map(|r| match r { Res::Page { img, .. } => Some(img), _ => None }).expect("page rendered");
            let [w, h] = img.size;
            let (x0, y0) = ((place[0] * w as f32) as usize, (place[1] * h as f32) as usize);
            let (x1, y1) = (((place[0] + place[2]) * w as f32) as usize, ((place[1] + place[3]) * h as f32) as usize);
            let mut n = 0;
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let c = img.pixels[y * w + x];
                    if c.r() < 90 && c.g() < 90 && c.b() < 90 {
                        n += 1;
                    }
                }
            }
            n
        };
        let before = dark(&worker, &path);
        let after = dark(&worker, &signed);
        assert!(after > before + 50, "ink in the box: {before} dark pixels before, {after} after");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Collect worker messages until one satisfies `done` (or time runs out).
    fn wait_until(worker: &Worker, timeout: Duration, done: impl Fn(&Res) -> bool) -> Vec<Res> {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        while Instant::now() < deadline {
            let batch = worker.drain();
            let finished = batch.iter().any(&done);
            out.extend(batch);
            if finished {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        out
    }
}
