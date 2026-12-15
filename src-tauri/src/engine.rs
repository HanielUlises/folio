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
/// Why highlights can't be written into an EPUB or DjVu book.
pub const ONLY_PDF: &str = "Only PDFs can hold highlights and signatures. Folio keeps this book's highlights itself.";
use crate::doc::AnyDoc;
use crate::pdf::{normalize_query, CharBox, Engine, OutlineItem};
use eframe::egui::{self, ColorImage};
use std::path::PathBuf;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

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
    /// The app's own colours (an EPUB set to look like the app): text in
    /// `ink` on `paper`; `dark` when the paper is the darker of the two.
    Paper { ink: [u8; 3], paper: [u8; 3], dark: bool },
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
            Tone::Paper { .. } => "normal",
        }
    }

    /// The colour of blank paper in this tone (used while a page renders).
    pub fn paper(self) -> [u8; 3] {
        match self {
            Tone::Normal => [255, 255, 255],
            Tone::Sepia => [0xf4, 0xec, 0xd8],
            Tone::Night => [0x1e, 0x1e, 0x21],
            Tone::Paper { paper, .. } => paper,
        }
    }

    /// Recolour an RGBA bitmap in place.
    pub(crate) fn apply(self, rgba: &mut [u8]) {
        let f = |c: [u8; 3]| c.map(f32::from);
        let (ink, paper, night): ([f32; 3], [f32; 3], bool) = match self {
            Tone::Normal => return,
            Tone::Sepia => ([0x3b as f32, 0x2f as f32, 0x22 as f32], [0xf4 as f32, 0xec as f32, 0xd8 as f32], false),
            Tone::Night => ([0xe2 as f32, 0xde as f32, 0xd6 as f32], [0x1e as f32, 0x1e as f32, 0x21 as f32], true),
            Tone::Paper { ink, paper, dark } => (f(ink), f(paper), dark),
        };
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
    /// Drop the sender's open document.
    Close,
    /// Lay EPUBs out on pages of this geometry (None: the classic fixed
    /// page), the open one included: it is laid out again and reported
    /// like a newly opened document.
    Flow(Option<crate::epub::Geom>),
    /// A PDF Lab tool, run on whole files (see `lab.rs`).
    Lab { id: u64, job: crate::lab::Job },
    /// How many pages a file has (for the Lab's file list).
    LabInfo { path: String },
    /// A page of a file in the Lab, `width_px` wide.
    LabThumb { path: String, page: u32, width_px: u32 },
    /// Give the sender's open document (with its search and the import of
    /// its highlights) to the window `seat`, as it is: a tab taken into a
    /// window of its own is not read again.
    Hand(u64),
}

pub enum Res {
    /// pdfium could not be initialised; the whole engine is unavailable.
    EngineError(String),
    LabProgress { id: u64, done: f32 },
    LabDone { id: u64, result: Result<crate::lab::Done, String> },
    LabInfo { path: String, pages: Option<u32> },
    LabThumb { path: String, page: u32, img: ColorImage },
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
        /// Where each page starts in the text, for an EPUB (else empty).
        anchors: Vec<u32>,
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
        /// For an EPUB, the word each char belongs to (else empty).
        words: Vec<u32>,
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

/// Folio's own highlights in the open document, taken out of it a page at a
/// time. Loading a page parses all of its content, so doing every page of a
/// long book before showing anything took seconds (far longer on a slowed-down
/// laptop). Instead, a page is done just before it is first drawn, and the
/// rest in the background while the reader is quiet (one heavy page can take
/// a second to load, and a page being turned to must not wait for it); the UI
/// gets the full list once every page is done.
struct Import {
    path: String,
    /// What each page held; `None`: not looked at yet.
    pages: Vec<Option<Vec<SaveHighlight>>>,
    /// Where the background pass has got to.
    next: usize,
    opened: Instant,
    /// The reader has asked for a page of this document.
    drawn: bool,
}

/// The background import waits until the reader has asked for its first
/// page (or this long after opening, if it doesn't)…
const IMPORT_FIRST: Duration = Duration::from_secs(2);
/// …and for this long without reader requests (a scroll, a zoom).
const IMPORT_QUIET: Duration = Duration::from_millis(300);

impl Import {
    fn new(path: String, page_count: u32) -> Self {
        Self { path, pages: vec![None; page_count as usize], next: 0, opened: Instant::now(), drawn: false }
    }

    /// How long before the background pass may go on, the reader's last
    /// request having come at `reader_at` (zero: now).
    fn wait(&self, reader_at: Instant) -> Duration {
        let first = if self.drawn { Duration::ZERO } else { IMPORT_FIRST.saturating_sub(self.opened.elapsed()) };
        first.max(IMPORT_QUIET.saturating_sub(reader_at.elapsed()))
    }

    /// Take Folio's highlights out of `page` (0-based), if not done yet.
    fn strip(&mut self, d: &AnyDoc, page: u32) {
        if let Some(slot @ None) = self.pages.get_mut(page as usize) {
            *slot = Some(match d {
                AnyDoc::Pdf(d) => d.take_folio_highlights_on(page),
                _ => Vec::new(),
            });
        }
    }

    /// Do pages in order for up to `budget` (at least one page). True once
    /// every page is done.
    fn advance(&mut self, d: &AnyDoc, budget: Duration) -> bool {
        let start = Instant::now();
        while self.next < self.pages.len() {
            let did = self.pages[self.next].is_none();
            self.strip(d, self.next as u32);
            self.next += 1;
            if did && start.elapsed() >= budget {
                break;
            }
        }
        self.next >= self.pages.len()
    }

    /// Everything found, in page order.
    fn found(self) -> Vec<SaveHighlight> {
        self.pages.into_iter().flatten().flatten().collect()
    }
}

/// How long one background import step may hold the worker before it looks
/// for more urgent requests again.
const IMPORT_STEP: Duration = Duration::from_millis(12);

/// Requests at least this urgent run before the background import; the rest
/// (library covers and profiles) wait for it.
const IMPORT_PRIORITY: u8 = 5;

/// At most this many page pixels are handed to the UI per frame (beyond the
/// first page): each becomes a texture upload, and a burst of large pages
/// arriving together (after a zoom, or a window resize) would otherwise
/// stall that frame.
const FRAME_PIXELS: usize = 8_000_000;

/// Where a request comes from, and its results go back to: the main window
/// (0) or a window of its own. Each holds its own open document.
pub type Seat = u64;

pub struct Worker {
    tx: Sender<(Seat, Req)>,
    rx: Receiver<(Seat, Res)>,
    /// Results held back for the next frame (see `drain`).
    held: std::cell::RefCell<VecDeque<(Seat, Res)>>,
    ctx: egui::Context,
    /// Who is asking (see `set_seat`).
    seat: std::cell::Cell<Seat>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = channel::<(Seat, Req)>();
        let (res_tx, res_rx) = channel::<(Seat, Res)>();

        // pdfium is bound exactly once, on the worker thread — its handles must
        // never be touched from more than one thread. An init failure comes back
        // asynchronously as `Res::EngineError`.
        std::thread::Builder::new()
            .name("folio-pdf".into())
            .spawn({
                let ctx = ctx.clone();
                move || worker_loop(req_rx, res_tx, ctx)
            })
            .expect("spawn pdf worker");

        Self {
            tx: req_tx,
            rx: res_rx,
            held: Default::default(),
            ctx,
            seat: Default::default(),
        }
    }

    pub fn send(&self, req: Req) {
        // Ignore send errors: they only occur if the worker died, in which
        // case the UI simply keeps its placeholders.
        let _ = self.tx.send((self.seat.get(), req));
    }

    /// Requests sent from now on come from `seat` (and its results are
    /// tagged with it).
    pub fn set_seat(&self, seat: Seat) {
        self.seat.set(seat);
    }

    /// What the worker has produced since last frame, as much as one frame
    /// should take on: a page superseded by a newer bitmap of itself is
    /// dropped, and pages beyond `FRAME_PIXELS` wait for the next frame.
    pub fn drain(&self) -> Vec<(Seat, Res)> {
        let mut held = self.held.borrow_mut();
        held.extend(self.rx.try_iter());
        let out = take_frame(&mut held, FRAME_PIXELS);
        if !held.is_empty() {
            self.ctx.request_repaint();
        }
        out
    }
}

/// Take this frame's share of `held` (see `Worker::drain`), keeping order.
fn take_frame(held: &mut VecDeque<(Seat, Res)>, budget: usize) -> Vec<(Seat, Res)> {
    // Only the newest bitmap of a page is worth uploading.
    let mut seen = std::collections::HashSet::new();
    let mut newest: Vec<(Seat, Res)> = Vec::with_capacity(held.len());
    for res in held.drain(..).rev() {
        if let (seat, Res::Page { path, page, .. }) = &res {
            if !seen.insert((*seat, path.clone(), *page)) {
                continue;
            }
        }
        newest.push(res);
    }
    newest.reverse();
    let (mut out, mut pixels) = (Vec::new(), 0usize);
    for res in newest {
        if let (_, Res::Page { img, .. }) = &res {
            if pixels > 0 && pixels + img.pixels.len() > budget {
                held.push_back(res);
                continue;
            }
            pixels += img.pixels.len();
        }
        if held.is_empty() {
            out.push(res);
        } else {
            // Keep everything after a held-back page in order behind it.
            held.push_back(res);
        }
    }
    out
}

/// Results for one seat (see `Seat`).
struct Out {
    seat: Seat,
    tx: Sender<(Seat, Res)>,
}

impl Out {
    /// Fails only when the app has gone (callers ignore it).
    fn send(&self, res: Res) -> Result<(), ()> {
        self.tx.send((self.seat, res)).map_err(|_| ())
    }
}

/// What one seat has open on the worker: its document, the import of that
/// document's own highlights, and a search in it.
#[derive(Default)]
struct Slot {
    open: Option<(String, AnyDoc)>,
    import: Option<Import>,
    search: Option<SearchJob>,
}

fn worker_loop(rx: Receiver<(Seat, Req)>, tx: Sender<(Seat, Res)>, ctx: egui::Context) {
    let engine = match Engine::new() {
        Ok(e) => e,
        Err(e) => {
            let _ = tx.send((0, Res::EngineError(e)));
            ctx.request_repaint();
            return;
        }
    };
    // Each seat's document is kept open so page/char requests for the book
    // on screen there never re-parse the file.
    let mut slots: std::collections::HashMap<Seat, Slot> = Default::default();
    let mut queue: VecDeque<(Seat, Req)> = VecDeque::new();
    // The page geometry each seat lays EPUBs out for: windows differ in size,
    // and the one a book opens in is the one it is laid out for.
    let mut flows: std::collections::HashMap<Seat, Option<crate::epub::Geom>> = Default::default();
    // When a reader last asked for something (a page, its text).
    let mut reader_at = Instant::now();
    let out = |seat: Seat| Out { seat, tx: tx.clone() };

    // Reader interactions must never wait behind a backlog of background
    // work. Requests are queued, and before each step everything newly arrived
    // is pulled in; the most urgent request runs next (arrival order within a
    // class). A render request replaces any older one for the same page, so a
    // burst of zoom steps or a fast scroll only renders what is still wanted.
    loop {
        let searching = slots.values().any(|s| s.search.is_some());
        if queue.is_empty() && !searching {
            // Idle: wait for a request, or until an import may go on.
            let wait = slots.values().filter_map(|s| s.import.as_ref()).map(|job| job.wait(reader_at)).min();
            let got = match wait {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(w) if !w.is_zero() => rx.recv_timeout(w),
                Some(_) => Err(RecvTimeoutError::Timeout),
            };
            match got {
                Ok((seat, r)) => {
                    arrived(&r, &mut reader_at, slots.get_mut(&seat).and_then(|s| s.import.as_mut()));
                    enqueue(&mut queue, seat, r)
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        loop {
            match rx.try_recv() {
                Ok((seat, r)) => {
                    arrived(&r, &mut reader_at, slots.get_mut(&seat).and_then(|s| s.import.as_mut()));
                    enqueue(&mut queue, seat, r)
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let ready = slots.iter().find(|(_, s)| s.import.as_ref().is_some_and(|job| job.wait(reader_at).is_zero())).map(|(k, _)| *k);
        if let Some(i) = next_request(&queue, ready.is_some()) {
            let (seat, req) = queue.remove(i).unwrap();
            match req {
                Req::Search { path, query, gen } => {
                    let needle = normalize_query(&query);
                    slots.entry(seat).or_default().search = if needle.is_empty() {
                        None
                    } else {
                        Some(SearchJob { path, needle, gen, next_page: 0 })
                    };
                }
                Req::Close => {
                    slots.remove(&seat);
                    LAB_DOC.with(|c| c.borrow_mut().take());
                    give_back_memory();
                }
                Req::Hand(to) => {
                    if let Some(slot) = slots.remove(&seat) {
                        slots.insert(to, slot);
                    }
                }
                other => {
                    if let Req::Flow(g) = &other {
                        flows.insert(seat, *g);
                    }
                    if let Some(g) = flows.get(&seat) {
                        crate::epub::set_flow(*g);
                    }
                    let slot = slots.entry(seat).or_default();
                    match (&other, &mut slot.import) {
                        // A page about to be drawn has Folio's highlights
                        // taken out first, or they'd be drawn twice.
                        (Req::Render { path, page, .. } | Req::Thumb { path, page, .. }, Some(job)) if job.path == *path => {
                            if let Some(d) = current(&slot.open, path) {
                                job.strip(d, *page);
                            }
                        }
                        // Saving writes the UI's highlights back: every page
                        // must have had the file's taken out (and the UI must
                        // have heard of them) first.
                        (Req::Save { path, .. }, Some(job)) if job.path == *path => {
                            finish_import(&mut slot.import, &slot.open, &out(seat));
                        }
                        _ => {}
                    }
                    handle(other, &engine, &mut slot.open, &mut slot.import, &out(seat), &ctx);
                }
            }
        } else if let Some(seat) = ready {
            // Nothing urgent: carry on taking out a file's own highlights.
            let Some(slot) = slots.get_mut(&seat) else { continue };
            let Some(job) = slot.import.as_mut() else { continue };
            let done = match current(&slot.open, &job.path) {
                Some(d) => job.advance(d, IMPORT_STEP),
                None => {
                    slot.import = None; // that document was closed
                    continue;
                }
            };
            if done {
                finish_import(&mut slot.import, &slot.open, &out(seat));
                ctx.request_repaint();
            }
        } else if let Some((&seat, slot)) = slots.iter_mut().find(|(_, s)| s.search.is_some()) {
            // Nothing else pending: advance a search by a few pages.
            let Some(job) = slot.search.as_mut() else { continue };
            let done = match current(&slot.open, &job.path) {
                Some(d) => {
                    let end = (job.next_page + 4).min(d.page_count());
                    for page in job.next_page..end {
                        let matches = d.find_in_page(page, &job.needle);
                        if !matches.is_empty() {
                            let _ = out(seat).send(Res::SearchHits { gen: job.gen, page, matches });
                        }
                    }
                    job.next_page = end;
                    end >= d.page_count()
                }
                None => true,
            };
            if done {
                let _ = out(seat).send(Res::SearchDone { gen: job.gen });
                slot.search = None;
            }
            ctx.request_repaint();
        }
    }
}

/// Hand freed memory back to the system. A closed document leaves many
/// small freed blocks that glibc would otherwise keep for itself.
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: no arguments to get wrong; it only releases free heap pages.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Note a request as it arrives: the reader is busy (the import holds off),
/// and has asked for a page of the document being imported.
fn arrived(req: &Req, reader_at: &mut Instant, import: Option<&mut Import>) {
    if matches!(req, Req::Render { .. } | Req::Chars { .. } | Req::Thumb { .. }) {
        *reader_at = Instant::now();
    }
    if let (Req::Render { path, .. }, Some(job)) = (req, import) {
        job.drawn |= job.path == *path;
    }
}

/// Complete the import of the open document's own highlights and hand them
/// to the UI. Sent even when empty: the UI compares against it to tell
/// whether the file is missing any highlights.
fn finish_import(import: &mut Option<Import>, open: &Option<(String, AnyDoc)>, tx: &Out) {
    let Some(mut job) = import.take() else { return };
    let Some(d) = current(open, &job.path) else { return };
    job.advance(d, Duration::MAX);
    let path = job.path.clone();
    let _ = tx.send(Res::Imported { path, highlights: job.found() });
}

thread_local! {
    /// The file the Lab last looked into (page counts, page pictures), kept
    /// open while its pages are shown.
    static LAB_DOC: std::cell::RefCell<Option<(String, std::rc::Rc<crate::pdf::Doc>)>> = const { std::cell::RefCell::new(None) };
}

/// The file at `path`, read for the Lab (on the PDF thread).
fn lab_doc(engine: &Engine, path: &str) -> Option<std::rc::Rc<crate::pdf::Doc>> {
    LAB_DOC.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((p, d)) = c.as_ref() {
            if p == path {
                return Some(d.clone());
            }
        }
        let d = std::rc::Rc::new(engine.open_to_read(path).ok()?);
        *c = Some((path.to_string(), d.clone()));
        Some(d)
    })
}

/// A page drawn in `tone`. A book in the app's own colours keeps its
/// photographs as they are.
fn toned(d: &AnyDoc, page: u32, scale: f32, tone: Tone) -> Result<crate::pdf::PageImage, String> {
    if let (AnyDoc::Epub(b), Tone::Paper { .. }) = (d, tone) {
        return b.render_toned(page, scale, tone);
    }
    let mut img = d.render(page, scale)?;
    tone.apply(&mut img.rgba);
    Ok(img)
}

/// Queue a request, superseding an older render of the same page.
fn enqueue(queue: &mut VecDeque<(Seat, Req)>, seat: Seat, req: Req) {
    match &req {
        Req::Render { path, page, .. } => {
            queue.retain(|(s, q)| !(*s == seat && matches!(q, Req::Render { path: p, page: n, .. } if p == path && n == page)));
        }
        Req::Thumb { path, page, .. } => {
            queue.retain(|(s, q)| !(*s == seat && matches!(q, Req::Thumb { path: p, page: n, .. } if p == path && n == page)));
        }
        // Only the newest layout of a flowing book is worth making (type
        // size stepped several times, a window being resized).
        Req::Flow(_) => queue.retain(|(s, q)| !(*s == seat && matches!(q, Req::Flow(_)))),
        _ => {}
    }
    queue.push_back((seat, req));
}

/// Which queued request runs next: the most urgent, oldest first. While the
/// open document's highlights are being imported, only requests more urgent
/// than that background work go ahead of it (`None`: import a few pages).
fn next_request(queue: &VecDeque<(Seat, Req)>, importing: bool) -> Option<usize> {
    (0..queue.len())
        .min_by_key(|&i| priority(&queue[i].1))
        .filter(|&i| !importing || priority(&queue[i].1) < IMPORT_PRIORITY)
}

fn priority(req: &Req) -> u8 {
    match req {
        Req::Close | Req::Hand(_) => 0,
        Req::Open(_) | Req::Flow(_) | Req::Save { .. } | Req::SaveSigned { .. } | Req::Search { .. } => 1,
        Req::Render { prefetch: false, .. } => 1,
        Req::Chars { .. } => 2,
        Req::Render { prefetch: true, .. } => 3,
        Req::Thumb { .. } => 4,
        Req::Lab { .. } | Req::LabInfo { .. } => 2,
        Req::LabThumb { .. } => 4,
        Req::Cover { .. } | Req::Profile { .. } => 5,
    }
}

fn handle(
    req: Req,
    engine: &Engine,
    open: &mut Option<(String, AnyDoc)>,
    import: &mut Option<Import>,
    tx: &Out,
    ctx: &egui::Context,
) {
    match req {
        // Handled by the loop.
        Req::Close | Req::Search { .. } | Req::Hand(_) => {}
        Req::Lab { id, job } => {
            let mut last = 0.0f32;
            let result = crate::lab::run(engine, &job, &mut |done| {
                // A step at a time, not at every page.
                if done - last >= 0.01 || done >= 1.0 {
                    last = done;
                    let _ = tx.send(Res::LabProgress { id, done });
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(Res::LabDone { id, result });
            ctx.request_repaint();
        }
        Req::LabInfo { path } => {
            let pages = lab_doc(engine, &path).map(|d| d.page_count);
            let _ = tx.send(Res::LabInfo { path, pages });
            ctx.request_repaint();
        }
        Req::LabThumb { path, page, width_px } => {
            if let Some(d) = lab_doc(engine, &path) {
                let (w, _) = d.page_size(page).unwrap_or((595.0, 842.0));
                if let Ok(img) = d.render(page, width_px as f32 / w.max(1.0)) {
                    let img = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let _ = tx.send(Res::LabThumb { path, page, img });
                    ctx.request_repaint();
                }
            }
        }
        Req::Flow(geom) => {
            crate::epub::set_flow(geom);
            // The open book follows: laid out again for the new pages.
            let want = geom.unwrap_or_else(crate::epub::Geom::classic);
            if let Some((path, d)) = open.as_mut() {
                if d.flow().is_some_and(|g| g != want) {
                    match crate::epub::Book::open_with(path, want) {
                        Ok(b) => {
                            *d = AnyDoc::Epub(Box::new(b));
                            report_opened(path, d, tx);
                        }
                        Err(e) => {
                            let _ = tx.send(Res::OpenFailed { path: path.clone(), err: e });
                        }
                    }
                    ctx.request_repaint();
                }
            }
        }
        Req::Open(path) => {
            // Always re-read from disk: the file may have changed (e.g. been
            // saved) since it was last open.
            *open = None;
            *import = None;
            give_back_memory();
            let is_pdf = !matches!(crate::doc::Kind::of(std::path::Path::new(&path)), Some(crate::doc::Kind::Epub | crate::doc::Kind::Djvu));
            let checked = if is_pdf { engine.open_checked(&path).map(|(d, marks)| (AnyDoc::Pdf(d), marks)) } else { AnyDoc::open(engine, &path).map(|d| (d, false)) };
            let opened = checked.map(|(d, marks)| {
                // Folio's own saved highlights are taken out of the pages
                // (to be drawn as overlays) by the import, page by page —
                // when the file can hold any at all. (Only a PDF can.)
                if marks {
                    *import = Some(Import::new(path.clone(), d.page_count()));
                }
                *open = Some((path.clone(), d));
                marks
            });
            match opened {
                Ok(marks) => {
                    // Sent even when empty (for a PDF): the UI compares
                    // against it to tell whether the file is missing any.
                    if !marks && is_pdf {
                        let _ = tx.send(Res::Imported { path: path.clone(), highlights: Vec::new() });
                    }
                    report_opened(&path, &open.as_ref().unwrap().1, tx);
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
                .and_then(|d| d.as_pdf().ok_or_else(|| tr(ONLY_PDF).to_string()))
                .and_then(|d| {
                    if in_place && d.is_signed() {
                        Err(tr(SIGNED).to_string())
                    } else {
                        // pdfium's own errors are opaque codes; say what failed.
                        d.save_with_highlights(&highlights)
                            .map_err(|e| trf!("Couldn't write the document ({e})", e = e))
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
            let result = (if crate::doc::writable(&path) { engine.open(&path) } else { Err(tr(ONLY_PDF).to_string()) })
                .and_then(|d| d.stamp_signature(&sig, &places).map_err(|e| trf!("Couldn't write the document ({e})", e = e)))
                .and_then(|bytes| write_atomically(&dest, &bytes));
            let _ = tx.send(Res::Signed { path, dest, result });
            ctx.request_repaint();
        }
        Req::Render { path, page, scale, tone, .. } => {
            // Only for the document on screen: a stale request for a book that
            // was just closed must not evict the one now open.
            if let Some(d) = current(open, &path) {
                let size_pts = d.page_size(page).unwrap_or((595.0, 842.0));
                if let Ok(img) = toned(d, page, scale, tone) {
                    let color = ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let _ = tx.send(Res::Page { path, page, scale, tone, size_pts, img: color });
                    ctx.request_repaint();
                }
            }
        }
        Req::Thumb { path, page, width_px, tone } => {
            if let Some(d) = current(open, &path) {
                let (w, _) = d.page_size(page).unwrap_or((595.0, 842.0));
                if let Ok(img) = toned(d, page, width_px as f32 / w.max(1.0), tone) {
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
                let words = d.char_words(page);
                let _ = tx.send(Res::Chars { path, page, chars, links, words });
                ctx.request_repaint();
            }
        }
        Req::Profile { id, path } => {
            // A separate copy, so the reader's open document stays as it is;
            // read lazily, as only the first pages are needed.
            let profile = crate::doc::profile(engine, &path);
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
    open: &'a mut Option<(String, AnyDoc)>,
    path: &str,
) -> Result<&'a mut AnyDoc, String> {
    let need = !matches!(open, Some((p, _)) if p == path);
    if need {
        let mut doc = AnyDoc::open(engine, path)?;
        if let Some(d) = doc.as_pdf() {
            d.take_folio_highlights();
        }
        *open = Some((path.to_string(), doc));
    }
    Ok(&mut open.as_mut().unwrap().1)
}

/// Tell the reader about a document just opened (or laid out again): its
/// pages, their sizes and where they start, and its contents.
fn report_opened(path: &str, d: &AnyDoc, tx: &Out) {
    let size = |i: u32| d.quick_page_size(i).or_else(|| d.page_size(i));
    let first = size(0).unwrap_or((595.0, 842.0));
    let _ = tx.send(Res::Opened { path: path.to_string(), page_count: d.page_count(), first_size: first });
    // All page sizes up front (fast: no page is loaded) so jumps and layout
    // are exact even for pages not yet drawn.
    let sizes: Vec<(f32, f32)> = (0..d.page_count()).map(|i| size(i).unwrap_or(first)).collect();
    let _ = tx.send(Res::Sizes { path: path.to_string(), sizes, anchors: d.anchors() });
    let _ = tx.send(Res::Outline { path: path.to_string(), items: d.outline() });
}

/// The open document, if it is the one at `path`.
fn current<'a>(open: &'a Option<(String, AnyDoc)>, path: &str) -> Option<&'a AnyDoc> {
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
    let img = crate::doc::thumbnail(engine, path, target_w).ok()?;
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
            out.extend(worker.drain().into_iter().map(|(_, r)| r));
            if !out.is_empty() {
                std::thread::sleep(Duration::from_millis(20));
                out.extend(worker.drain().into_iter().map(|(_, r)| r));
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        out
    }

    fn page(p: &str, page: u32, side: usize) -> Res {
        Res::Page {
            path: p.into(),
            page,
            scale: 1.0,
            tone: Tone::Normal,
            size_pts: (1.0, 1.0),
            img: ColorImage::new([side, side], egui::Color32::WHITE),
        }
    }

    fn render(page: u32, prefetch: bool) -> Req {
        Req::Render { path: "a".into(), page, scale: 1.0, prefetch, tone: Tone::Normal }
    }

    #[test]
    fn frame_takes_only_the_newest_bitmap_of_a_page() {
        let mut held: VecDeque<(Seat, Res)> = [page("a", 1, 10), page("a", 2, 10), page("a", 1, 20), page("b", 1, 10)].map(|r| (0, r)).into();
        let out = take_frame(&mut held, usize::MAX);
        let got: Vec<(String, u32, usize)> = out
            .iter()
            .map(|r| match &r.1 {
                Res::Page { path, page, img, .. } => (path.clone(), *page, img.width()),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(got, vec![("a".into(), 2, 10), ("a".into(), 1, 20), ("b".into(), 1, 10)]);
        assert!(held.is_empty());
    }

    #[test]
    fn frame_spreads_large_bitmaps_over_frames_in_order() {
        // Three 4-megapixel pages and a text result behind them; 8 Mpx a frame.
        let mut held: VecDeque<(Seat, Res)> = [page("a", 1, 2000), page("a", 2, 2000), page("a", 3, 2000)].map(|r| (0, r)).into();
        held.push_back((0, Res::SearchDone { gen: 1 }));
        let first = take_frame(&mut held, 8_000_000);
        assert_eq!(first.len(), 2, "two pages fit the first frame");
        assert_eq!(held.len(), 2, "the third page waits, and what came after it stays behind it");
        assert!(matches!(held[0].1, Res::Page { page: 3, .. }));
        assert!(matches!(held[1].1, Res::SearchDone { .. }));
        let second = take_frame(&mut held, 8_000_000);
        assert!(matches!(second[..], [(0, Res::Page { page: 3, .. }), (0, Res::SearchDone { .. })]));
        assert!(held.is_empty());
        // A page bigger than the whole budget still goes through on its own.
        let mut held: VecDeque<(Seat, Res)> = [page("a", 1, 4000), page("a", 2, 10)].map(|r| (0, r)).into();
        assert_eq!(take_frame(&mut held, 8_000_000).len(), 1);
        assert_eq!(take_frame(&mut held, 8_000_000).len(), 1);
    }

    #[test]
    fn import_waits_for_the_first_page_and_a_quiet_reader() {
        let long_ago = Instant::now() - Duration::from_secs(60);
        let job = Import::new("a".into(), 3);
        // Just opened: the reader's first page comes first.
        assert!(job.wait(long_ago) > IMPORT_QUIET);
        // The reader asked for a page: wait until it has been quiet a moment.
        let mut reader_at = long_ago;
        let mut slot = Some(job);
        arrived(&render(0, false), &mut reader_at, slot.as_mut());
        let job = slot.unwrap();
        assert!(job.drawn);
        let w = job.wait(reader_at);
        assert!(w > Duration::ZERO && w <= IMPORT_QUIET, "{w:?}");
        // Quiet for long enough: go.
        assert!(job.wait(long_ago).is_zero());
        // A page of another document doesn't count as the first one.
        let mut slot = Some(Import::new("b".into(), 3));
        arrived(&render(0, false), &mut reader_at, slot.as_mut());
        assert!(!slot.unwrap().drawn);
        // Library work isn't the reader.
        let mut at = long_ago;
        arrived(&Req::Cover { id: "c".into(), path: "c".into(), target_w: 1 }, &mut at, None);
        assert_eq!(at, long_ago);
    }

    #[test]
    fn tells_files_that_cannot_hold_folio_highlights() {
        use crate::pdf::may_hold_folio_marks as may;
        let plain = b"%PDF-1.7\n1 0 obj << /Type /Annot /Subtype /Highlight /T (Someone) >> endobj\n";
        assert!(!may(plain), "nothing of Folio's in the clear");
        assert!(may(b"1 0 obj << /Subtype /Highlight /T (Folio) >> endobj"));
        assert!(may(b"<< /T <466F6C696F> >>"), "hex");
        assert!(may(b"<< /T <466f6c696f> >>"), "lower-case hex");
        assert!(may(b"<< /T (\xfe\xff\x00F\x00o\x00l\x00i\x00o) >>"), "UTF-16");
        assert!(may(b"<< /T <FEFF0046006F006C0069006F> >>"), "UTF-16 in hex");
        // Objects that can't be read from the bytes: assume they might.
        assert!(may(b"5 0 obj << /Type /ObjStm /N 3 /Filter /FlateDecode >> stream"));
        assert!(may(b"trailer << /Encrypt 9 0 R >>"));
    }

    #[test]
    fn visible_pages_go_before_prefetch_and_background_work() {
        let mut q = VecDeque::new();
        enqueue(&mut q, 0, Req::Profile { id: "x".into(), path: "x".into() });
        enqueue(&mut q, 0, render(5, true));
        enqueue(&mut q, 0, Req::Chars { path: "a".into(), page: 4 });
        enqueue(&mut q, 0, render(4, false));
        assert!(matches!(q[next_request(&q, false).unwrap()].1, Req::Render { page: 4, prefetch: false, .. }));
        // A newer render of a page replaces the queued one.
        enqueue(&mut q, 0, render(5, false));
        assert_eq!(q.iter().filter(|r| matches!(r.1, Req::Render { page: 5, .. })).count(), 1);
    }

    #[test]
    fn importing_highlights_waits_for_the_reader_but_not_for_the_library() {
        let mut q = VecDeque::new();
        enqueue(&mut q, 0, Req::Cover { id: "c".into(), path: "c".into(), target_w: 10 });
        enqueue(&mut q, 0, Req::Profile { id: "x".into(), path: "x".into() });
        // Only library work queued: the import goes first…
        assert_eq!(next_request(&q, true), None);
        // …and once it's done, the library's turn.
        assert!(next_request(&q, false).is_some());
        // Anything for the reader goes ahead of the import.
        for req in [render(3, true), Req::Thumb { path: "a".into(), page: 1, width_px: 50, tone: Tone::Normal }, Req::Chars { path: "a".into(), page: 1 }] {
            let mut q = VecDeque::new();
            enqueue(&mut q, 0, Req::Profile { id: "x".into(), path: "x".into() });
            enqueue(&mut q, 0, req);
            let i = next_request(&q, true).expect("the reader's request runs");
            assert!(!matches!(q[i].1, Req::Profile { .. }));
        }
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
        // A file Folio saved highlights into is never taken for one that
        // can't hold any (which would skip importing them).
        assert!(crate::pdf::may_hold_folio_marks(&std::fs::read(&copy).unwrap()), "the saved copy is recognised as holding Folio's highlights");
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

        // ── An EPUB goes through the same worker. ────────────────────────────
        {
            use crate::epub::tests::{book, xhtml};
            let ch = xhtml("<h1>Opening</h1><p>Call me Ishmael. Some years ago.</p>");
            let nav = r#"<nav epub:type="toc"><ol><li><a href="c.xhtml">Opening</a></li></ol></nav>"#;
            let bytes = book(&[("c.xhtml", &ch)], &[("style.css", b"")], Some(nav));
            let epub = dir.join("book.epub").to_string_lossy().into_owned();
            std::fs::write(&epub, bytes).unwrap();
            worker.send(Req::Open(epub.clone()));
            let got = wait_until(&worker, long, |r| matches!(r, Res::Outline { .. } | Res::OpenFailed { .. }));
            assert!(got.iter().any(|r| matches!(r, Res::Opened { page_count: 1, first_size, .. } if first_size.0 > 100.0)), "the book opened");
            assert!(!got.iter().any(|r| matches!(r, Res::Imported { .. })), "nothing to import from an EPUB");
            assert!(got.iter().any(|r| matches!(r, Res::Outline { items, .. } if items.len() == 1 && items[0].page == Some(0))));
            worker.send(Req::Chars { path: epub.clone(), page: 0 });
            let got = wait_until(&worker, long, |r| matches!(r, Res::Chars { .. }));
            let text: String = got.iter().find_map(|r| match r { Res::Chars { chars, .. } => Some(chars.iter().map(|c| c.ch).collect()), _ => None }).unwrap();
            assert!(text.contains("Call me Ishmael."), "{text}");
            worker.send(Req::Search { path: epub.clone(), query: "ISHMAEL".into(), gen: 9 });
            let found = wait_until(&worker, long, |r| matches!(r, Res::SearchDone { gen: 9 }));
            assert!(found.iter().any(|r| matches!(r, Res::SearchHits { gen: 9, page: 0, .. })));
            worker.send(Req::Render { path: epub.clone(), page: 0, scale: 1.0, prefetch: false, tone: Tone::Night });
            let got = wait_until(&worker, long, |r| matches!(r, Res::Page { .. }));
            assert!(got.iter().any(|r| matches!(r, Res::Page { img, .. } if img.pixels[0].r() < 60)), "a night page is dark");
            worker.send(Req::Save { path: epub.clone(), dest: epub.clone(), highlights: vec![] });
            let got = wait_until(&worker, long, |r| matches!(r, Res::Saved { .. }));
            assert!(got.iter().any(|r| matches!(r, Res::Saved { result: Err(_), .. })), "an EPUB isn't written into");
            worker.send(Req::Cover { id: "e".into(), path: epub.clone(), target_w: 120 });
            let got = wait_until(&worker, long, |r| matches!(r, Res::Cover { .. }));
            assert!(got.iter().any(|r| matches!(r, Res::Cover { img: Some(i), .. } if i.width() == 120)));
            worker.send(Req::Profile { id: "e".into(), path: epub.clone() });
            let got = wait_until(&worker, long, |r| matches!(r, Res::Profile { .. }));
            assert!(got.iter().any(|r| matches!(r, Res::Profile { profile: Some(p), .. } if p.title == "A Test & Book")));
            forget_cover(&epub);
        }
        let _ = std::fs::remove_dir_all(&dir);
        each_window_keeps_its_own_document(&worker, &path);
    }

    /// Results tagged with their seat, until one satisfies `done`.
    fn wait_seated(worker: &Worker, secs: u64, done: impl Fn(&(Seat, Res)) -> bool) -> Vec<(Seat, Res)> {
        let deadline = Instant::now() + Duration::from_secs(secs);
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

    /// Each window keeps its own document on the engine. (Part of
    /// `worker_end_to_end`: a test process can bind pdfium only once.)
    fn each_window_keeps_its_own_document(worker: &Worker, path: &str) {
        let path = path.to_string();
        let worker = worker;
        let render = |path: &str| Req::Render { path: path.to_string(), page: 0, scale: 0.5, prefetch: false, tone: Tone::Normal };
        let paged = |seat: Seat| move |r: &(Seat, Res)| r.0 == seat && matches!(r.1, Res::Page { .. });
        // The main window and window 1 open the same file.
        worker.send(Req::Open(path.clone()));
        let got = wait_seated(&worker, 15, |r| matches!(r, (0, Res::Opened { .. }) | (_, Res::EngineError(_))));
        if got.iter().any(|r| matches!(r.1, Res::EngineError(_))) {
            return; // pdfium unavailable in this environment
        }
        worker.set_seat(1);
        worker.send(Req::Open(path.clone()));
        assert!(wait_seated(&worker, 15, |r| matches!(r, (1, Res::Opened { .. }))).iter().any(|r| r.0 == 1));
        // Window 1 closing leaves the main window's document open.
        worker.send(Req::Close);
        worker.set_seat(0);
        worker.send(render(&path));
        assert!(wait_seated(&worker, 15, paged(0)).iter().any(paged(0)), "the main window still draws its pages");
        // Handed to window 2, the document is drawn there, not here.
        worker.send(Req::Hand(2));
        worker.send(render(&path));
        assert!(!wait_seated(&worker, 2, paged(0)).iter().any(paged(0)), "the main window has let go of it");
        worker.set_seat(2);
        worker.send(render(&path));
        assert!(wait_seated(&worker, 15, paged(2)).iter().any(paged(2)), "window 2 draws it without opening it again");
    }

    /// Collect worker messages until one satisfies `done` (or time runs out).
    fn wait_until(worker: &Worker, timeout: Duration, done: impl Fn(&Res) -> bool) -> Vec<Res> {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        while Instant::now() < deadline {
            let batch: Vec<Res> = worker.drain().into_iter().map(|(_, r)| r).collect();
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
