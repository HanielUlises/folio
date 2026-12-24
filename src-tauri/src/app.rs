//! Folio — native egui application.

use crate::engine::{self, MatchRects, Req, Res, SaveHighlight, Tone, Worker};
use crate::icon::{self, Icon};
use crate::model::*;
use crate::pdf::{CharBox, LinkBox, LinkTarget, OutlineItem};
use crate::i18n::{self, tip, tr};
use crate::platform;
use crate::trf;

mod accent;
mod rotate;
mod browser;
mod cardmenu;
mod mobile;
mod settings;
mod sign;
mod tabs;
mod textbox;
mod graph;
mod lab;
mod topics;
mod touchsel;
mod updates;
mod window;
mod intro;
mod palette;
use browser::{FileBrowser, PickFor};
use eframe::egui::{self, Color32, ColorImage, CornerRadius, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};
use std::collections::{HashMap, HashSet};

// ── Palette ─────────────────────────────────────────────────────────────────
// All surface colours live in a `Pal` so the whole UI can be re-themed at once.
// The warm gold accent and the blue selection ribbon are shared by both themes;
// everything else flips between the dark and light variants below.
#[derive(Clone, Copy)]
struct Pal {
    bg: Color32,
    panel: Color32,
    card: Color32,
    card_hov: Color32,
    border: Color32,
    accent: Color32,
    txt: Color32,
    txt_dim: Color32,
    page_bg: Color32,
    // Live text-selection ribbon (transient), distinct from saved highlight
    // annotations. A translucent Breeze-style selection blue (#3daee9),
    // premultiplied — reads like a native desktop selection, text stays legible.
    select_fill: Color32,
    /// Ink for text and icons drawn on the accent (see `accent.rs`).
    on_accent: Color32,
    /// The accent as a topic colour: what a new topic gets.
    swatch: &'static str,
}

impl Pal {
    const fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(0x14, 0x14, 0x16),
            panel: Color32::from_rgb(0x1a, 0x1a, 0x1d),
            card: Color32::from_rgb(0x20, 0x20, 0x24),
            card_hov: Color32::from_rgb(0x2a, 0x2a, 0x30),
            border: Color32::from_rgb(0x33, 0x33, 0x3a),
            accent: Color32::from_rgb(0xd4, 0xa8, 0x43),
            txt: Color32::from_rgb(0xee, 0xeb, 0xe5),
            txt_dim: Color32::from_rgb(0x8e, 0x8b, 0x86),
            page_bg: Color32::from_rgb(0x21, 0x21, 0x25),
            select_fill: Color32::from_rgba_premultiplied(0x19, 0x48, 0x60, 0x69),
            on_accent: Color32::BLACK,
            swatch: "#d4a843",
        }
    }

    /// Graphite: a dimmed dark theme, mid greys instead of near black, for
    /// those who find the dark one too deep.
    const fn graphite() -> Self {
        Self {
            bg: Color32::from_rgb(0x2b, 0x2d, 0x31),
            panel: Color32::from_rgb(0x31, 0x33, 0x38),
            card: Color32::from_rgb(0x38, 0x3a, 0x40),
            card_hov: Color32::from_rgb(0x42, 0x44, 0x4b),
            border: Color32::from_rgb(0x4b, 0x4e, 0x56),
            accent: Color32::from_rgb(0xd4, 0xa8, 0x43),
            txt: Color32::from_rgb(0xe8, 0xe8, 0xea),
            txt_dim: Color32::from_rgb(0xa3, 0xa5, 0xab),
            page_bg: Color32::from_rgb(0x36, 0x38, 0x3d),
            select_fill: Color32::from_rgba_premultiplied(0x19, 0x48, 0x60, 0x69),
            on_accent: Color32::BLACK,
            swatch: "#d4a843",
        }
    }

    /// Fog: a soft light grey, dark text, less glare than the light theme.
    const fn fog() -> Self {
        Self {
            bg: Color32::from_rgb(0xd6, 0xd8, 0xdb),
            panel: Color32::from_rgb(0xcc, 0xce, 0xd2),
            card: Color32::from_rgb(0xe3, 0xe4, 0xe7),
            card_hov: Color32::from_rgb(0xc4, 0xc7, 0xcc),
            border: Color32::from_rgb(0xb5, 0xb8, 0xbe),
            accent: Color32::from_rgb(0xb8, 0x8a, 0x2a),
            txt: Color32::from_rgb(0x1d, 0x1f, 0x23),
            txt_dim: Color32::from_rgb(0x58, 0x5c, 0x64),
            page_bg: Color32::from_rgb(0xc6, 0xc9, 0xce),
            select_fill: Color32::from_rgba_premultiplied(0x2c, 0x6f, 0x99, 0x55),
            on_accent: Color32::BLACK,
            swatch: "#d4a843",
        }
    }

    /// True light theme: near-white surfaces, neutral greys.
    const fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xf6, 0xf7, 0xf9),
            panel: Color32::from_rgb(0xed, 0xef, 0xf2),
            card: Color32::from_rgb(0xff, 0xff, 0xff),
            card_hov: Color32::from_rgb(0xe9, 0xec, 0xf1),
            border: Color32::from_rgb(0xd7, 0xda, 0xe0),
            accent: Color32::from_rgb(0xb8, 0x8a, 0x2a),
            txt: Color32::from_rgb(0x1c, 0x1e, 0x22),
            txt_dim: Color32::from_rgb(0x6b, 0x70, 0x78),
            page_bg: Color32::from_rgb(0xe4, 0xe6, 0xea),
            select_fill: Color32::from_rgba_premultiplied(0x2c, 0x6f, 0x99, 0x55),
            on_accent: Color32::BLACK,
            swatch: "#d4a843",
        }
    }

    /// Warm sepia theme: easy-on-the-eyes paper tone.
    const fn sepia() -> Self {
        Self {
            bg: Color32::from_rgb(0xf4, 0xf2, 0xee),
            panel: Color32::from_rgb(0xea, 0xe7, 0xe1),
            card: Color32::from_rgb(0xff, 0xff, 0xfb),
            card_hov: Color32::from_rgb(0xf0, 0xec, 0xe4),
            border: Color32::from_rgb(0xd6, 0xd1, 0xc8),
            accent: Color32::from_rgb(0xb8, 0x8a, 0x2a),
            txt: Color32::from_rgb(0x33, 0x2c, 0x22),
            txt_dim: Color32::from_rgb(0x78, 0x70, 0x62),
            page_bg: Color32::from_rgb(0xe7, 0xe1, 0xd4),
            select_fill: Color32::from_rgba_premultiplied(0x2c, 0x6f, 0x99, 0x55),
            on_accent: Color32::BLACK,
            swatch: "#d4a843",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::light(),
            "sepia" => Self::sepia(),
            "graphite" => Self::graphite(),
            "fog" => Self::fog(),
            _ => Self::dark(),
        }
    }

    /// Whether a theme name wants egui's dark base visuals.
    fn is_dark(name: &str) -> bool {
        !matches!(name, "light" | "sepia" | "fog")
    }

    /// The themes offered, darkest first, with their names.
    fn themes() -> [(&'static str, &'static str); 5] {
        [("dark", tr("Dark")), ("graphite", tr("Graphite")), ("fog", tr("Fog")), ("light", tr("Light")), ("sepia", tr("Sepia"))]
    }
}

const COVER_W: u32 = 300;
/// Covers kept in memory (about half a megabyte each) in the library, and
/// while something else is on screen.
const COVERS_KEPT: usize = 96;
const COVERS_PARKED: usize = 24;

// ── Reader layout & rendering ───────────────────────────────────────────────
const ZOOM_MIN: f32 = 0.25;
const ZOOM_MAX: f32 = 6.0;
/// Space above the first page and between pages, in points. The page column's
/// layout, jump-to-page and zoom anchoring all rely on these exact values.
const TOP_PAD: f32 = 12.0;
const PAGE_GAP: f32 = 10.0;
/// Book layout: the gap between the two pages of a spread, and how long a
/// page turn slides.
const BOOK_GAP: f32 = 2.0;

/// The gap between the two pages of a spread. A flowing book's spread is one
/// sheet with two columns of text: no gap, no fold.
fn book_gap(r: &Reader) -> f32 {
    if r.flow {
        0.0
    } else {
        BOOK_GAP
    }
}
const TURN_SECS: f64 = 0.3;
/// How long a just-added PDF's card shines.
const FRESH_SECS: f64 = 5.0;
/// How many documents "Continue reading" shows before "See all".
const RECENT_SHOWN: usize = 5;
/// Library cover widths: small, medium (the first size) and large.
const CARD_SIZES: [f32; 3] = [128.0, 156.0, 212.0];
/// How long the library waits for changes to settle before it is written.
const SAVE_AFTER: std::time::Duration = std::time::Duration::from_millis(400);
/// How long the screen stays on in the reader after the last touch (s).
const SCREEN_ON_FOR: f64 = 10.0 * 60.0;
/// How long a page stays on screen before it is remembered as the place.
const PLACE_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);
/// After a zoom change, pages keep showing their (stretched) old bitmap until
/// the zoom has been still this long, then re-render once at the final size —
/// instead of rendering every intermediate step of a pinch or wheel zoom.
const RERENDER_DELAY: f64 = 0.16;
/// How fast the zoom closes in on where it's going (1/s): after a button or
/// a key, a wheel notch, and a trackpad pinch (which stays near the fingers).
const GLIDE_STEP: f32 = 14.0;
const GLIDE_WHEEL: f32 = 18.0;
const GLIDE_PINCH: f32 = 32.0;
/// EPUB type sizes the Aa buttons step through (1 is normal).
const TYPE_SIZES: &[f32] = &[0.75, 0.85, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0];
/// egui's own animation length (its default), and none in performance mode.
const ANIM_TIME: f32 = 1.0 / 12.0;
/// Performance mode is on: helpers without the app at hand skip animations.
pub(crate) static REDUCED_MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The window being drawn: 0 for the main one, else a document's window of
/// its own (see `window.rs`).
static DRAWING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// An id for something the reader keeps state under (a panel, a scroll
/// position, an animation). egui keeps that state by id for every window
/// alike, so a document's own window gets ids of its own; the main
/// window's stay as they always were.
fn sid(v: impl std::hash::Hash) -> egui::Id {
    match DRAWING.load(std::sync::atomic::Ordering::Relaxed) {
        0 => egui::Id::new(v),
        w => egui::Id::new((v, "window", w)),
    }
}

/// An animation's length, or none in performance mode.
pub(crate) fn motion(secs: f32) -> f32 {
    if REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) { 0.0 } else { secs }
}
/// The same, when the zoom follows the window being resized (fit to width or
/// page): a hand dragging a window edge pauses often, and each pause must not
/// set off a round of large renders the next movement throws away.
const RESIZE_DELAY: f64 = 0.45;
/// Upper bound on one page bitmap (pixels). Beyond this, very high zoom on a
/// HiDPI screen is rendered slightly below native resolution rather than
/// allocating hundreds of megabytes per page.
const MAX_PAGE_PIXELS: f32 = 24_000_000.0;
/// Zoom presets offered in the toolbar menu (100% = one pixel per point).
const ZOOM_PRESETS: &[f32] = &[0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// How alike two documents must be to count as similar (cosine of their
/// weighted terms).
const SIMILAR_FLOOR: f32 = 0.12;

#[derive(Clone, PartialEq)]
enum Filter {
    All,
    /// Everything started, most recently read first.
    Reading,
    Unsorted,
    Topic(String),
    Tag(String),
    /// Documents like this one, most alike first.
    Similar(String),
}

enum View {
    Library,
    Reader,
    /// The PDF Lab: tools for whole files.
    Lab,
}

/// The active pointer modality in the reader. Following the ISOTYPE idea, each
/// mode is a single clear pictogram rather than a hidden modifier: the hand
/// drags the page, the I-beam selects text, the marker selects and highlights.
#[derive(Clone, Copy, PartialEq)]
enum ReaderTool {
    Pan,       // drag to move the page; no text selection
    Select,    // drag to select text
    Highlight, // drag to select text and highlight it in one gesture
    Sign,      // signing: drag out a box for the signature
    Note,      // tap the page to pin a note, or a highlight to write on it
    Text,      // tap the page to write on it; drag a text box to move it
}

/// How the "All documents" view arranges cards.
#[derive(Clone, Copy, PartialEq)]
enum LibLayout {
    Grouped, // sectioned by topic, ISOTYPE-style folders
    Flat,    // every PDF in one grid
    Graph,   // topics and how they connect
}

/// How a sidebar row sits in the topic tree.
#[derive(Clone, Copy, PartialEq)]
enum RowTree {
    /// Not a tree row (or no topic has subtopics).
    Flat,
    /// A topic without subtopics, at this depth.
    Leaf(usize),
    /// A topic with subtopics, at this depth; true when folded.
    Branch(usize, bool),
}

/// What a notification reports, which sets its icon and accent colour.
#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Success,
    Error,
}

/// A transient notification at the bottom of the window.
#[derive(Clone)]
struct Toast {
    kind: ToastKind,
    title: String,
    /// Optional second line in a dimmer colour (e.g. the reason for an error).
    detail: Option<String>,
    until: f64,
    /// When it appeared (it slides up and fades in, and out at the end).
    born: f64,
}

enum Cover {
    Loading,
    Ready(TextureHandle),
    Failed,
}

/// One text line on a page: a contiguous run of glyphs (in reading order)
/// sharing a baseline and height. `end` is exclusive. Built once from `chars`
/// and used for all hit-testing, mirroring how Poppler/Okular group glyphs.
#[derive(Clone, Copy)]
struct LineBox {
    start: usize,
    end: usize,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
}

struct PageSlot {
    size_pts: Option<(f32, f32)>,
    texture: Option<TextureHandle>,
    /// Physical pixels per point the texture was rendered at (zoom × screen
    /// scale), and the scale last asked of the worker.
    rendered_scale: f32,
    requested_scale: f32,
    chars: Option<Vec<CharBox>>,
    /// For an EPUB, the word each of `chars` belongs to.
    words: Option<Vec<u32>>,
    lines: Option<Vec<LineBox>>,
    /// The page's links (they arrive with its text).
    links: Option<Vec<LinkBox>>,
    chars_requested: bool,
    /// Its ink has been measured (for trimming margins).
    inked: bool,
}

impl PageSlot {
    /// Let go of the page's bitmap; it is drawn again when it comes near.
    fn drop_bitmap(&mut self) {
        if self.requested_scale >= 0.0 || self.texture.is_some() {
            self.texture = None;
            self.rendered_scale = -1.0;
            self.requested_scale = -1.0;
        }
    }
}

impl Default for PageSlot {
    fn default() -> Self {
        Self {
            size_pts: None,
            texture: None,
            rendered_scale: -1.0,
            requested_scale: -1.0,
            chars: None,
            words: None,
            lines: None,
            links: None,
            chars_requested: false,
            inked: false,
        }
    }
}

struct Selection {
    page: u32,
    /// Anchor and focus caret indices (0..=char_count). The selected glyphs are
    /// those in the half-open range `[min(start,end), max(start,end))`.
    start: usize,
    end: usize,
    text: String,
}

/// Which view the reader's side panel shows.
#[derive(Clone, Copy, PartialEq)]
enum SideTab {
    Contents,
    Pages,
    Highlights,
}

/// Zoom that tracks the window size until the user zooms by hand.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
}

/// Something to delete, once the user says yes.
#[derive(Clone)]
enum Confirm {
    RemovePdfs(Vec<String>),
    DeleteTag(String),
    DeleteHighlight(PdfHighlight),
}

/// A reversible change to the document's highlights.
#[derive(Clone)]
enum Edit {
    Add(PdfHighlight),
    Remove(PdfHighlight),
    /// A highlight or note changed (its note written or edited): before, after.
    Change(PdfHighlight, PdfHighlight),
}

impl Edit {
    fn inverse(&self) -> Edit {
        match self {
            Edit::Add(h) => Edit::Remove(h.clone()),
            Edit::Remove(h) => Edit::Add(h.clone()),
            Edit::Change(a, b) => Edit::Change(b.clone(), a.clone()),
        }
    }
}

/// A note being written, in its dialog.
struct NoteEdit {
    pdf_id: String,
    /// The highlight or note as it was; for a new note, as it will be.
    mark: PdfHighlight,
    is_new: bool,
    text: String,
    color: String,
    /// A text box's font size.
    size: f32,
    /// A text box's typeface, alignment and wrapping.
    style: crate::model::TextStyle,
}

/// Ink for text boxes: readable on any page colour.
const TEXT_COLORS: [&str; 4] = ["#1f1f1f", "#1d4ed8", "#c62828", "#2e7d32"];
/// Text box sizes in points, and what they are called.
const TEXT_SIZES: &[(f32, &str)] = &[(10.0, "Small text"), (14.0, "Medium text"), (20.0, "Large text")];

/// A round colour swatch to pick from; ringed when chosen. Dark inks get a
/// hairline so they show on the dark theme.
fn color_dot(ui: &mut egui::Ui, pal: &Pal, hex: &str, cell: f32, chosen: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
    let r = (cell * 0.3).min(12.0);
    ui.painter().circle_filled(rect.center(), r, parse_hex(hex));
    ui.painter().circle_stroke(rect.center(), r, Stroke::new(1.0_f32, pal.border));
    if chosen {
        ui.painter().circle_stroke(rect.center(), r + 3.5, Stroke::new(2.0_f32, pal.txt));
    }
    resp
}

/// The tool's own controls: the marker's colours, the text box's ink and
/// size, and Copy while text is selected. `below`: in the strip under the
/// tool bar, where nothing needs separating from what comes before.
fn tool_palette(ui: &mut egui::Ui, pal: &Pal, r: &mut Reader, do_copy: &mut bool, below: bool) {
    let mut first = below;
    let mut sep = |ui: &mut egui::Ui| {
        if !first {
            ui.separator();
        }
        first = false;
    };
    if matches!(r.tool, ReaderTool::Highlight | ReaderTool::Note) {
        sep(ui);
        for c in HL_COLORS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 8.0, parse_hex(c));
            if &r.hl_color == c {
                ui.painter().circle_stroke(rect.center(), 9.0, Stroke::new(2.0_f32, pal.txt));
            }
            if resp.clicked() {
                r.hl_color = c.to_string();
            }
        }
    }
    if r.tool == ReaderTool::Text {
        sep(ui);
        for c in TEXT_COLORS {
            if color_dot(ui, pal, c, 22.0, r.text_color == c).clicked() {
                r.text_color = c.to_string();
            }
        }
        ui.add_space(4.0);
        for (sz, label) in TEXT_SIZES {
            if size_chip(ui, pal, *sz, 26.0, r.text_size == *sz).on_hover_text(tr(label)).clicked() {
                r.text_size = *sz;
            }
        }
    }
    if r.selection.as_ref().is_some_and(|s| !s.text.is_empty()) {
        sep(ui);
        if ui.button(tr("Copy")).clicked() {
            *do_copy = true;
        }
    }
}

/// Whether `tool_palette` has anything to show.
fn has_tool_palette(r: &Reader) -> bool {
    matches!(r.tool, ReaderTool::Highlight | ReaderTool::Note | ReaderTool::Text) || r.selection.as_ref().is_some_and(|s| !s.text.is_empty())
}

/// The paper swatches (normal, sepia, night), reversed for a right-to-left
/// row so they still read in that order. Returns the one picked.
fn tone_swatches(ui: &mut egui::Ui, pal: &Pal, cur: Tone, rtl: bool) -> Option<Tone> {
    let mut tones = [
        (Tone::Normal, Color32::WHITE, tr("Normal")),
        (Tone::Sepia, Color32::from_rgb(0xf4, 0xec, 0xd8), tr("Sepia")),
        (Tone::Night, Color32::from_rgb(0x1e, 0x1e, 0x21), tr("Night")),
    ];
    if rtl {
        tones.reverse();
    }
    let mut picked = None;
    for (t, fill, tip) in tones {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        ui.painter().circle_filled(rect.center(), 8.0, fill);
        ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.0_f32, pal.border));
        if cur == t {
            ui.painter().circle_stroke(rect.center(), 10.5, Stroke::new(1.8_f32, pal.accent));
        }
        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            picked = Some(t);
        }
    }
    picked
}

/// Measured widths (points) of the desktop reader tool bar's parts, from
/// the last frame each was drawn, to decide what fits.
#[derive(Clone, Copy)]
struct TbWidths {
    /// Everything on the left that always shows.
    base: f32,
    /// Fit width, fit page, book layout.
    opt: f32,
    /// The tool's colours and sizes (`tool_palette`).
    palette: f32,
    /// The paper swatches and their separator, on the right.
    tones: f32,
    /// Find and full screen, on the right.
    rest: f32,
}

impl Default for TbWidths {
    fn default() -> Self {
        TbWidths { base: 600.0, opt: 110.0, palette: 240.0, tones: 110.0, rest: 70.0 }
    }
}

/// A text size to pick: a letter "A" drawn at that size.
fn size_chip(ui: &mut egui::Ui, pal: &Pal, size: f32, cell: f32, chosen: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
    let box_ = rect.shrink(cell * 0.06);
    if chosen {
        ui.painter().rect_filled(box_, CornerRadius::same(6), pal.accent.gamma_multiply(0.22));
    } else if resp.hovered() {
        ui.painter().rect_filled(box_, CornerRadius::same(6), pal.card_hov);
    }
    let px = cell * (0.35 + size / 60.0);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(px), if chosen { pal.accent } else { pal.txt });
    resp
}

/// A text box being dragged to a new spot.
struct TextDrag {
    id: String,
    /// Where on the box it was grabbed, from its top-left (normalised).
    grab: Vec2,
    /// Its top-left now (normalised).
    at: Pos2,
}

/// A click asked to write a note.
enum OpenNote {
    /// On this highlight or pinned note.
    Existing(String),
    /// A new note pinned here.
    New(PdfHighlight),
}

/// Size of a pinned note's icon on the page, in points.
const PIN_PTS: f32 = 22.0;

/// Where a pinned note's icon goes on screen, for a page drawn in `rect`
/// at `disp` size: centred on its box, readable at any zoom.
fn pin_screen_rect(h: &PdfHighlight, rect: Rect, disp: Vec2, zoom: f32) -> Rect {
    let r = h.rects.first().copied().unwrap_or(HighlightRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
    let c = Pos2::new(rect.left() + (r.x + r.w / 2.0) * disp.x, rect.top() + (r.y + r.h / 2.0) * disp.y);
    Rect::from_center_size(c, Vec2::splat((PIN_PTS * zoom).clamp(18.0, 32.0)))
}

/// At most `n` characters of `s`, with "…" if cut.
fn clip_chars(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n - 1).collect::<String>() + "…" } else { s.to_string() }
}

/// Find-in-document state.
#[derive(Default)]
struct Find {
    open: bool,
    query: String,
    /// The query the current results belong to.
    sent: String,
    gen: u64,
    /// Matches in document order: (0-based page, rectangles in page points).
    hits: Vec<(u32, MatchRects)>,
    current: Option<usize>,
    done: bool,
    focus: bool,
    edited_at: f64,
}

/// Keyboard navigation requested this frame.
#[derive(Default)]
struct Nav {
    /// Scroll distance downwards, in points.
    delta: f32,
    goto: Option<Goto>,
}

#[derive(Clone, Copy)]
enum Goto {
    First,
    Last,
    Prev,
    Next,
}

struct Reader {
    pdf_id: String,
    path: String,
    name: String,
    page_count: u32, // 0 until the worker reports the document is open
    default_size: (f32, f32),
    /// Every page shown turned by this many quarter turns clockwise (PDF
    /// and DjVu; an EPUB is laid out to fit instead).
    rot: rotate::Quarter,
    zoom: f32, // pixels per point
    pages: Vec<PageSlot>,
    current_page: u32,
    hl_color: String,
    /// Ink and size for new text boxes.
    text_color: String,
    text_size: f32,
    /// Typeface and alignment for new text boxes: as the last one was set.
    text_style: crate::model::TextStyle,
    /// A text box being moved, or having its width dragged.
    text_drag: Option<TextDrag>,
    text_resize: Option<textbox::TextResize>,
    selection: Option<Selection>,
    open_failed: Option<String>,
    scroll_offset: f32, // last vertical scroll offset, for zoom-to-cursor
    /// How far the pages could be scrolled last frame (both ways), and at
    /// which zoom.
    scroll_max: Option<(f32, Vec2)>,
    scroll_x: f32,      // last horizontal scroll offset, same purpose
    /// Horizontal offset to apply next frame (a zoom keeps the spot under the
    /// pointer or fingers in place sideways too).
    force_x: Option<f32>,
    /// Highlight awaiting a delete confirmation: (highlight id, screen anchor).
    pending_delete: Option<(String, Pos2)>,
    outline: Vec<OutlineItem>, // table of contents
    /// Pending jump: (1-based page, y within the page in points). A non-zero y
    /// brings that spot to a comfortable reading height rather than the top.
    scroll_to: Option<(u32, f32)>,
    jump_input: String,        // page-number box contents
    tool: ReaderTool,          // active pointer modality
    collapsed: HashSet<usize>, // contents: collapsed chapter indices
    fit: Option<Fit>,
    /// Zoom requested by the toolbar or keyboard, applied (anchored at the
    /// viewport centre) on the next layout pass.
    pending_zoom: Option<f32>,
    /// The zoom on its way somewhere (see `ZoomGlide`).
    glide: Option<ZoomGlide>,
    zoom_changed_at: f64,
    /// Page to return to once page sizes are known (restored position).
    restore_page: Option<u32>,
    /// An EPUB: Folio lays it out itself, flowing to fill the view, and
    /// its zoom buttons change the type size instead.
    flow: bool,
    /// Where each page starts in the text (EPUB; see `epub::Book::page_anchors`).
    anchors: Vec<u32>,
    /// The place in the text to come back to once the book has been laid
    /// out again (the type size or the view changed), or was opened.
    flow_anchor: Option<u32>,
    viewport: Vec2,
    saving: bool,
    /// Counts highlight edits; `saved_seq` is the count a save in flight
    /// captured, so edits made during the save keep the document unsaved.
    edit_seq: u64,
    saved_seq: u64,
    find: Find,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Page previews for the Pages panel, and which are on their way.
    thumbs: HashMap<u32, TextureHandle>,
    thumbs_requested: HashSet<u32>,
    /// Page the Pages panel last scrolled into view (it follows reading).
    thumb_follow: u32,
    /// When the page view last scrolled, for the floating page indicator.
    last_scroll_at: f64,
    last_offset: f32,
    /// Scroll offset to apply next frame (touch scroll handle, bars hiding).
    set_offset: Option<f32>,
    /// Touch: where on the scroll handle the finger grabbed it.
    lever_grab: Option<f32>,
    /// Touch: what a finger selecting text holds (see `touchsel`).
    touch_sel: Option<touchsel::TouchSel>,
    /// Phone, pages kept centred: the axis the current drag scrolls along
    /// (0 sideways, 1 down), once it has moved far enough to tell.
    pan_axis: Option<usize>,
    /// The tone the page bitmaps were drawn in.
    tone_shown: Tone,
    /// Phone, pages kept centred: the glide after a drag, in points/second.
    pan_vel: Vec2,
    /// Touch: the handle was put away by a pinch until the next touch.
    lever_off: bool,
    /// Pages are shown trimmed to `ink` (phone book layout).
    trim: bool,
    /// Where the pages measured so far have ink, all together, as fractions
    /// of the page `[left, top, right, bottom]`.
    ink: Option<[f32; 4]>,
    /// Touch: when a finger last came down on the page (shows the handle).
    lever_seen: f64,
    /// Phone: the page view's top edge last frame.
    view_top: Option<f32>,
    /// The page to go back to after following a link.
    link_back: Option<u32>,
    /// Being read again after a refresh: how far down to come back to.
    reload_at: Option<f32>,
    /// When "Back to page N" last had attention (shown or hovered); it
    /// fades away a while after.
    link_back_at: f64,
    /// Book layout: pages turn sideways instead of scrolling down.
    book: bool,
    /// Book layout: the spread's sideways shift while a finger drags it,
    /// what the shift was when the drag began, and the drag's last speed.
    book_drag: Option<f32>,
    book_drag_from: f32,
    book_vel: f32,
    /// Book layout: a page turn slides the spread from `book_slide0` (its
    /// shift when the turn began) back to rest, starting at `book_t0`.
    book_slide0: f32,
    book_t0: f64,
    /// How far the slide has come (0 to 1). It moves on by each frame's
    /// time, but never more than a thirtieth of a second at once, so a slow
    /// frame (the new page loading) can't make it jump at any refresh rate.
    book_p: f32,
    /// Book layout: wheel travel towards the next turn, when the wheel last
    /// moved, and whether this wheel gesture already turned a page.
    book_wheel: f32,
    book_wheel_at: f64,
    book_wheel_used: bool,
    /// Book layout: where the finger (or mouse) went down on the page.
    book_press: Option<Pos2>,
    /// Book layout: a zoom to keep anchored — the zoom before it and the
    /// spot (in the view, px from its top-left) that stays put.
    book_zoom: Option<(f32, Vec2)>,
    /// Book layout: this touch became a pinch; until every finger is
    /// lifted, the one left down neither drags nor turns the page.
    book_pinched: bool,
    /// Book layout: how far the fingers of a pinch moved together since
    /// the last frame; the page goes with them.
    book_pan: Vec2,
    /// Book layout, zoomed in: whether the view was at the spread's left
    /// and right edges when the finger went down. A swipe on from an edge
    /// turns the page; anywhere else it moves about the page.
    book_edge: (bool, bool),
    /// Book layout: a page just turned; stop the wheel's glide.
    book_stop_glide: bool,
    /// Signing mode (see `sign.rs`).
    sign: Option<sign::Signing>,
    /// The document's highlights as Folio knew them when it was opened, or
    /// `None` if some weren't saved into the file yet. The file's own arrive
    /// a little later (see `merge_file_highlights`).
    marks_at_open: Option<Vec<PdfHighlight>>,
}

impl Reader {
    /// Let go of the text of pages far from the one being read (a long book
    /// read through would pile it all up); it is read again on return.
    fn release_text(&mut self) {
        const NEAR: u32 = 12;
        let keep = self.selection.as_ref().map_or(0, |s| s.page);
        let cur = self.current_page;
        for (page, slot) in (1u32..).zip(self.pages.iter_mut()) {
            if slot.chars.is_some() && page.abs_diff(cur) > NEAR && page != keep {
                slot.chars = None;
                slot.words = None;
                slot.lines = None;
                slot.links = None;
                slot.chars_requested = false;
            }
        }
    }

    /// How the pages show turned now. Signing places boxes on the page as
    /// it is, so pages show unturned meanwhile.
    fn turn(&self) -> rotate::Quarter {
        if self.sign.is_some() || !self.turnable() {
            0
        } else {
            self.rot
        }
    }

    /// Whether this document's pages can be turned (not an EPUB's).
    fn turnable(&self) -> bool {
        crate::doc::Kind::by_name(std::path::Path::new(&self.path)) != Some(crate::doc::Kind::Epub)
    }

    /// Page `idx` (0-based)'s size as shown, in points.
    fn shown_size(&self, idx: usize) -> (f32, f32) {
        let size = self.pages.get(idx).and_then(|s| s.size_pts).unwrap_or(self.default_size);
        if let Some(u) = self.trim_box() {
            return (size.0 * (u[2] - u[0]), size.1 * (u[3] - u[1]));
        }
        rotate::shown_size(size, self.turn())
    }

    /// The part of each page shown, when margins are trimmed.
    fn trim_box(&self) -> Option<[f32; 4]> {
        self.ink.filter(|_| self.trim && self.turn() == 0)
    }

    /// The whole page behind the trimmed `rect` page `idx` is shown in.
    fn untrimmed(&self, idx: usize, rect: Rect, zoom: f32) -> Option<Rect> {
        let u = self.trim_box()?;
        let (w, h) = self.pages.get(idx).and_then(|s| s.size_pts).unwrap_or(self.default_size);
        let disp = Vec2::new(w * zoom, h * zoom);
        Some(Rect::from_min_size(rect.min - Vec2::new(u[0] * disp.x, u[1] * disp.y), disp))
    }

    /// Turn the pages a quarter more (`dir` 1: clockwise, -1: back),
    /// staying on the same page.
    fn rotate(&mut self, dir: i32) {
        if !self.turnable() || self.sign.is_some() {
            return;
        }
        self.rot = rotate::turned(self.rot, dir);
        self.scroll_to = Some((self.current_page.max(1), 0.0));
    }
}

pub struct Folio {
    worker: Worker,
    engine_err: Option<String>,
    /// The PDF Lab page.
    lab: lab::Lab,
    data: AppData,
    pal: Pal,
    view: View,
    filter: Filter,
    search: String,
    /// What the topic list in the sidebar is narrowed to.
    topic_query: String,
    /// Ctrl+K: find anything by name.
    palette: Option<palette::Palette>,
    /// `?`: the keyboard shortcuts.
    show_shortcuts: bool,
    covers: HashMap<String, Cover>,
    /// The frame each cover was last wanted in, to let go of the ones out of
    /// sight the longest (see `trim_covers`).
    cover_used: HashMap<String, u64>,
    frame_nr: u64,
    reader: Option<Reader>,
    /// Open documents, the one on screen included (see `tabs.rs`).
    tabs: Vec<tabs::Tab>,
    /// Documents shown in windows of their own (see `window.rs`), and the
    /// last handle given to one.
    windows: Vec<window::DocWindow>,
    window_key: u64,
    /// A window to bring forward (its document was opened again).
    focus_window: Option<u64>,
    /// The main window on the screen, as last seen.
    main_rect: std::cell::Cell<Option<Rect>>,
    /// The page geometry EPUBs are being laid out for (as last sent to the
    /// engine), and a new one waiting for the window to stop changing size.
    flow_sent: Option<crate::epub::Geom>,
    /// The view size the last layout was made for.
    flow_view: Option<Vec2>,
    flow_wait: Option<(crate::epub::Geom, f64)>,
    tabs_restored: bool,
    /// The library view last shown, and when it changed (it fades in).
    /// The shelf last shown (filter, layout, card width), to animate a change.
    shelf_seen: Option<(Filter, LibLayout, u32)>,
    shelf_at: f64,
    /// How far the shelf transition is (1 = settled).
    shelf_ease: f32,
    /// The getting-started walk-through, while it's showing.
    intro: Option<intro::Intro>,

    // simple modal state
    show_new_topic: bool,
    show_new_tag: bool,
    edit_name: String,
    edit_color: String,
    /// When creating a topic from a PDF's menu, assign it to these on create.
    pending_topic_pdfs: Vec<String>,
    /// A topic being created goes inside this one.
    new_topic_parent: Option<String>,
    /// The library's topic graph.
    graph: graph::GraphView,
    /// What the last "Organize" did, until it's kept or undone.
    organize_undo: Option<topics::OrganizeUndo>,
    /// Library: documents chosen with Ctrl+click (see `cardmenu.rs`).
    selected: HashSet<String>,
    /// Library: a document's menu, while it's open.
    card_menu: Option<cardmenu::CardMenu>,
    /// Library: Back and Forward.
    steps: cardmenu::Steps,
    /// A tag being created from a document's menu is added to it.
    pending_tag_pdf: Option<String>,
    /// A deletion waiting for the user to confirm it.
    confirm: Option<Confirm>,
    /// A note being written (its dialog is open).
    note_edit: Option<NoteEdit>,
    /// Phone: which ⋮ sheet is open.
    m_menu: Option<mobile::MMenu>,
    /// The document being renamed (its id); the new name is in `edit_name`.
    renaming: Option<String>,
    /// The topic being renamed (its id); the new name is in `edit_name`.
    renaming_topic: Option<String>,
    toast: Option<Toast>,
    // library layout customization
    card_w: f32,
    show_sidebar: bool,
    show_outline: bool, // reader: table-of-contents panel
    /// The desktop layout's `show_outline`, kept while a narrow window shows
    /// the touch layout (where it would open the contents over the page).
    outline_wide: bool,
    lib_layout: LibLayout,
    show_topics: bool, // sidebar: topics section expanded
    show_tags: bool,   // sidebar: tags section expanded
    drag_topic: Option<topics::TopicDrag>, // sidebar: the topic being dragged, and where it would go
    drag_pdf: Option<String>,  // library: id of the PDF card being dragged to reorder
    confirm_delete_topic: Option<String>, // topic id awaiting delete confirmation
    #[cfg(feature = "drive")]
    drive: crate::drive::DriveState,
    /// Browser profiles to pick from before signing in to Drive.
    #[cfg(feature = "drive")]
    drive_chooser: Option<Vec<platform::BrowserProfile>>,
    // Linux trackpad pinch-to-zoom (winit doesn't deliver pinch on X11/Wayland).
    #[cfg(target_os = "linux")]
    pinch: crate::pinch::PinchListener,
    /// Cumulative pinch zoom factor received since the last frame; folded into
    /// the zoom step in `apply_scroll_zoom`. Refreshed at the top of `update`.
    #[cfg(target_os = "linux")]
    pinch_factor: f32,
    /// A PDF named on the command line, opened on the first frame.
    startup_open: Option<std::path::PathBuf>,
    /// Window title last sent, so it is only updated when it changes.
    last_title: String,
    /// The hand-drawn "folio" wordmark (white; tinted to the theme accent).
    logo: Option<TextureHandle>,
    side_tab: SideTab,
    /// How pages are coloured (normal / sepia / night).
    tone: Tone,
    /// Folio's own file browser, where there is no native dialog (Android).
    browser: Option<FileBrowser>,
    /// Touch layout (phones).
    mobile: bool,
    /// Whether the on-screen keyboard was last asked to show.
    kb_shown: bool,
    /// Touch layout: the library search box is showing.
    m_search: bool,
    m_search_focus: bool,
    /// Touch reader: bars hidden so only the page shows (tap the page).
    m_immersive: bool,
    /// Momentum for wheel and trackpad scrolling.
    kinetic: crate::kinetic::Kinetic,
    /// "Restart now" was asked for (the main window does it).
    restart_pending: bool,
    /// Restarted after an update: the documents to open in windows of their
    /// own again, and how many times the window was brought forward.
    comeback_windows: Vec<(String, String, String)>,
    comeback_focus: u8,
    /// PDFs just added (id → when): their cards shine for a few seconds so
    /// they're easy to spot.
    fresh: HashMap<String, f64>,
    /// Scroll the library to the first fresh card on the next frame.
    scroll_to_fresh: bool,
    settings_open: bool,
    /// A dialog or sheet was open last frame (to redraw once it closes).
    modal_was: bool,
    /// Keep drawing until then: the on-screen keyboard is still sliding in
    /// or out, or a dialog has just closed.
    settle_until: f64,
    /// Phone: a lifted finger's "pointer gone", held back one frame.
    gone_pending: bool,
    /// This frame's wheel input as it came, before the glide reshapes it:
    /// mouse-wheel notches, and how far trackpad fingers moved (points).
    /// The book layout turns pages by these.
    wheel_raw: (Vec2, Vec2),
    /// Full screen while reading: the bars hide, and a small one shows when
    /// the cursor nears the top, or (touch) when the page is tapped.
    full: bool,
    full_since: f64,
    /// Tapped open: the full-screen bar and the book layout's arrows stay
    /// until the next tap.
    peek: bool,
    /// The last pointer input came from a finger rather than a mouse: there
    /// is no hover then, so nothing may rely on it.
    touch: bool,
    /// The signature pad, when open.
    sign_pad: Option<sign::SignPad>,
    /// A signed copy was just saved (its library id): offer to share it.
    signed_done: Option<String>,
    /// "Organize by topic" in progress (see `topics.rs`).
    organize: Option<topics::Organize>,
    /// Looking for (and installing) a newer Folio.
    updater: crate::update::Updater,
    upd: updates::UpdateUi,
    /// What Folio has read from each file, for search (see `search.rs`).
    index: crate::search::Index,
    /// Files being read for the index right now.
    index_pending: HashSet<String>,
    /// When the library was last checked for files to read, and how it
    /// stood then (`data_gen`).
    index_checked: f64,
    index_seen: u64,
    /// Goes up whenever the library is saved (see `search_hits`).
    data_gen: std::cell::Cell<u64>,
    /// Since when the library has changes not yet handed to the writer
    /// (see `write_library`).
    library_dirty: std::cell::Cell<Option<std::time::Instant>>,
    /// The page on screen and since when (see `keep_place`).
    page_seen: Option<(String, u32, std::time::Instant)>,
    /// Whether Folio had the focus last frame.
    had_focus: bool,
    /// What the phone was last told (see `phone_reading`): volume buttons
    /// turn pages; the screen stays on. And when it was last touched.
    volume_paging: bool,
    screen_kept_on: bool,
    last_touch: f64,
    /// The last search's results: (search, generations) and the matches.
    search_cache: std::cell::RefCell<Option<((String, u64, u64), HashMap<String, crate::search::Hit>)>>,
    /// See `doc_facts`: (index generation, by id: (file size, facts)).
    facts_cache: std::cell::RefCell<(u64, HashMap<String, (u64, crate::semantic::Facts)>)>,
    /// See `corpus`: (index generation, the corpus).
    corpus_cache: std::cell::RefCell<(u64, std::rc::Rc<crate::semantic::Corpus>)>,
}

impl Folio {
    pub fn new(cc: &eframe::CreationContext<'_>, startup_open: Option<std::path::PathBuf>) -> Self {
        #[cfg(not(target_os = "android"))]
        crate::instance::set_ctx(&cc.egui_ctx);
        platform::set_wake(&cc.egui_ctx);
        textbox::install_fonts(&cc.egui_ctx);
        let mut data = AppData::load();
        // Getting started, once: not over a document asked to open.
        let intro = (!data.intro_done && startup_open.is_none()).then(intro::Intro::new);
        // Someone with a library already has a language; only ask newcomers.
        if !data.pdfs.is_empty() {
            data.lang_asked = true;
        }
        i18n::apply(&data.lang);
        if data.theme.is_empty() {
            data.theme = "dark".to_string();
        }
        let pal = Pal::themed(&data.theme, &data.accent);
        accent::startup_icon(&cc.egui_ctx, &data.accent);
        let tone = Tone::from_name(&data.page_tone);
        let mobile = platform::is_mobile();
        cc.egui_ctx.set_zoom_factor(settings::zoom_for(mobile, data.ui_scale));
        setup_style(&cc.egui_ctx, &pal, Pal::is_dark(&data.theme));
        icon::install(&cc.egui_ctx);
        let worker = Worker::spawn(cc.egui_ctx.clone());
        // verify existence for the "missing" badge
        for p in &mut data.pdfs {
            p.exists = std::path::Path::new(&p.path).exists();
        }
        Self {
            worker,
            engine_err: None,
            lab: lab::Lab::default(),
            data,
            pal,
            view: View::Library,
            filter: Filter::All,
            search: String::new(),
            topic_query: String::new(),
            palette: None,
            show_shortcuts: false,
            covers: HashMap::new(),
            cover_used: HashMap::new(),
            frame_nr: 0,
            reader: None,
            show_new_topic: false,
            show_new_tag: false,
            edit_name: String::new(),
            edit_color: pal.swatch.to_string(),
            pending_topic_pdfs: Vec::new(),
            selected: HashSet::new(),
            card_menu: None,
            steps: Default::default(),
            new_topic_parent: None,
            graph: graph::GraphView::default(),
            organize_undo: None,
            renaming: None,
            renaming_topic: None,
            pending_tag_pdf: None,
            m_menu: None,
            confirm: None,
            note_edit: None,
            toast: None,
            card_w: CARD_SIZES[1],
            show_sidebar: !mobile,
            show_outline: !mobile,
            outline_wide: !mobile,
            lib_layout: LibLayout::Grouped,
            show_topics: true,
            show_tags: true,
            drag_topic: None,
            drag_pdf: None,
            confirm_delete_topic: None,
            #[cfg(feature = "drive")]
            drive: crate::drive::DriveState::new(),
            #[cfg(feature = "drive")]
            drive_chooser: None,
            #[cfg(target_os = "linux")]
            pinch: crate::pinch::PinchListener::spawn(cc.egui_ctx.clone()),
            #[cfg(target_os = "linux")]
            pinch_factor: 1.0,
            startup_open,
            last_title: String::new(),
            logo: load_logo(&cc.egui_ctx),
            side_tab: SideTab::Contents,
            tone,
            browser: None,
            mobile,
            kb_shown: false,
            m_search: false,
            m_search_focus: false,
            m_immersive: false,
            kinetic: Default::default(),
            restart_pending: false,
            comeback_windows: crate::update::comeback().map(|b| b.windows).unwrap_or_default(),
            comeback_focus: if crate::update::comeback().is_some() { 0 } else { 2 },
            fresh: HashMap::new(),
            scroll_to_fresh: false,
            settings_open: false,
            modal_was: false,
            settle_until: 0.0,
            gone_pending: false,
            wheel_raw: (Vec2::ZERO, Vec2::ZERO),
            full: false,
            full_since: 0.0,
            peek: false,
            touch: false,
            sign_pad: None,
            signed_done: None,
            organize: None,
            updater: Default::default(),
            upd: Default::default(),
            index: crate::search::Index::load(),
            index_pending: HashSet::new(),
            index_checked: -10.0,
            index_seen: 0,
            data_gen: Default::default(),
            library_dirty: Default::default(),
            page_seen: None,
            had_focus: true,
            volume_paging: false,
            screen_kept_on: false,
            last_touch: 0.0,
            search_cache: Default::default(),
            facts_cache: std::cell::RefCell::new((u64::MAX, HashMap::new())),
            corpus_cache: std::cell::RefCell::new((u64::MAX, Default::default())),
            tabs: Vec::new(),
            windows: Vec::new(),
            window_key: 0,
            focus_window: None,
            main_rect: Default::default(),
            flow_sent: None,
            flow_view: None,
            flow_wait: None,
            tabs_restored: false,
            shelf_seen: None,
            shelf_at: -10.0,
            shelf_ease: 1.0,
            intro,
        }
    }

    /// Switch to a named theme (see `Pal::themes`) and persist it.
    fn set_theme(&mut self, ctx: &egui::Context, name: &str) {
        if self.data.theme == name {
            return;
        }
        self.data.theme = name.to_string();
        self.pal = Pal::themed(name, &self.data.accent);
        setup_style(ctx, &self.pal, Pal::is_dark(name));
        self.save();
    }

    fn save(&self) {
        self.mark_unsaved();
        self.data_gen.set(self.data_gen.get() + 1);
    }

    /// The library changed: it is written shortly (`write_library`), so a
    /// burst of changes (pages turned, a slider dragged) is one write.
    fn mark_unsaved(&self) {
        if self.library_dirty.get().is_none() {
            self.library_dirty.set(Some(std::time::Instant::now()));
        }
    }

    /// Hand the library to the writer thread once changes have settled, or
    /// at once with `now` (closing, leaving the app).
    /// Keep the place in the open document without waiting for it to be
    /// closed: a phone can end Folio at any time once it is out of sight, and
    /// then nothing else would. A page is remembered once it has stayed on
    /// screen a moment (not every page scrolled past), and everything is
    /// written at once when Folio loses the focus.
    fn keep_place(&mut self, ctx: &egui::Context) {
        let focus = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if self.had_focus && !focus {
            self.remember_position();
            self.write_library(true);
        }
        self.had_focus = focus;
        let Some(r) = &self.reader else {
            self.page_seen = None;
            return;
        };
        if r.page_count == 0 {
            return;
        }
        let page = r.current_page;
        match &self.page_seen {
            Some((id, p, _)) if *id == r.pdf_id && *p == page => {}
            _ => {
                self.page_seen = Some((r.pdf_id.clone(), page, std::time::Instant::now()));
                ctx.request_repaint_after(PLACE_AFTER);
                return;
            }
        }
        let since = self.page_seen.as_ref().map_or(PLACE_AFTER, |s| s.2.elapsed());
        let kept = self.data.positions.get(&r.pdf_id).map(|p| p.page);
        if kept != Some(page) {
            if since >= PLACE_AFTER {
                self.remember_position();
            } else {
                ctx.request_repaint_after(PLACE_AFTER - since);
            }
        }
    }

    /// On a phone, while a document is open: the volume buttons turn its
    /// pages (unless turned off in Settings), and the screen stays on, so it
    /// doesn't dim halfway down a page. A phone left untouched for a while
    /// may sleep again, so a reader who walks away doesn't drain the battery.
    fn phone_reading(&mut self, ctx: &egui::Context) {
        if !platform::is_phone() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if ctx.input(|i| !i.events.is_empty() || i.pointer.any_down() || i.any_touches()) {
            self.last_touch = now;
        }
        let reading = matches!(self.view, View::Reader) && self.reader.as_ref().is_some_and(|r| r.open_failed.is_none()) && self.had_focus;
        let volume = reading && !self.data.no_volume_pages;
        if volume != self.volume_paging {
            self.volume_paging = volume;
            platform::set_volume_paging(volume);
        }
        let idle = now - self.last_touch;
        let awake = reading && idle < SCREEN_ON_FOR;
        if awake != self.screen_kept_on {
            self.screen_kept_on = awake;
            platform::set_keep_screen_on(awake);
        }
        if awake {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SCREEN_ON_FOR - idle + 0.5));
        }
    }

    /// Returns how long until it is due, when it is still waiting.
    fn write_library(&self, now: bool) -> Option<std::time::Duration> {
        let waited = self.library_dirty.get()?.elapsed();
        if now || waited >= SAVE_AFTER {
            self.library_dirty.set(None);
            self.data.save();
            None
        } else {
            Some(SAVE_AFTER - waited)
        }
    }

    /// Read files the search index doesn't have yet, two at a time, in the
    /// background. Called every frame; looks at the library once a second.
    fn index_library(&mut self, now: f64) {
        let changed = self.index_seen != self.data_gen.get();
        if self.index_pending.len() >= 2 || (now - self.index_checked < 1.0 && !changed) {
            return;
        }
        // A document being opened goes first: its first page must not wait
        // behind reading another file.
        if matches!(self.view, View::Reader) && self.reader.as_ref().is_some_and(|r| r.open_failed.is_none() && r.pages.iter().all(|s| s.texture.is_none())) {
            return;
        }
        self.index_checked = now;
        self.index_seen = self.data_gen.get();
        let ids: HashSet<&str> = self.data.pdfs.iter().map(|p| p.id.as_str()).collect();
        self.index.retain(|id| ids.contains(id));
        let todo: Vec<(String, String)> = self
            .data
            .pdfs
            .iter()
            .filter(|p| p.exists && !self.index_pending.contains(&p.id) && self.index.needs(&p.id, p.size))
            .filter(|p| std::path::Path::new(&p.path).is_file())
            .take(2 - self.index_pending.len())
            .map(|p| (p.id.clone(), p.path.clone()))
            .collect();
        if todo.is_empty() && self.index_pending.is_empty() {
            self.index.save();
        }
        for (id, path) in todo {
            self.index_pending.insert(id.clone());
            self.worker.send(Req::Profile { id, path });
        }
    }

    /// A file has been read: keep it for search, and pass it on to
    /// "Organize by topic" if that's waiting for it.
    fn got_profile(&mut self, id: String, profile: Option<crate::organize::DocProfile>) {
        self.index_pending.remove(&id);
        // Look for the next file straight away.
        self.index_checked = -10.0;
        if let Some(size) = self.data.pdfs.iter().find(|p| p.id == id).map(|p| p.size) {
            // A file that can't be read is kept as empty, so it isn't tried
            // again until it changes.
            let meta = profile.clone().map(|p| crate::search::DocMeta::from_profile(size, p)).unwrap_or_else(|| crate::search::DocMeta::unreadable(size));
            self.index.insert(id.clone(), meta);
        }
        self.organize_profile(id, profile);
    }

    /// What Folio worked out about each document (fields, type, language,
    /// year…). Worked out once per document read, and kept.
    fn doc_facts(&self) -> std::cell::Ref<'_, HashMap<String, (u64, crate::semantic::Facts)>> {
        {
            let mut cache = self.facts_cache.borrow_mut();
            if cache.0 != self.index.generation {
                cache.0 = self.index.generation;
                let (_, map) = &mut *cache;
                map.retain(|id, (size, _)| self.index.docs.get(id).is_some_and(|m| m.size == *size));
                for p in &self.data.pdfs {
                    let Some(m) = self.index.docs.get(&p.id) else { continue };
                    if map.contains_key(&p.id) {
                        continue;
                    }
                    let file = std::path::Path::new(&p.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    map.insert(p.id.clone(), (m.size, crate::semantic::facts(&m.profile(), &file)));
                }
            }
        }
        std::cell::Ref::map(self.facts_cache.borrow(), |c| &c.1)
    }

    /// Documents matching the search box, with why each matched. Kept until
    /// the search, the library or the index changes.
    fn search_hits(&self) -> std::cell::Ref<'_, HashMap<String, crate::search::Hit>> {
        let key = (self.search.clone(), self.data_gen.get(), self.index.generation);
        let fresh = self.search_cache.borrow().as_ref().is_some_and(|(k, _)| *k == key);
        if !fresh {
            let q = crate::search::Query::new(&self.search);
            let mut hits = HashMap::new();
            let facts = if q.wants_facts() { Some(self.doc_facts()) } else { None };
            for p in &self.data.pdfs {
                let file = std::path::Path::new(&p.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                let topics: Vec<&str> = self.data.topics.iter().filter(|t| p.in_topic(&t.id)).map(|t| t.name.as_str()).collect();
                let tags: Vec<&str> = self.data.tags.iter().filter(|t| p.tag_ids.contains(&t.id)).map(|t| t.name.as_str()).collect();
                if let Some(h) = q.find(&p.name, &file, self.index.docs.get(&p.id), &topics, &tags, facts.as_ref().and_then(|f| f.get(&p.id)).map(|f| &f.1)) {
                    hits.insert(p.id.clone(), h);
                }
            }
            *self.search_cache.borrow_mut() = Some((key, hits));
        }
        std::cell::Ref::map(self.search_cache.borrow(), |c| &c.as_ref().expect("filled above").1)
    }

    /// The tone the open document's pages are drawn in: the page colour
    /// chosen, or for a flowing book set to, the app's own colours.
    fn page_tone(&self) -> Tone {
        match &self.reader {
            Some(r) if r.flow && self.data.epub_app_paper => {
                let c = |c: Color32| [c.r(), c.g(), c.b()];
                Tone::Paper { ink: c(self.pal.txt), paper: c(self.pal.page_bg), dark: Pal::is_dark(&self.data.theme) }
            }
            _ => self.tone,
        }
    }

    /// Change how pages are coloured; every page re-renders in the new tone.
    fn set_tone(&mut self, tone: Tone) {
        if self.tone == tone {
            return;
        }
        self.tone = tone;
        self.data.page_tone = tone.name().to_string();
        self.save();
        if let Some(r) = &mut self.reader {
            for slot in &mut r.pages {
                slot.texture = None;
                slot.rendered_scale = -1.0;
                slot.requested_scale = -1.0;
            }
            r.thumbs.clear();
            r.thumbs_requested.clear();
        }
    }

    /// Share a document: the system share sheet on a phone; on a desktop,
    /// `copy` puts the file on the clipboard (to paste into a chat, an email
    /// or a folder), otherwise its folder opens with the file selected.
    /// Highlights not yet saved into the PDF don't travel with it, so say so.
    fn share_pdf(&mut self, ctx: &egui::Context, id: &str, path: &str, copy: bool) {
        let path = std::path::Path::new(path);
        if !path.is_file() {
            self.notify(ctx, ToastKind::Error, tr("File not found"), Some(path.display().to_string()));
            return;
        }
        let unsaved = self.data.unsaved.contains(id);
        let note = unsaved.then(|| tr("Highlights not saved into the PDF yet aren't included.").to_string());
        if self.mobile && cfg!(target_os = "android") {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document.pdf".into());
            if !platform::share(path, &name) {
                self.notify(ctx, ToastKind::Error, tr("Couldn't share the file"), None);
            } else if let Some(note) = note {
                self.notify(ctx, ToastKind::Info, tr("Sharing the saved file"), Some(note));
            }
        } else if copy {
            if platform::copy_file(path) {
                let title = tr("File copied. Paste it into a chat, an email or a folder.");
                self.notify(ctx, if unsaved { ToastKind::Info } else { ToastKind::Success }, title, note);
            } else {
                platform::show_in_folder(path);
                self.notify(ctx, ToastKind::Info, tr("Couldn't copy the file, so here it is in its folder."), note);
            }
        } else {
            platform::show_in_folder(path);
            if let Some(note) = note {
                self.notify(ctx, ToastKind::Info, tr("Showing the saved file"), Some(note));
            }
        }
    }

    /// A brief informational notification.
    fn toast(&mut self, ctx: &egui::Context, msg: &str) {
        self.notify(ctx, ToastKind::Info, msg, None);
    }

    /// Show a notification. Errors stay up longer so they can be read; any
    /// notification stays while hovered and closes when clicked.
    fn notify(&mut self, ctx: &egui::Context, kind: ToastKind, title: &str, detail: Option<String>) {
        let secs = match kind {
            ToastKind::Info => 2.2,
            ToastKind::Success => 2.8,
            ToastKind::Error => 8.0,
        };
        let now = ctx.input(|i| i.time);
        // A new message replacing one on screen doesn't slide in again.
        let born = self.toast.as_ref().filter(|t| now < t.until).map_or(now, |t| t.born);
        self.toast = Some(Toast { kind, title: title.to_string(), detail, until: now + secs, born });
    }

    /// Google Drive browser window (feature = "drive"). Lists the account's
    /// PDFs; opening one downloads it to the cache and hands the local path to
    /// the reader, keyed by the Drive file id so highlights persist.
    #[cfg(feature = "drive")]
    fn ui_drive(&mut self, ctx: &egui::Context) {
        use crate::drive::{DriveFile, Status};
        let pal = self.pal;
        if !self.drive.browsing {
            return;
        }
        let mut open_file: Option<DriveFile> = None;
        let mut save_file: Option<DriveFile> = None;
        let (mut refresh, mut close, mut disconnect, mut switch) = (false, false, false, false);
        let phone = self.safe_rect(ctx).size() - Vec2::splat(32.0);
        egui::Window::new("drive-picker")
            .title_bar(false)
            .collapsible(false)
            .resizable(!self.mobile)
            .default_size([520.0, 460.0])
            // A phone gets the whole screen; a desktop a resizable window.
            .min_size(if self.mobile { phone } else { Vec2::new(380.0, 0.0) })
            .max_size(if self.mobile { phone } else { Vec2::INFINITY })
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0_f32, pal.border)).corner_radius(CornerRadius::same(if self.mobile { 0 } else { 12 })).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                // ── Header: logo + title + account ────────────────────────────
                ui.horizontal(|ui| {
                    let (lr, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    icon::draw_drive(ui.painter(), lr, true);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Google Drive").color(pal.txt).size(15.0).strong());
                        let sub = match &self.drive.status {
                            Status::Connected(email) => trf!("Signed in as {who}", who = email),
                            _ => tr("Pick a document").to_string(),
                        };
                        ui.label(egui::RichText::new(sub).color(pal.txt_dim).size(11.0));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let acct = icon::button(ui, Icon::Account, 24.0, pal.txt_dim, pal.card_hov).on_hover_text(tr("Account"));
                        let popup_id = ui.make_persistent_id("drive-account-menu");
                        if acct.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(popup_id));
                        }
                        egui::popup_below_widget(ui, popup_id, &acct, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                            ui.set_min_width(160.0);
                            if ui.button(tr("Switch account…")).clicked() {
                                switch = true;
                            }
                            if ui.button(tr("Disconnect")).clicked() {
                                disconnect = true;
                            }
                        });
                    });
                });
                let problem = match &self.drive.status {
                    Status::Error(e) => Some(*e),
                    _ => self.drive.list_problem,
                };
                if let Some(e) = problem {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(egui::RichText::new(e.message()).size(11.0).color(Color32::from_rgb(0xd9, 0x65, 0x65))).wrap());
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // ── Body: recents + full document list ────────────────────────
                let mut act = |a: RowAct, f: &crate::drive::DriveFile| match a {
                    RowAct::Open => open_file = Some(f.clone()),
                    RowAct::Save => save_file = Some(f.clone()),
                    RowAct::None => {}
                };
                if self.drive.is_busy() {
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new(tr("Loading your documents…")).color(pal.txt_dim).size(12.0));
                    });
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(340.0).show(ui, |ui| {
                        // Quick access: recently opened documents.
                        if !self.drive.recents.is_empty() {
                            ui.label(egui::RichText::new(tr("RECENT")).color(pal.txt_dim).size(10.0).strong());
                            ui.add_space(2.0);
                            for f in &self.drive.recents {
                                act(drive_row(ui, pal, f), f);
                            }
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }
                        if self.drive.files.is_empty() {
                            ui.add_space(16.0);
                            ui.vertical_centered(|ui| {
                                // A failure is already explained in red above.
                                if problem.is_none() {
                                    ui.label(egui::RichText::new(tr("No documents in your Drive.")).color(pal.txt_dim).size(12.0));
                                }
                            });
                        } else {
                            ui.label(egui::RichText::new(trf!("ALL · {n}", n = self.drive.files.len())).color(pal.txt_dim).size(10.0).strong());
                            ui.add_space(2.0);
                            for f in &self.drive.files {
                                act(drive_row(ui, pal, f), f);
                            }
                        }
                    });
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.drive.is_busy(), egui::Button::new(tr("Refresh"))).clicked() {
                        refresh = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Close")).clicked() {
                            close = true;
                        }
                    });
                });
            });

        if disconnect {
            self.drive.disconnect();
            self.toast(ctx, tr("Drive disconnected"));
        } else if switch {
            // Forget the current account and re-run consent (with the account
            // chooser); the picker closes and reopens via the top-bar logo.
            self.drive.disconnect();
            self.drive_start();
        } else if refresh {
            self.drive.browse();
        }
        if let Some(f) = open_file {
            // Download in the background so the loading animation can spin.
            self.drive.start_download(f);
        }
        if let Some(f) = save_file {
            // Save a Drive PDF to a location the user chooses on this device.
            if let Some(dest) = platform::save_as(&f.name, "PDF", "pdf", None) {
                self.toast(ctx, tr("Saving…"));
                match self.drive.fetch_to_cache(&f) {
                    Ok(cache) => match std::fs::copy(&cache, &dest) {
                        Ok(_) => {
                            self.drive.note_opened(&f);
                            self.notify(ctx, ToastKind::Success, tr("Saved"), None);
                        }
                        Err(e) => {
                            eprintln!("folio: drive: save copy: {e}");
                            self.notify(ctx, ToastKind::Error, crate::drive::Problem::SaveFailed.message(), None);
                        }
                    },
                    Err(e) => {
                        self.drive.fail(e);
                        self.notify(ctx, ToastKind::Error, e.message(), None);
                    }
                }
            }
        }
        if self.mobile && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            close = true;
        }
        if close {
            self.drive.browsing = false;
        }
    }

    /// The Drive control was tapped: cancel a stuck sign-in, browse when
    /// connected, or start connecting. Always accepts a click, so an attempt
    /// whose redirect never arrived can't lock the control.
    #[cfg(feature = "drive")]
    pub(super) fn drive_click(&mut self, ctx: &egui::Context) {
        use crate::drive::Status;
        if matches!(self.drive.status, Status::Connecting) {
            self.drive.cancel();
        } else if matches!(self.drive.status, Status::Connected(_)) {
            self.drive.browse();
        } else if self.drive.needs_credentials() {
            let hint = crate::drive::credentials_hint();
            self.notify(ctx, ToastKind::Error, tr("Google Drive isn't set up"), Some(trf!("Add drive-credentials.json at {hint}", hint = hint)));
        } else {
            self.drive_start();
        }
    }

    /// Begin signing in to Drive. With several browser profiles around, ask
    /// which one to use first, so the sign-in lands in the right account.
    #[cfg(feature = "drive")]
    fn drive_start(&mut self) {
        let profiles = platform::browser_profiles();
        if profiles.len() > 1 {
            self.drive_chooser = Some(profiles);
        } else {
            self.drive.connect(platform::open_url);
        }
    }

    /// "Sign in with": the browser profiles, the default browser, or a link
    /// to paste anywhere.
    #[cfg(feature = "drive")]
    fn ui_drive_chooser(&mut self, ctx: &egui::Context) {
        let Some(profiles) = self.drive_chooser.clone() else { return };
        let pal = self.pal;
        enum Pick {
            Profile(usize),
            Default,
            Copy,
            Cancel,
        }
        let mut pick = None;
        egui::Window::new("drive-chooser")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .min_width(340.0)
            .max_width(340.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0_f32, pal.border)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(tr("Sign in to Drive with")).color(pal.txt).size(15.0).strong());
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, p) in profiles.iter().enumerate() {
                        let w = ui.available_width();
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.card_hov);
                        }
                        let ir = egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(18.0));
                        icon::draw(ui.painter(), Icon::Account, ir, pal.txt_dim);
                        let x = rect.left() + 36.0;
                        let tw = rect.right() - x - 8.0;
                        let f1 = egui::FontId::proportional(13.0);
                        let f2 = egui::FontId::proportional(11.0);
                        let mut sub = p.browser.to_string();
                        if !p.email.is_empty() {
                            sub = format!("{sub} · {}", p.email);
                        }
                        if i == 0 {
                            sub = format!("{sub} · {}", tr("last used"));
                        }
                        let name = fit_text(ui.painter(), &p.name, &f1, tw);
                        let sub_shown = fit_text(ui.painter(), &sub, &f2, tw);
                        ui.painter().text(egui::pos2(x, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, &name, f1, pal.txt);
                        ui.painter().text(egui::pos2(x, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, &sub_shown, f2, pal.txt_dim);
                        let resp = if name != p.name || sub_shown != sub { resp.on_hover_text(format!("{}\n{sub}", p.name)) } else { resp };
                        if resp.clicked() {
                            pick = Some(Pick::Profile(i));
                        }
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Default browser")).clicked() {
                        pick = Some(Pick::Default);
                    }
                    if ui.button(tr("Copy link")).on_hover_text(tr("Paste it in any browser to sign in")).clicked() {
                        pick = Some(Pick::Copy);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Cancel")).clicked() {
                            pick = Some(Pick::Cancel);
                        }
                    });
                });
            });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            pick = Some(Pick::Cancel);
        }
        let Some(pick) = pick else { return };
        self.drive_chooser = None;
        match pick {
            Pick::Profile(i) => self.drive.connect(|url| platform::open_url_in(url, &profiles[i])),
            Pick::Default => self.drive.connect(platform::open_url),
            Pick::Copy => {
                self.drive.connect(|url| ctx.copy_text(url.to_string()));
                if self.drive.sign_in_url.is_some() {
                    self.toast(ctx, tr("Link copied. Paste it in a browser."));
                }
            }
            Pick::Cancel => {}
        }
    }

    /// When each document was last opened (0 = never), for "Continue reading".
    /// The name a document is shown under: its file name tidied, or the
    /// title stored in it when the name says nothing.
    fn shown_name(&self, pdf: &PdfEntry) -> String {
        let meta = self.index.docs.get(&pdf.id);
        display_title_by(&pdf.name, meta.map(|m| m.title.as_str()), meta.map(|m| m.author.as_str()).filter(|a| !a.trim().is_empty()))
    }

    /// A tooltip for a document: its title, and its file name when that
    /// differs.
    fn name_tip(&self, pdf: &PdfEntry) -> String {
        let shown = self.shown_name(pdf);
        let file = one_line(&pdf.name);
        if shown == file { shown } else { format!("{shown}\n{file}") }
    }

    fn last_read(&self, id: &str) -> u64 {
        self.data.positions.get(id).filter(|r| r.pages > 0).map_or(0, |r| r.opened)
    }

    /// Take a document out of "Continue reading". Its page is kept, so it
    /// still opens where it was left, and opening it brings it back.
    fn forget_recent(&mut self, ctx: &egui::Context, id: &str) {
        if let Some(pos) = self.data.positions.get_mut(id) {
            pos.opened = 0;
            self.save();
            self.notify(ctx, ToastKind::Info, tr("Removed from Continue reading"), Some(tr("Opening it again brings it back.").to_string()));
        }
    }

    fn filtered_pdfs(&self) -> Vec<PdfEntry> {
        let q = self.search.to_lowercase();
        // A topic shows what's filed in it and in its subtopics.
        let within = match &self.filter {
            Filter::Topic(id) => self.data.topic_subtree(id),
            _ => HashSet::new(),
        };
        let alike: HashMap<String, f32> = match &self.filter {
            Filter::Similar(id) => self.corpus().similar(id, SIMILAR_FLOOR).into_iter().take(40).collect(),
            _ => HashMap::new(),
        };
        let mut out: Vec<PdfEntry> = self
            .data
            .pdfs
            .iter()
            .filter(|p| match &self.filter {
                Filter::All => true,
                Filter::Reading => self.last_read(&p.id) > 0,
                Filter::Unsorted => p.topic_ids.is_empty(),
                Filter::Topic(_) => p.topic_ids.iter().any(|t| within.contains(t)),
                Filter::Tag(id) => p.tag_ids.iter().any(|t| t == id),
                Filter::Similar(id) => &p.id == id || alike.contains_key(&p.id),
            })
            .cloned()
            .collect();
        if !q.trim().is_empty() {
            // Best matches first.
            let hits = self.search_hits();
            out.retain(|p| hits.contains_key(&p.id));
            out.sort_by_key(|p| std::cmp::Reverse(hits.get(&p.id).map_or(0, |h| h.score)));
        } else if matches!(self.filter, Filter::Reading) {
            out.sort_by_key(|p| std::cmp::Reverse(self.last_read(&p.id)));
        } else if let Filter::Similar(id) = &self.filter {
            // The document itself first, then the most alike.
            out.sort_by(|a, b| (&b.id == id).cmp(&(&a.id == id)).then_with(|| alike.get(&b.id).unwrap_or(&0.0).total_cmp(alike.get(&a.id).unwrap_or(&0.0))));
        }
        out
    }

    /// Show the documents like `id`, or say why there are none.
    fn show_similar(&mut self, ctx: &egui::Context, id: &str) {
        let found = self.corpus().similar(id, SIMILAR_FLOOR).len();
        if found == 0 {
            let msg = if self.index.docs.get(id).is_none_or(|m| m.text.is_empty() && m.title.is_empty()) { tr("Folio hasn't read this document yet, or it has no text.") } else { tr("Nothing in the library is much like it.") };
            self.notify(ctx, ToastKind::Info, tr("No similar documents"), Some(msg.to_string()));
            return;
        }
        self.search.clear();
        self.filter = Filter::Similar(id.to_string());
    }

    /// "Like “Name”", for the Similar view's title.
    fn similar_title(&self, id: &str) -> String {
        trf!("Like “{name}”", name = self.data.pdfs.iter().find(|p| p.id == id).map(|p| p.name.as_str()).unwrap_or(""))
    }

    /// Every read document as weighted terms, for "Similar documents".
    /// Built again when the index changes.
    fn corpus(&self) -> std::rc::Rc<crate::semantic::Corpus> {
        let mut c = self.corpus_cache.borrow_mut();
        if c.0 != self.index.generation {
            let names: HashMap<&str, String> = self.data.pdfs.iter().map(|p| (p.id.as_str(), std::path::Path::new(&p.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default())).collect();
            let docs = self.index.docs.iter().filter(|(id, m)| names.contains_key(id.as_str()) && m.size > 0).map(|(id, m)| (id.as_str(), m.profile(), names[id.as_str()].clone()));
            *c = (self.index.generation, std::rc::Rc::new(crate::semantic::Corpus::build(docs)));
        }
        c.1.clone()
    }

    fn add_pdfs(&mut self, ctx: &egui::Context, paths: Vec<std::path::PathBuf>) {
        let mut added = 0;
        let mut dup = 0;
        let now = ctx.input(|i| i.time);
        self.fresh.clear();
        for path in paths {
            let ps = path.to_string_lossy().to_string();
            // One already in the library shines too, so it can be found.
            if let Some(p) = self.data.pdfs.iter().find(|p| p.path == ps) {
                self.fresh.insert(p.id.clone(), now);
                dup += 1;
                continue;
            }
            let entry = self.new_entry(&path);
            self.fresh.insert(entry.id.clone(), now);
            self.data.pdfs.push(entry);
            added += 1;
        }
        if !self.fresh.is_empty() {
            // Make sure they're in view: drop a search or a filter that would
            // hide them.
            let shown: HashSet<String> = self.filtered_pdfs().into_iter().map(|p| p.id).collect();
            if self.fresh.keys().any(|id| !shown.contains(id)) {
                self.search.clear();
                self.filter = Filter::All;
            }
            self.scroll_to_fresh = true;
        }
        if added > 0 {
            self.save();
        }
        let msg = match (added, dup) {
            (0, 0) => None,
            (0, _) => Some(tr("Already in your library").to_string()),
            (1, 0) => Some(tr("1 document added").to_string()),
            (a, 0) => Some(trf!("{n} documents added", n = a)),
            (a, d) => Some(trf!("{a} added, {d} already there", a = a, d = d)),
        };
        if let Some(msg) = msg {
            self.toast(ctx, &msg);
        }
    }

    /// A library entry for `path`, filed under the topic or tag being viewed.
    fn new_entry(&self, path: &std::path::Path) -> PdfEntry {
        let name = one_line(path.file_stem().and_then(|s| s.to_str()).unwrap_or("untitled"));
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let added_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let topic_ids = match &self.filter {
            Filter::Topic(id) => vec![id.clone()],
            _ => vec![],
        };
        let tag_ids = match &self.filter {
            Filter::Tag(id) => vec![id.clone()],
            _ => vec![],
        };
        PdfEntry {
            id: uuid::Uuid::new_v4().to_string(),
            path: path.to_string_lossy().to_string(),
            name,
            size,
            added: added_ms,
            topic_ids,
            legacy_topic_id: None,
            tag_ids,
            exists: true,
        }
    }

    /// Open a PDF file in the reader, adding it to the library first if it is
    /// not there yet (so its highlights and reading position are kept).
    fn open_path(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        if !path.is_file() {
            self.notify(ctx, ToastKind::Error, tr("File not found"), Some(path.display().to_string()));
            return;
        }
        // Library paths are stored as given; compare canonical forms so the
        // same file reached by another route is still recognised.
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = canon(&path);
        let existing = self.data.pdfs.iter().find(|p| canon(std::path::Path::new(&p.path)) == want).cloned();
        let entry = match existing {
            Some(mut e) => {
                e.exists = true;
                e
            }
            None => {
                let e = self.new_entry(&path);
                self.data.pdfs.push(e.clone());
                self.save();
                e
            }
        };
        self.open_reader(&entry);
    }

    /// File → Open: pick a PDF and read it.
    fn open_dialog(&mut self, ctx: &egui::Context) {
        if platform::builtin_picker() {
            self.browser = Some(FileBrowser::new(PickFor::Open));
        } else if let Some(path) = platform::pick_pdf() {
            self.open_path(ctx, path);
        }
    }

    /// Choose a library file (exported earlier) and merge it in.
    pub(super) fn import_dialog(&mut self, ctx: &egui::Context) {
        if platform::builtin_picker() {
            self.browser = Some(FileBrowser::new(PickFor::Import));
        } else if let Some(path) = platform::pick_json() {
            self.import_library(ctx, &path);
        }
    }

    fn import_library(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        let incoming = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<AppData>(&t).ok());
        match incoming {
            Some(incoming) => {
                merge_into(&mut self.data, incoming);
                self.save();
                self.notify(ctx, ToastKind::Success, tr("Library imported"), None);
            }
            None => self.notify(ctx, ToastKind::Error, tr("Import failed"), None),
        }
    }

    /// "Add documents": choose files to add to the library.
    fn add_dialog(&mut self, ctx: &egui::Context) {
        if platform::builtin_picker() {
            self.browser = Some(FileBrowser::new(PickFor::Add));
        } else if let Some(files) = platform::pick_pdfs() {
            self.add_pdfs(ctx, files);
        }
    }

    /// Remember the page and zoom of the open document for next time.
    fn remember_position(&mut self) {
        if let Some(r) = &self.reader {
            if r.page_count > 0 {
                self.data
                    .positions
                    .insert(r.pdf_id.clone(), ReadPos { page: r.current_page, zoom: r.zoom, pages: r.page_count, opened: now_ms(), anchor: r.anchors.get(r.current_page as usize - 1).copied(), rot: r.rot, book: Some(r.book) });
                self.save();
            }
        }
    }

    /// Leave the reader for the library.
    /// Full screen: a small bar of icons (tools, contents, leave full screen)
    /// that slides down while the cursor is near the top of the screen. A
    /// finger can't hover, so on a touch screen a tap on the page (or on the
    /// top edge) opens it and it stays until the next tap.
    fn ui_full_bar(&mut self, ctx: &egui::Context, now: f64, want_full: &mut Option<bool>, toggle_outline: &mut bool, book_set: &mut Option<bool>) {
        let pal = self.pal;
        let id = sid("full-bar");
        let screen = ctx.screen_rect();
        let last = ctx.data(|d| d.get_temp::<Rect>(id));
        let near = if self.touch {
            // A finger touching the top edge opens it.
            let edge = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()).flatten());
            if edge.is_some_and(|p| p.y < screen.top() + 48.0) {
                self.peek = true;
            }
            false
        } else {
            let pointer = ctx.input(|i| i.pointer.hover_pos());
            pointer.is_some_and(|p| p.y < screen.top() + 60.0 || last.is_some_and(|r| r.expand(16.0).contains(p)))
        };
        // Shown for a moment on entering, so it's clear where it lives.
        let fresh = now - self.full_since < 2.0;
        if fresh {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let t = ctx.animate_bool_with_time(id.with("t"), near || fresh || self.peek, motion(0.18));
        if t <= 0.0 {
            ctx.data_mut(|d| d.remove::<Rect>(id));
            return;
        }
        let outline = self.show_outline;
        // Fingertip-sized buttons when used by touch.
        let sz = if self.touch { 44.0 } else { 32.0 };
        let Some(r) = &mut self.reader else { return };
        let active_bg = pal.accent.gamma_multiply(0.32);
        let out = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 10.0 - (1.0 - t) * 60.0])
            .show(ctx, |ui| {
                ui.set_opacity(t);
                egui::Frame::new()
                    .fill(pal.panel)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(12))
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(70) })
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if icon::toggle(ui, Icon::Contents, sz, pal.txt, active_bg, pal.card_hov, outline).on_hover_text(tr("Contents")).clicked() {
                                *toggle_outline = true;
                            }
                            if icon::toggle(ui, Icon::Book, sz, pal.txt, active_bg, pal.card_hov, r.book).on_hover_text(tr("Book layout")).clicked() {
                                *book_set = Some(!r.book);
                            }
                            ui.separator();
                            for (tool, ic, tip) in [
                                (ReaderTool::Pan, Icon::Hand, tip("Move", "1")),
                                (ReaderTool::Select, Icon::Cursor, tip("Select", "2")),
                                (ReaderTool::Highlight, Icon::Marker, tip("Highlight", "3")),
                                (ReaderTool::Note, Icon::Note, tip("Note", "4")),
                                (ReaderTool::Text, Icon::Text, tip("Text box", "5")),
                            ] {
                                if icon::toggle(ui, ic, sz, pal.txt, active_bg, pal.card_hov, r.tool == tool).on_hover_text(tip).clicked() {
                                    r.tool = tool;
                                }
                            }
                            ui.separator();
                            if icon::button(ui, Icon::Minimize, sz, pal.txt, pal.card_hov).on_hover_text(tip("Leave full screen", "Esc")).clicked() {
                                *want_full = Some(false);
                            }
                        });
                    });
            });
        ctx.data_mut(|d| d.insert_temp(id, out.response.rect));
    }

    /// Switch the open document between scrolling down and turning pages
    /// like a book, keeping the page being read. Other documents (and other
    /// tabs) keep their own layout.
    pub(super) fn set_book(&mut self, on: bool) {
        if let Some(r) = self.reader.as_mut() {
            r.book = on;
            r.glide = None;
            r.fit = Some(if on { Fit::Page } else { Fit::Width });
            r.scroll_to = Some((r.current_page.max(1), 0.0));
            r.book_drag = None;
            r.book_slide0 = 0.0;
        }
        self.remember_position();
    }

    fn set_full(&mut self, ctx: &egui::Context, on: bool) {
        self.full = on;
        self.full_since = ctx.input(|i| i.time);
        self.peek = false;
        // The touch layout has no full-screen bar: it hides its own bars.
        self.m_immersive = on && self.mobile;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    fn close_reader_view(&mut self) {
        self.remember_position();
        self.view = View::Library;
    }

    /// The notification at the bottom of the window, while it lasts.
    fn ui_toast(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        if let Some(t) = self.toast.clone() {
            let now = ctx.input(|i| i.time);
            if now < t.until {
                let (ic, accent) = match t.kind {
                    ToastKind::Info => (Icon::Info, pal.txt_dim),
                    ToastKind::Success => (Icon::Success, Color32::from_rgb(0x4c, 0xb7, 0x82)),
                    ToastKind::Error => (Icon::Error, Color32::from_rgb(0xe0, 0x5d, 0x5d)),
                };
                // Wrap instead of running off-screen: at most 460pt wide, and
                // never wider than the window allows.
                let max_w = (ctx.screen_rect().width() - 48.0).clamp(160.0, 460.0);
                // In over 0.2 s, out over the last 0.25 s, eased.
                let k_in = ((now - t.born) / 0.2).clamp(0.0, 1.0) as f32;
                let k_out = ((t.until - now) / 0.25).clamp(0.0, 1.0) as f32;
                let k = k_in.min(k_out);
                let k = 1.0 - (1.0 - k) * (1.0 - k);
                let area = egui::Area::new(egui::Id::new("toast"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -20.0 + 14.0 * (1.0 - k)])
                    .show(ctx, |ui| {
                        ui.multiply_opacity(k);
                        egui::Frame::new()
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, if t.kind == ToastKind::Error { accent.gamma_multiply(0.7) } else { pal.border }))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin { left: 12, right: 14, top: 10, bottom: 10 })
                            .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(60) })
                            .show(ui, |ui| {
                                ui.set_max_width(max_w);
                                ui.horizontal_top(|ui| {
                                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                    icon::draw(ui.painter(), ic, ir, accent);
                                    ui.add_space(4.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add(egui::Label::new(egui::RichText::new(&t.title).color(pal.txt).size(13.0).strong()).wrap());
                                        if let Some(d) = &t.detail {
                                            ui.add(egui::Label::new(egui::RichText::new(d).color(pal.txt_dim).size(12.0)).wrap());
                                        }
                                    });
                                });
                            });
                    });
                let resp = area.response.interact(Sense::click());
                if resp.clicked() {
                    self.toast = None;
                } else {
                    if resp.hovered() {
                        // Hold it open while the pointer is on it.
                        if let Some(t) = &mut self.toast {
                            t.until = t.until.max(now + 1.5);
                        }
                    }
                    if k < 1.0 || t.until - now < 0.3 {
                        ctx.request_repaint();
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64((t.until - now - 0.25).max(0.02)));
                    }
                }
            } else {
                self.toast = None;
            }
        }
    }

    /// Whether the open document has highlights not yet saved into its file.
    fn reader_unsaved(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| self.data.unsaved.contains(&r.pdf_id))
    }

    /// Write the open document's highlights into a PDF: the document itself,
    /// or (`copy`) a new file chosen by the user.
    fn save_document(&mut self, ctx: &egui::Context, copy: bool) {
        let Some(r) = &self.reader else { return };
        if r.page_count == 0 || r.saving {
            return;
        }
        if !crate::doc::writable(&r.path) {
            self.toast(ctx, tr(engine::ONLY_PDF));
            return;
        }
        let dest = if copy {
            let original = std::path::Path::new(&r.path);
            let Some(mut dest) = platform::save_as(&format!("{} (annotated).pdf", r.name), "PDF", "pdf", original.parent()) else { return };
            if dest.extension().is_none() {
                dest.set_extension("pdf");
            }
            dest.to_string_lossy().into_owned()
        } else {
            r.path.clone()
        };
        let highlights: Vec<SaveHighlight> = self
            .data
            .highlights
            .get(&r.pdf_id)
            .map(|v| {
                v.iter()
                    .map(|h| SaveHighlight {
                        page: h.page.saturating_sub(1),
                        rects: h.rects.iter().map(|q| [q.x, q.y, q.w, q.h]).collect(),
                        color: h.color.clone(),
                        note: h.note.clone(),
                        kind: h.kind,
                        size: h.size,
                        style: h.style,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.worker.send(Req::Save { path: r.path.clone(), dest, highlights });
        if let Some(r) = &mut self.reader {
            r.saving = true;
            r.saved_seq = r.edit_seq;
        }
        self.toast(ctx, tr("Saving…"));
    }

    /// Apply a highlight edit to the open document (no undo bookkeeping).
    fn apply_edit(&mut self, edit: &Edit) {
        let Some(r) = &mut self.reader else { return };
        let id = r.pdf_id.clone();
        r.edit_seq += 1;
        match edit {
            Edit::Add(h) => {
                self.data.highlights.entry(id.clone()).or_default().push(h.clone());
                r.selection = None;
            }
            Edit::Change(_, after) => {
                if let Some(x) = self.data.highlights.get_mut(&id).and_then(|v| v.iter_mut().find(|x| x.id == after.id)) {
                    *x = after.clone();
                }
            }
            Edit::Remove(h) => {
                if let Some(v) = self.data.highlights.get_mut(&id) {
                    v.retain(|x| x.id != h.id);
                }
                if r.pending_delete.as_ref().is_some_and(|(d, _)| d == &h.id) {
                    r.pending_delete = None;
                }
            }
        }
        // Only a PDF can hold them; another book's stay in Folio.
        if crate::doc::writable(&r.path) {
            self.data.unsaved.insert(id);
        }
        self.save();
    }

    /// Open the note dialog for a highlight or pinned note (`is_new`: a note
    /// not yet on the page, added when it is saved with some text).
    fn start_note(&mut self, mark: PdfHighlight, is_new: bool) {
        let Some(r) = &mut self.reader else { return };
        r.pending_delete = None;
        let size = if mark.size > 0.0 { mark.size } else { TEXT_SIZES[1].0 };
        self.note_edit = Some(NoteEdit { pdf_id: r.pdf_id.clone(), text: mark.note.clone(), color: mark.color.clone(), size, style: mark.style, mark, is_new });
    }

    /// The note dialog: write, recolour or delete a note or text box.
    /// Closing it with Escape or a click outside keeps what was written;
    /// Cancel drops it.
    fn ui_note_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut ne) = self.note_edit.take() else { return };
        let Some(r) = self.reader.as_ref().filter(|r| r.pdf_id == ne.pdf_id) else { return };
        let (w_pts, h_pts) = r.pages.get(ne.mark.page.saturating_sub(1) as usize).and_then(|s| s.size_pts).unwrap_or(r.default_size);
        let pal = self.pal;
        let mobile = self.mobile;
        let kind = ne.mark.kind;
        let outside = backdrop(ctx, "note-backdrop");
        let (esc, cmd_enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.modifiers.command && i.key_pressed(egui::Key::Enter)));
        let (mut save, mut drop, mut delete) = (false, false, false);
        let (title, ic, tint, hint) = match kind {
            MarkKind::Note => (tr("Note"), Icon::Note, parse_hex(&ne.color), tr("Write a note…")),
            MarkKind::Text => (tr("Text box"), Icon::Text, pal.accent, tr("Type the text…")),
            MarkKind::Highlight => (tr("Note on a highlight"), Icon::Note, parse_hex(&ne.color), tr("Write a note…")),
        };
        let page = trf!("Page {p}", p = ne.mark.page);
        dialog(ctx, &pal, "note", |ui| {
            dialog_header(ui, &pal, ic, tint, title, Some(&page));
            if kind.is_highlight() && !ne.mark.text.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(format!("“{}”", clip_chars(&ne.mark.text, 180))).italics().color(pal.txt_dim).size(12.5)).wrap());
                ui.add_space(8.0);
            }
            // A text box is written in its own typeface (the page shows the
            // rest of its style as it changes).
            let edit_px = if mobile { 17.0 } else { 14.0 };
            let edit_font = if kind == MarkKind::Text { textbox::font_id(&ne.style, edit_px) } else { egui::FontId::proportional(edit_px) };
            let resp = ui.add(
                egui::TextEdit::multiline(&mut ne.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(if mobile { 4 } else { 6 })
                    .char_limit(4000)
                    .font(edit_font)
                    .margin(egui::Margin::symmetric(8, if mobile { 10 } else { 6 }))
                    .hint_text(egui::RichText::new(hint).color(pal.txt_dim.gamma_multiply(0.55))),
            );
            if ui.memory(|m| m.focused().is_none()) {
                resp.request_focus();
            }
            let can_delete = !ne.is_new && (!kind.is_highlight() || !ne.mark.note.is_empty());
            if !kind.is_highlight() || can_delete {
                ui.add_space(8.0);
                let row_h = if mobile { 44.0 } else { 26.0 };
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = if mobile { 2.0 } else { 6.0 };
                    let d = if mobile { 40.0 } else { 20.0 };
                    let colors: &[&str] = match kind {
                        MarkKind::Note => HL_COLORS,
                        MarkKind::Text => &TEXT_COLORS,
                        MarkKind::Highlight => &[],
                    };
                    for c in colors {
                        if color_dot(ui, &pal, c, d, &ne.color == c).clicked() {
                            ne.color = c.to_string();
                        }
                    }
                    if kind == MarkKind::Text {
                        ui.add_space(if mobile { 6.0 } else { 10.0 });
                        for (sz, label) in TEXT_SIZES {
                            if size_chip(ui, &pal, *sz, d, ne.size == *sz).on_hover_text(tr(label)).clicked() {
                                ne.size = *sz;
                            }
                        }
                    }
                    if can_delete {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let size = if mobile { 44.0 } else { 26.0 };
                            let label = match kind {
                                MarkKind::Note => tr("Delete note"),
                                MarkKind::Text => tr("Delete text box"),
                                MarkKind::Highlight => tr("Remove note"),
                            };
                            if icon::button(ui, Icon::Trash, size, DANGER, DANGER.gamma_multiply(0.18)).on_hover_text(label).clicked() {
                                delete = true;
                            }
                        });
                    }
                });
            }
            if kind == MarkKind::Text {
                ui.add_space(if mobile { 4.0 } else { 6.0 });
                textbox::style_controls(ui, &pal, mobile, &mut ne.style, &mut ne.size);
            }
            let (ok, cancel) = dialog_buttons_ex(ui, &pal, tr("Save"), true, false, false);
            save |= ok || cmd_enter;
            drop |= cancel && !esc;
        });
        // Escape or a click outside: keep what was written.
        if !save && !drop && !delete && (esc || outside) {
            save = true;
        }
        if !(save || drop || delete) {
            self.note_edit = Some(ne);
            return;
        }
        let text = if kind == MarkKind::Text { ne.text.trim_end().trim_start_matches('\n').to_string() } else { ne.text.trim().to_string() };
        let mut after = PdfHighlight { note: text.clone(), ..ne.mark.clone() };
        if !kind.is_highlight() {
            after.color = ne.color.clone();
        }
        if kind == MarkKind::Text {
            // Size the box to its text, kept on the page.
            after.size = ne.size;
            after.style = ne.style;
            textbox::fit(ctx, &mut after, w_pts, h_pts);
            // The next new box starts out the same (but as wide as its text).
            if save {
                if let Some(r) = self.reader.as_mut() {
                    r.text_style = crate::model::TextStyle { wrap: false, ..ne.style };
                    r.text_size = ne.size;
                    r.text_color = ne.color.clone();
                }
            }
        }
        let changed = after.note != ne.mark.note || after.color != ne.mark.color || after.size != ne.mark.size || after.style != ne.mark.style || after.rects != ne.mark.rects;
        let edit = if delete {
            if kind.is_highlight() {
                Some(Edit::Change(ne.mark.clone(), PdfHighlight { note: String::new(), ..ne.mark.clone() }))
            } else {
                Some(Edit::Remove(ne.mark.clone()))
            }
        } else if drop {
            None
        } else if ne.is_new {
            (!text.trim().is_empty()).then_some(Edit::Add(after))
        } else if !kind.is_highlight() && text.trim().is_empty() {
            // Emptied out, it is gone (Ctrl+Z brings it back).
            Some(Edit::Remove(ne.mark.clone()))
        } else {
            changed.then_some(Edit::Change(ne.mark.clone(), after))
        };
        if let Some(e) = edit {
            self.edit(e);
        }
    }

    /// Make a highlight edit the user can undo.
    fn edit(&mut self, edit: Edit) {
        self.apply_edit(&edit);
        if let Some(r) = &mut self.reader {
            r.undo.push(edit);
            r.redo.clear();
        }
    }

    fn undo(&mut self, ctx: &egui::Context) {
        let Some(e) = self.reader.as_mut().and_then(|r| r.undo.pop()) else { return };
        self.apply_edit(&e.inverse());
        if let Some(r) = &mut self.reader {
            r.redo.push(e);
        }
        self.toast(ctx, tr("Undone"));
    }

    fn redo(&mut self, ctx: &egui::Context) {
        let Some(e) = self.reader.as_mut().and_then(|r| r.redo.pop()) else { return };
        self.apply_edit(&e);
        if let Some(r) = &mut self.reader {
            r.undo.push(e);
        }
        self.toast(ctx, tr("Redone"));
    }

    fn open_reader(&mut self, pdf: &PdfEntry) {
        if !pdf.exists {
            self.engine_err = Some(format!("{}: {}", tr("File not found"), pdf.path));
            return;
        }
        let name = self.shown_name(pdf);
        self.open_reader_path(pdf.id.clone(), pdf.path.clone(), name);
    }

    /// Open the reader on an explicit local path. `id` keys the document's
    /// highlights, so a stable id (e.g. a Drive file id) keeps them across runs.
    fn open_reader_path(&mut self, id: String, path: String, name: String) {
        // In a window of its own already: that window comes forward.
        if self.focus_window_of(&id) {
            return;
        }
        // Already open in another tab: go back to it, where it was.
        if self.reader.as_ref().is_none_or(|r| r.pdf_id != id) {
            if let Some(i) = self.tabs.iter().position(|t| t.id == id && t.path == path && t.parked.is_some()) {
                if self.can_switch_tab() {
                    let r = self.tabs[i].parked.take().expect("checked above");
                    self.park_reader();
                    self.worker.send(Req::Open(r.path.clone()));
                    self.reader = Some(*r);
                    self.view = View::Reader;
                    return;
                }
            }
        }
        // The one on screen waits in its tab (unless this reopens it).
        if self.reader.as_ref().is_some_and(|r| r.pdf_id != id) && self.can_switch_tab() {
            self.park_reader();
        }
        self.add_tab(&id, &path, &name);
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.parked = None;
        }
        self.remember_position();
        // Ask the worker to (re)open the document; pages/chars stream in later.
        self.worker.send(Req::Close);
        self.worker.send(Req::Open(path.clone()));
        let pos = self.data.positions.get(&id).copied();
        // Each document keeps its own layout; a new one takes the default.
        let book = pos.and_then(|p| p.book).unwrap_or(self.data.book);
        let path_for_kind = path.clone();
        let marks_at_open = (!self.data.unsaved.contains(&id)).then(|| self.data.highlights.get(&id).cloned().unwrap_or_default());
        self.reader = Some(Reader {
            pdf_id: id,
            path,
            name,
            page_count: 0,
            default_size: (595.0, 842.0),
            rot: pos.map_or(0, |p| p.rot % 4),
            zoom: pos.map(|p| p.zoom.clamp(ZOOM_MIN, ZOOM_MAX)).unwrap_or(1.4),
            pages: Vec::new(),
            current_page: 1,
            hl_color: HL_COLORS[0].to_string(),
            text_color: TEXT_COLORS[0].to_string(),
            text_size: TEXT_SIZES[1].0,
            text_style: Default::default(),
            text_drag: None,
            text_resize: None,
            selection: None,
            open_failed: None,
            scroll_offset: 0.0,
            scroll_max: None,
            scroll_x: 0.0,
            force_x: None,
            pending_delete: None,
            outline: Vec::new(),
            scroll_to: None,
            jump_input: String::new(),
            tool: ReaderTool::Pan,
            collapsed: HashSet::new(),
            // A book opens showing whole pages; on a phone, scrolled pages
            // always open filling the width.
            fit: if book {
                Some(Fit::Page)
            } else if self.mobile {
                Some(Fit::Width)
            } else {
                None
            },
            pending_zoom: None,
            glide: None,
            zoom_changed_at: 0.0,
            restore_page: pos.map(|p| p.page).filter(|&p| p > 1),
            flow: crate::doc::Kind::by_name(std::path::Path::new(&path_for_kind)) == Some(crate::doc::Kind::Epub),
            anchors: Vec::new(),
            flow_anchor: pos.and_then(|p| p.anchor),
            viewport: Vec2::new(800.0, 600.0),
            saving: false,
            edit_seq: 0,
            saved_seq: 0,
            // Searches of documents in other tabs never pass for this one's.
            find: Find { gen: now_ms() << 8, ..Find::default() },
            undo: Vec::new(),
            redo: Vec::new(),
            thumbs: HashMap::new(),
            thumbs_requested: HashSet::new(),
            thumb_follow: 0,
            last_scroll_at: -10.0,
            last_offset: 0.0,
            set_offset: None,
            lever_grab: None,
            touch_sel: None,
            pan_axis: None,
            tone_shown: self.tone,
            pan_vel: Vec2::ZERO,
            lever_off: false,
            trim: false,
            ink: None,
            lever_seen: -10.0,
            view_top: None,
            link_back: None,
            reload_at: None,
            link_back_at: 0.0,
            book,
            book_drag: None,
            book_drag_from: 0.0,
            book_vel: 0.0,
            book_slide0: 0.0,
            book_t0: -10.0,
            book_p: 1.0,
            book_wheel: 0.0,
            book_wheel_at: -10.0,
            book_wheel_used: false,
            book_press: None,
            book_zoom: None,
            book_pinched: false,
            book_pan: Vec2::ZERO,
            book_edge: (true, true),
            book_stop_glide: false,
            sign: None,
            marks_at_open,
        });
        self.m_immersive = false;
        self.peek = false;
        self.m_menu = None;
        self.view = View::Reader;
    }

    // ── Worker results ───────────────────────────────────────────────────────
    fn handle_res(&mut self, ctx: &egui::Context, res: Res) {
        match res {
            Res::EngineError(e) => {
                self.engine_err = Some(e);
                // Nothing can render now — resolve any pending covers to a badge.
                for c in self.covers.values_mut() {
                    if matches!(c, Cover::Loading) {
                        *c = Cover::Failed;
                    }
                }
            }
            Res::Opened { path, page_count, first_size } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        r.page_count = page_count;
                        r.default_size = first_size;
                        r.pages = (0..page_count).map(|_| PageSlot::default()).collect();
                        r.scroll_max = None;
                        // Mark it as just opened, for "Continue reading".
                        let pos = self.data.positions.entry(r.pdf_id.clone()).or_insert(ReadPos { page: 1, zoom: r.zoom, pages: 0, opened: 0, anchor: None, rot: r.rot, book: Some(r.book) });
                        pos.pages = page_count;
                        pos.opened = now_ms();
                        self.mark_unsaved();
                    }
                }
            }
            Res::Outline { path, items } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        r.collapsed = if self.data.contents_folded { outline_branches(&items) } else { HashSet::new() };
                        r.outline = items;
                    }
                }
            }
            Res::Sizes { path, sizes, anchors } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        for (slot, size) in r.pages.iter_mut().zip(sizes) {
                            slot.size_pts = Some(size);
                        }
                        r.anchors = anchors;
                        r.scroll_max = None; // the pages end elsewhere now
                        // Marks pinned to words move to the pages those
                        // words are on now (for the Highlights list).
                        if !r.anchors.is_empty() {
                            if let Some(list) = self.data.highlights.get_mut(&r.pdf_id) {
                                for h in list.iter_mut() {
                                    if let Some([a, _]) = h.words {
                                        h.page = page_of_word(&r.anchors, a);
                                    }
                                }
                            }
                        }
                        // A flowing book comes back to the same words, on
                        // whichever page they landed now.
                        let back = r.flow_anchor.filter(|_| !r.anchors.is_empty());
                        if let Some(a) = back {
                            r.flow_anchor = None;
                            r.restore_page = None;
                            let page = page_of_word(&r.anchors, a);
                            r.scroll_to = Some((page.min(r.page_count), 0.0));
                        }
                        // Exact sizes are needed to land on the right spot.
                        if let Some(p) = r.restore_page.take() {
                            r.scroll_to = Some((p.min(r.page_count), 0.0));
                        }
                        if let Some(off) = r.reload_at.take() {
                            r.scroll_to = None;
                            r.set_offset = Some(off);
                        }
                    }
                }
            }
            Res::OpenFailed { path, err } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        r.open_failed = Some(err);
                    }
                }
            }
            Res::Page { path, page, scale, tone, size_pts, img } => {
                let want = self.page_tone();
                if let Some(r) = &mut self.reader {
                    if r.path == path && tone == want {
                        // Not a bitmap that's already been replaced by a newer
                        // request (the old one stays on screen until it lands),
                        // nor one for a page released meanwhile: each would
                        // be a large texture upload for nothing.
                        let superseded = |s: &PageSlot| s.requested_scale < 0.0 || ((s.requested_scale - scale).abs() > 1e-3 && s.texture.is_some());
                        // On a phone, where the ink is (for trimming margins
                        // in the book layout), once a page.
                        let ink = if self.mobile && r.pages.get(page as usize).is_some_and(|s| !s.inked) { Some(ink_box(&img)) } else { None };
                        if let Some(found) = ink {
                            r.pages[page as usize].inked = true;
                            if let Some(b) = found {
                                r.ink = Some(match r.ink {
                                    Some(u) => [u[0].min(b[0]), u[1].min(b[1]), u[2].max(b[2]), u[3].max(b[3])],
                                    None => b,
                                });
                            }
                        }
                        if let Some(slot) = r.pages.get_mut(page as usize).filter(|s| !superseded(s)) {
                            let tex = upload(ctx, &format!("pg-{}-{}", r.pdf_id, page), img);
                            slot.texture = Some(tex);
                            slot.rendered_scale = scale;
                            slot.size_pts = Some(size_pts);
                        }
                    }
                }
            }
            Res::Chars { path, page, chars, links, words } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        if let Some(slot) = r.pages.get_mut(page as usize) {
                            slot.chars = Some(chars);
                            slot.links = Some(links);
                            slot.words = (!words.is_empty()).then_some(words);
                        }
                    }
                }
            }
            Res::Cover { id, img } => {
                let cover = match img {
                    Some(color) => Cover::Ready(upload(ctx, &format!("cover-{id}"), color)),
                    None => Cover::Failed,
                };
                self.covers.insert(id, cover);
            }
            Res::Imported { path, highlights } => self.merge_file_highlights(&path, highlights),
            Res::Thumb { path, page, tone, img } => {
                let want = self.page_tone();
                if let Some(r) = &mut self.reader {
                    if r.path == path && tone == want && r.thumbs_requested.contains(&page) {
                        let tex = ctx.load_texture(format!("th-{}-{page}", r.pdf_id), img, egui::TextureOptions::LINEAR);
                        r.thumbs.insert(page, tex);
                    }
                }
            }
            Res::SearchHits { gen, page, matches } => {
                if let Some(r) = &mut self.reader {
                    if r.find.gen == gen {
                        for m in matches {
                            r.find.hits.push((page, m));
                            // Start at the first match from the current page on.
                            if r.find.current.is_none() && page + 1 >= r.current_page {
                                r.find.current = Some(r.find.hits.len() - 1);
                                jump_to_hit(r);
                            }
                        }
                    }
                }
            }
            r @ (Res::LabProgress { .. } | Res::LabDone { .. } | Res::LabInfo { .. } | Res::LabThumb { .. }) => self.lab_res(ctx, r),
            Res::SearchDone { gen } => {
                if let Some(r) = &mut self.reader {
                    if r.find.gen == gen {
                        r.find.done = true;
                        // Nothing after the current page: wrap to the first match.
                        if r.find.current.is_none() && !r.find.hits.is_empty() {
                            r.find.current = Some(0);
                            jump_to_hit(r);
                        }
                    }
                }
            }
            Res::Signed { path, dest, result } => self.signed_result(ctx, path, dest, result),
            Res::Profile { id, profile } => self.got_profile(id, profile),
            Res::Saved { path, dest, result } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        r.saving = false;
                    }
                }
                match result {
                    Ok(()) => {
                        let fname = std::path::Path::new(&dest)
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_else(|| dest.clone());
                        if same_file(&dest, &path) {
                            // The document itself now carries the highlights.
                            if let Some(r) = &self.reader {
                                if r.path == path && r.edit_seq == r.saved_seq {
                                    self.data.unsaved.remove(&r.pdf_id);
                                }
                            }
                            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                            let mut refresh = Vec::new();
                            for p in self.data.pdfs.iter_mut().filter(|p| p.path == path) {
                                p.size = size;
                                refresh.push(p.id.clone());
                            }
                            for id in refresh {
                                self.covers.remove(&id); // re-render with highlights
                            }
                            self.save();
                        }
                        self.notify(ctx, ToastKind::Success, &trf!("Saved “{name}”", name = fname), None);
                    }
                    Err(e) => {
                        let fname = std::path::Path::new(&dest)
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_else(|| dest.clone());
                        let mut detail = e;
                        if !same_file(&dest, &path) || detail == tr(engine::SIGNED) {
                            // nothing to add
                        } else {
                            detail.push_str(". ");
                            detail.push_str(tr("Try “Save a copy” instead."));
                        }
                        self.notify(ctx, ToastKind::Error, &trf!("Couldn't save “{name}”", name = fname), Some(detail));
                    }
                }
            }
        }
    }

    /// Reconcile highlights stored in the PDF file with Folio's own copy.
    ///
    /// If the document has no unsaved changes, the file is current: any
    /// highlight it carries that Folio lacks (saved from another machine, say)
    /// is adopted. If Folio then holds highlights the file lacks, the document
    /// is marked unsaved. With unsaved changes pending, Folio's copy is newer
    /// and the file is left out of it — otherwise a highlight deleted since the
    /// last save would come back.
    fn merge_file_highlights(&mut self, path: &str, from_file: Vec<SaveHighlight>) {
        let Some(r) = &self.reader else { return };
        if r.path != path {
            return;
        }
        let id = r.pdf_id.clone();
        let fresh = |m: &SaveHighlight| PdfHighlight {
            id: uuid::Uuid::new_v4().to_string(),
            page: m.page + 1,
            rects: m.rects.iter().map(|r| HighlightRect { x: r[0], y: r[1], w: r[2], h: r[3] }).collect(),
            color: m.color.clone(),
            note: m.note.clone(),
            kind: m.kind,
            size: m.size,
            style: m.style,
            ..Default::default()
        };
        if self.data.unsaved.contains(&id) {
            // The file's highlights are read in the background, so they can
            // arrive after an edit. If Folio's copy was already ahead of the
            // file when it opened, it still is. Otherwise Folio's copy stands
            // as edited, and only the file's highlights Folio didn't know of
            // (so couldn't have been shown, changed or removed) join it.
            let Some(known) = r.marks_at_open.as_ref() else { return };
            let list = self.data.highlights.entry(id).or_default();
            let n = list.len();
            for m in &from_file {
                if !known.iter().any(|h| same_mark(h, m)) && !list.iter().any(|h| same_mark(h, m)) {
                    list.push(fresh(m));
                }
            }
            if list.len() != n {
                self.save();
            }
            return;
        }
        let list = self.data.highlights.entry(id.clone()).or_default();
        let mut changed = false;
        for m in &from_file {
            match list.iter_mut().find(|h| same_mark(h, m)) {
                // The file is current (nothing unsaved), so its note wins.
                Some(h) if h.note != m.note => {
                    h.note = m.note.clone();
                    changed = true;
                }
                Some(_) => {}
                None => {
                    list.push(fresh(m));
                    changed = true;
                }
            }
        }
        let ahead = list.iter().any(|h| !from_file.iter().any(|m| same_mark(h, m)));
        if ahead {
            self.data.unsaved.insert(id);
            changed = true;
        }
        if changed {
            self.save();
        }
    }
}

impl eframe::App for Folio {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // A document's window of its own is about to be drawn (see
        // `window.rs`): its input, and the app, for it.
        if raw_input.viewport_id != egui::ViewportId::ROOT {
            self.window_input(ctx, raw_input);
            return;
        }
        window::host(None);
        // Wheel and trackpad scrolling with momentum, a bit faster than
        // egui's default (touch screens already have their own).
        if self.mobile {
            // Android sends "pointer gone" in the same frame a finger lifts,
            // which wipes the finger's speed, so a flick never glides. Hold
            // it back one frame so lists keep moving after a flick.
            if std::mem::take(&mut self.gone_pending) {
                raw_input.events.push(egui::Event::PointerGone);
            }
            let lifted = raw_input.events.iter().any(|e| matches!(e, egui::Event::PointerButton { pressed: false, .. }));
            if lifted && raw_input.events.iter().any(|e| matches!(e, egui::Event::PointerGone)) {
                raw_input.events.retain(|e| !matches!(e, egui::Event::PointerGone));
                self.gone_pending = true;
                ctx.request_repaint();
            }
        } else {
            // Fingers pinching a trackpad also slide a little: that's not a
            // scroll.
            if self.reader.as_ref().and_then(|r| r.glide).is_some_and(|g| g.rate == GLIDE_PINCH) {
                raw_input.events.retain(|e| !matches!(e, egui::Event::MouseWheel { modifiers, .. } if !modifiers.command && !modifiers.ctrl));
            }
            // Note the wheel before the glide turns notches into a stream
            // of small steps.
            let (mut notches, mut pad) = (Vec2::ZERO, Vec2::ZERO);
            for e in &raw_input.events {
                if let egui::Event::MouseWheel { unit, delta, modifiers } = e {
                    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                        continue;
                    }
                    match unit {
                        egui::MouseWheelUnit::Point => pad += *delta,
                        _ => notches += *delta,
                    }
                }
            }
            self.wheel_raw = (notches, pad);
            // A page turn ends the glide, so it doesn't scroll the new page.
            if let Some(r) = self.reader.as_mut() {
                if std::mem::take(&mut r.book_stop_glide) {
                    self.kinetic.stop();
                }
            }
            if self.data.no_inertia {
                self.kinetic.plain(raw_input, self.scroll_speed());
            } else if self.kinetic.process(raw_input, self.scroll_speed()) {
                ctx.request_repaint();
            }
        }
        // In screenshot mode (debug builds), ignore all user input so the
        // capture is deterministic and the test window cannot act on stray
        // keystrokes.
        #[cfg(debug_assertions)]
        if std::env::var_os("FOLIO_SCREENSHOT").is_some() {
            raw_input.events.retain(|e| matches!(e, egui::Event::Screenshot { .. }));
            raw_input.hovered_files.clear();
            raw_input.dropped_files.clear();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember_position();
        self.remember_windows();
        self.write_library(true);
        AppData::flush();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        debug_screenshot(ctx);
        let pal = self.pal;
        // Performance mode: no animations anywhere, egui's own included.
        REDUCED_MOTION.store(self.data.perf_mode, std::sync::atomic::Ordering::Relaxed);
        self.keep_place(ctx);
        self.phone_reading(ctx);
        if let Some(wait) = self.write_library(false) {
            ctx.request_repaint_after(wait);
        }
        let anim = if self.data.perf_mode { 0.0 } else { ANIM_TIME };
        if ctx.style().animation_time != anim {
            ctx.style_mut(|s| s.animation_time = anim);
        }
        // A narrow desktop window (a laptop turned upright, a window tiled to a
        // third of the screen) gets the touch layout, and widening it brings the
        // desktop one back. The gap between the two widths keeps it from
        // flipping back and forth at the edge.
        if !platform::is_phone() {
            let w = ctx.screen_rect().width();
            let compact = if self.mobile { w < COMPACT_OUT } else { w < COMPACT_IN };
            if compact != self.mobile {
                self.mobile = compact;
                platform::set_compact(compact);
                if compact {
                    self.outline_wide = self.show_outline;
                    self.show_outline = false;
                } else {
                    self.show_outline = self.outline_wide;
                }
                // Turned upright while in full screen: keep reading without
                // bars; turned back, show where the full-screen bar lives.
                if self.full {
                    self.m_immersive = compact;
                    self.peek = false;
                    self.full_since = ctx.input(|i| i.time);
                }
                ctx.request_repaint();
            }
        }
        // Finger or mouse? Touches also arrive as pointer events, so a touch
        // in this frame wins.
        let (touched, moved) = ctx.input(|i| {
            let touched = i.events.iter().any(|e| matches!(e, egui::Event::Touch { .. }));
            let moved = i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. }));
            (touched, moved)
        });
        if touched {
            self.touch = true;
        } else if moved {
            self.touch = false;
        }
        // Drain any trackpad pinch that arrived since the last frame. Done every
        // frame (not only in the reader) so factors never pile up in the channel
        // and fire late; `apply_scroll_zoom` consumes this when a doc is open.
        // It goes to the window with the focus: this one, or a document's
        // window of its own (which takes it as it draws).
        #[cfg(target_os = "linux")]
        {
            let focused = |id: egui::ViewportId| ctx.input(|i| i.raw.viewports.get(&id).and_then(|v| v.focused)).unwrap_or(false);
            let main = focused(egui::ViewportId::ROOT) || self.windows.is_empty();
            let window = self.windows.iter().any(|w| focused(w.viewport()));
            self.pinch_factor = 1.0;
            if main {
                crate::pinch::set_target(egui::ViewportId::ROOT);
                self.pinch_factor = self.pinch.take_factor();
            } else if !window {
                // No window of Folio's has the focus: dropped, so it
                // doesn't fire late.
                self.pinch.take_factor();
            }
        }
        // absorb everything the worker produced since the last frame
        for (seat, res) in self.worker.drain() {
            match res {
                // The library's and the Lab's, whoever asked.
                Res::EngineError(_) | Res::Cover { .. } | Res::Profile { .. } | Res::LabProgress { .. } | Res::LabDone { .. } | Res::LabInfo { .. } | Res::LabThumb { .. } => self.handle_res(ctx, res),
                res if seat == 0 => self.handle_res(ctx, res),
                // A document's own window's.
                res => self.window_res(ctx, seat, res),
            }
        }
        self.trim_covers();
        // At startup, a newer Folio is offered before the app shows.
        if self.ui_update_gate(ctx) {
            return;
        }
        if !self.tabs_restored {
            self.tabs_restored = true;
            self.restore_tabs();
        }
        // After an update: Folio restarting, or just restarted.
        self.come_back(ctx);
        self.do_restart(ctx);
        self.tab_keys(ctx);
        self.step_keys(ctx);
        self.track_steps();
        self.index_library(ctx.input(|i| i.time));
        // A PDF passed on the command line (or via "Open with") opens directly.
        if let Some(path) = self.startup_open.take() {
            self.open_path(ctx, path);
        }
        // Android: "Open with" while Folio was already running. Checked when
        // frames resume (coming back to Folio), at most twice a second.
        #[cfg(target_os = "android")]
        {
            use std::sync::atomic::{AtomicU64, Ordering};
            static CHECKED: AtomicU64 = AtomicU64::new(0);
            let now = ctx.input(|i| i.time);
            if now - f64::from_bits(CHECKED.load(Ordering::Relaxed)) > 0.5 {
                CHECKED.store(now.to_bits(), Ordering::Relaxed);
                if let Some(path) = platform::take_view_intent() {
                    self.open_path(ctx, path);
                }
            }
        }
        // Folio launched again ("Open with", the app menu): come forward and
        // open what it was given.
        #[cfg(not(target_os = "android"))]
        while let Some(file) = crate::instance::take() {
            // It opens in a tab here, like any other (a tab can be dragged
            // off into a window of its own). One already in a window of its
            // own brings that window forward instead.
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let Some(path) = file {
                self.open_path(ctx, path);
            }
        }
        // Ctrl/⌘+, opens the settings.
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma))) {
            self.settings_open = !self.settings_open;
        }
        self.palette_keys(ctx);
        // Ctrl/⌘+O opens a PDF from anywhere.
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O))) {
            self.open_dialog(ctx);
        }

        #[cfg(feature = "drive")]
        {
            self.drive.poll();
            // Keep repainting while a background Drive job is in flight so its
            // result (connect / list / account name / download) lands smoothly.
            if self.drive.wants_repaint() {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            // A finished Drive download opens in the reader.
            if let Some((f, path)) = self.drive.just_downloaded.take() {
                self.drive.note_opened(&f);
                self.open_reader_path(f.id.clone(), path.to_string_lossy().into_owned(), f.name.clone());
            }
            if std::mem::take(&mut self.drive.just_connected) {
                // Straight to the files: bring Folio back from the browser.
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.drive.browse();
            }
            if let Some(e) = self.drive.notice.take() {
                self.notify(ctx, ToastKind::Error, e.message(), None);
            }
            self.ui_drive(ctx);
            self.ui_drive_chooser(ctx);
            // Loading animation while a document downloads.
            if let Some(name) = self.drive.downloading.clone() {
                egui::Area::new(egui::Id::new("drive-loading"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(pal.panel)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(24, 20))
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.spinner();
                                    ui.add_space(8.0);
                                    ui.label(egui::RichText::new(tr("Loading from Drive")).color(pal.txt).size(13.0).strong());
                                    ui.label(egui::RichText::new(elide(&name, 40)).color(pal.txt_dim).size(11.0));
                                });
                            });
                    });
            }
        }

        // Drag & drop: import any PDF files dropped onto the window.
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .filter(|p| crate::doc::supported(p))
                .collect()
        });
        // In the Lab, dropped files go to the tool that's open.
        if matches!(self.view, View::Lab) {
            let all: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
            if !all.is_empty() {
                self.lab_add_files(ctx, all);
            }
        }
        // Dropped PDFs join the library and shine there; opening one is a
        // click away.
        else if !dropped.is_empty() {
            if matches!(self.view, View::Reader) {
                self.close_reader_view();
            }
            self.add_pdfs(ctx, dropped);
        }
        // While files hover over the window, show a drop hint.
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());

        // Full screen is for reading: leaving the reader leaves it too.
        if self.full && !matches!(self.view, View::Reader) {
            self.set_full(ctx, false);
        }
        if self.mobile {
            // Keep clear of Android's status and navigation bars (apps are
            // drawn edge to edge underneath them).
            let (top, bottom) = self.safe_insets(ctx);
            // With the reader's bars hidden, the strips blend into the page view.
            let strip = if matches!(self.view, View::Reader) && self.m_immersive { pal.page_bg } else { pal.panel };
            if top > 0.0 {
                egui::TopBottomPanel::top("safe-top").exact_height(top).show_separator_line(false).frame(egui::Frame::new().fill(strip)).show(ctx, |_| {});
            }
            if bottom > 0.0 {
                egui::TopBottomPanel::bottom("safe-bottom").exact_height(bottom).show_separator_line(false).frame(egui::Frame::new().fill(strip)).show(ctx, |_| {});
            }
            match self.view {
                View::Library => self.ui_mobile_library(ctx),
                View::Reader => self.ui_reader(ctx),
                View::Lab => self.ui_lab(ctx),
            }
        } else {
        // top bar
        let mut want_open = false;
        let mut want_library = false;
        let bars = !self.full;
        egui::TopBottomPanel::top("topbar")
            .exact_height(44.0)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(14, 0)))
            .show_animated(ctx, bars, |ui| {
                ui.horizontal_centered(|ui| {
                    // The right end goes first, so what's on the left gets exactly
                    // the room that is left and can never run under it.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon::button(ui, Icon::Settings, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Settings", "Ctrl+,")).clicked() {
                            self.settings_open = !self.settings_open;
                        }
                        ui.add_space(4.0);
                        if icon::button(ui, Icon::Open, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Open a document", "Ctrl+O")).clicked() {
                            want_open = true;
                        }
                        // The version lives in Settings; here only news of a
                        // new one, which opens Settings.
                        let news = match self.updater.state() {
                            crate::update::State::Available(r) => Some(trf!("Folio {v} is available", v = r.version)),
                            crate::update::State::Installed(_) => Some(tr("Restart to update").to_string()),
                            _ => None,
                        };
                        if let Some(news) = news {
                            ui.add_space(8.0);
                            let l = ui.add(egui::Label::new(egui::RichText::new(news).color(pal.accent).size(12.0)).sense(Sense::click()));
                            if l.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Settings")).clicked() {
                                self.settings_open = true;
                            }
                        }

                        // ── Google Drive sync control ─────────────────────────
                        #[cfg(feature = "drive")]
                        {
                            use crate::drive::Status;
                            ui.add_space(12.0);
                            let connected = matches!(self.drive.status, Status::Connected(_));
                            let busy = self.drive.is_busy();
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.card_hov);
                            }
                            // Full colour when synced, grey otherwise.
                            icon::draw_drive(ui.painter(), rect.shrink(5.0), connected && !busy);
                            let tip = match &self.drive.status {
                                Status::Connected(who) => trf!("Google Drive · {who}\nClick to browse", who = who),
                                Status::Connecting => tr("Connecting to Drive…\nClick to cancel").to_string(),
                                Status::Error(e) => trf!("Drive isn't connected\n{e}\nClick to connect", e = e.message()),
                                Status::Disconnected => tr("Connect Google Drive").to_string(),
                            };
                            let resp = resp.on_hover_text(tip);
                            if resp.clicked() {
                                self.drive_click(ctx);
                            }
                        }
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            // Brand mark; clicking it returns to the library.
                            let home = match &self.logo {
                                Some(tex) => {
                                    let h = 26.0;
                                    let size = Vec2::new(h * tex.aspect_ratio(), h);
                                    ui.add(egui::Image::new((tex.id(), size)).tint(pal.accent).sense(Sense::click()))
                                }
                                None => ui.add(egui::Label::new(egui::RichText::new("Folio").color(pal.accent).size(18.0).strong()).sense(Sense::click())),
                            };
                            if home.on_hover_text(tr("Library")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && matches!(self.view, View::Reader) {
                                want_library = true;
                            }
                            ui.add_space(8.0);
                            match &self.view {
                                View::Library | View::Lab => {
                                    if let Some(lab) = view_switch(ui, &pal, matches!(self.view, View::Lab)) {
                                        self.view = if lab { View::Lab } else { View::Library };
                                    }
                                }
                                View::Reader => {
                                    if ui.button(format!("‹  {}", tr("Library"))).clicked() {
                                        want_library = true;
                                    }
                                }
                            }
                            // Open documents, as tabs; with none (or no tab for the
                            // one on screen), its name.
                            let room = ui.available_width();
                            let has_tab = self.reader.as_ref().is_some_and(|r| self.tabs.iter().any(|t| t.id == r.pdf_id));
                            if !self.tabs.is_empty() && (has_tab || !matches!(self.view, View::Reader)) {
                                // The open documents start here: a rule the height
                                // of the bar sets them apart from the app's pages.
                                ui.add_space(10.0);
                                let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover());
                                let bar = ui.max_rect();
                                ui.painter().vline(r.center().x, bar.top() + 6.0..=bar.bottom() - 6.0, Stroke::new(1.5_f32, pal.txt_dim.gamma_multiply(0.45)));
                                ui.add_space(10.0);
                                self.ui_tab_strip(ui);
                            } else if let (View::Reader, Some(r)) = (&self.view, &self.reader) {
                                ui.add_space(6.0);
                                let shown = fit_text(ui.painter(), &r.name, &egui::FontId::proportional(13.0), room.max(80.0));
                                let l = ui.label(egui::RichText::new(&shown).color(pal.txt_dim).size(13.0));
                                if shown != r.name {
                                    l.on_hover_text(&r.name);
                                }
                            }
                        });
                    });
                });
            });

        if want_library {
            self.close_reader_view();
        }
        if want_open {
            self.open_dialog(ctx);
        }

        match self.view {
            View::Library => self.ui_library(ctx),
            View::Reader => self.ui_reader(ctx),
            View::Lab => self.ui_lab(ctx),
        }
        } // desktop layout

        self.ui_card_menu(ctx);
        // modals
        self.ui_modals(ctx);
        self.ui_palette(ctx);
        self.ui_shortcuts(ctx);
        self.ui_settings(ctx);
        self.ui_sign_pad(ctx);
        self.ui_signed_done(ctx);
        self.ui_organize(ctx);
        self.ui_updates(ctx);
        self.ui_intro(ctx);
        // The frame that closes a dialog still drew it, and on a phone the
        // keyboard then takes a moment to slide away. Keep drawing until it
        // has, so neither the backdrop nor the patch the keyboard covered
        // lingers until the next touch or scroll.
        let now = ctx.input(|i| i.time);
        let modal = self.modal_open();
        if modal != self.modal_was {
            self.modal_was = modal;
            self.settle_until = self.settle_until.max(now + 0.6);
        }
        self.ui_browser(ctx);

        // Android: bring up the on-screen keyboard while a text box has focus.
        // The note dialog has colour and size buttons under its editor; a tap
        // on one takes the focus for a frame, and the keyboard (with the sheet
        // on it) would drop and spring back. Leave it as it is while it's open.
        let typing = ctx.wants_keyboard_input() || (self.note_edit.is_some() && self.kb_shown);
        // Hide it only once the finger is up: a tap on a button in a sheet
        // takes the focus on touch-down, and if the keyboard (and the sheet
        // sitting on it) dropped right then, the button would slide out from
        // under the finger and the tap would miss.
        let finger_down = ctx.input(|i| i.pointer.any_down());
        if typing != self.kb_shown && (typing || !finger_down) {
            platform::set_keyboard(typing);
            self.kb_shown = typing;
            self.settle_until = self.settle_until.max(now + 0.6);
        }
        // Back hides the keyboard without telling Folio, and the field keeps its
        // focus. A tap on that field should bring the keyboard up again.
        if typing && self.kb_shown && self.mobile && platform::keyboard_px() < 1.0 && ctx.input(|i| i.pointer.any_click()) {
            let on_field = ctx
                .memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .zip(ctx.input(|i| i.pointer.interact_pos()))
                .is_some_and(|(r, p)| r.rect.contains(p));
            if on_field {
                platform::set_keyboard(true);
                self.settle_until = self.settle_until.max(now + 0.6);
            }
        }
        if now < self.settle_until {
            ctx.request_repaint();
        }

        self.ui_toast(ctx);

        // Window title: the open document, flagged while it has unsaved highlights.
        let title = match (&self.view, &self.reader) {
            (View::Reader, Some(r)) => format!("{}{} — Folio", if self.reader_unsaved() { "● " } else { "" }, r.name),
            _ => "Folio".to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        // drop hint while dragging files over the window
        // (The Lab shows its own drop place.)
        if hovering_files && !matches!(self.view, View::Lab) {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-hint")));
            painter.rect_filled(screen, CornerRadius::ZERO, pal.accent.gamma_multiply(0.10));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                tr("Drop one document to open it, or more to add them"),
                egui::FontId::proportional(22.0),
                pal.accent,
            );
        }

        // Documents in windows of their own.
        self.ui_windows(ctx);
    }
}

impl Folio {
    // ── Library ─────────────────────────────────────────────────────────────
    fn ui_library(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        // sidebar (resizable + collapsible)
        // It slides in and out; a soft shadow along its edge sets it above
        // the shelves.
        let side = egui::SidePanel::left("sidebar")
            .default_width(238.0)
            .width_range(180.0..=420.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(0)))
            .show_animated(ctx, self.show_sidebar, |ui| self.ui_sidebar(ui));
        if let Some(side) = side {
            let edge = side.response.rect.right();
            let r = side.response.rect;
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("sidebar-shadow")));
            for (k, a) in [(1.0_f32, 26u8), (3.0, 14), (6.0, 6)] {
                painter.rect_filled(Rect::from_min_max(Pos2::new(edge, r.top()), Pos2::new(edge + k, r.bottom())), CornerRadius::ZERO, Color32::from_black_alpha(a));
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                if let Some(err) = &self.engine_err {
                    ui.colored_label(Color32::from_rgb(0xd9, 0x65, 0x65), err);
                }
                // toolbar
                ui.horizontal(|ui| {
                    // collapse / expand the sidebar
                    if icon::button(ui, Icon::Sidebar, 26.0, pal.txt, pal.card_hov).on_hover_text(tr("Sidebar")).clicked() {
                        self.show_sidebar = !self.show_sidebar;
                    }
                    let dim = pal.txt_dim.gamma_multiply(0.45);
                    let (back, forward) = self.can_step();
                    if icon::button(ui, Icon::Back, 26.0, if back { pal.txt } else { dim }, pal.card_hov).on_hover_text(tip("Back", "Alt+Left")).clicked() {
                        self.step(-1);
                    }
                    if icon::button(ui, Icon::ChevronRight, 26.0, if forward { pal.txt } else { dim }, pal.card_hov).on_hover_text(tip("Forward", "Alt+Right")).clicked() {
                        self.step(1);
                    }
                    if icon::button(ui, Icon::Refresh, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Refresh", "F5")).clicked() {
                        self.refresh(ctx);
                    }
                    ui.add_space(2.0);
                    let (title, title_icon) = match &self.filter {
                        Filter::All => (tr("All documents").to_string(), Some(Icon::Library)),
                        Filter::Reading => (tr("Continue reading").to_string(), Some(Icon::Recent)),
                        Filter::Unsorted => (tr("Unsorted").to_string(), Some(Icon::Inbox)),
                        Filter::Topic(id) => (self.data.topic(id).map(|t| t.name.clone()).unwrap_or_default(), Some(Icon::Folder)),
                        Filter::Tag(id) => (self.data.tag(id).map(|t| t.name.clone()).unwrap_or_default(), Some(Icon::Tag)),
                        Filter::Similar(id) => (self.similar_title(id), Some(Icon::Similar)),
                    };
                    // What the tools on the right need comes off the title; in
                    // a narrow window the card sizes go first, then the title.
                    let tools = if matches!(self.filter, Filter::All) { 400.0 } else { 285.0 };
                    let room = ui.available_width() - if self.selected.is_empty() { 0.0 } else { 150.0 };
                    let show_sizes = room >= tools + 170.0;
                    let title_room = room - tools - 40.0 + if show_sizes { 0.0 } else { 45.0 };
                    let title_font = egui::TextStyle::Heading.resolve(ui.style());
                    if let Some(ic) = title_icon.filter(|_| title_room >= 40.0) {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        icon::draw(ui.painter(), ic, r, pal.txt);
                    }
                    if let Filter::Topic(id) = self.filter.clone() {
                        // A subtopic's parents lead the title, each a way back up.
                        let mut up = Vec::new();
                        let mut cur = self.data.topic(&id).and_then(|t| t.parent.clone());
                        while let Some(c) = cur {
                            let Some(t) = self.data.topic(&c) else { break };
                            up.push((t.id.clone(), t.name.clone()));
                            cur = t.parent.clone();
                            if up.len() > 8 {
                                break;
                            }
                        }
                        for (pid, pname) in up.into_iter().rev() {
                            let font = egui::FontId::proportional(15.0);
                            let shown = fit_text(ui.painter(), &pname, &font, 140.0);
                            let l = ui.add(egui::Label::new(egui::RichText::new(shown).color(pal.txt_dim).size(15.0)).sense(Sense::click()));
                            if l.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(one_line(&pname)).clicked() {
                                self.filter = Filter::Topic(pid);
                            }
                            ui.label(egui::RichText::new("/").color(pal.txt_dim.gamma_multiply(0.6)).size(15.0));
                        }
                        // A topic's name: click it (or the pencil that shows
                        // on hover) to rename it.
                        let title = fit_text(ui.painter(), &title, &title_font, (title_room - 30.0).max(60.0));
                        let h = ui.add(egui::Label::new(egui::RichText::new(title).heading().color(pal.txt)).sense(Sense::click()));
                        let (pr, pencil) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        if h.hovered() || pencil.hovered() {
                            icon::draw(ui.painter(), Icon::Rename, pr.shrink(4.0), if pencil.hovered() { pal.txt } else { pal.txt_dim.gamma_multiply(0.8) });
                        }
                        let h = h.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let pencil = pencil.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Rename topic"));
                        if h.clicked() || pencil.clicked() {
                            self.start_topic_rename(&id);
                        }
                    } else if matches!(self.filter, Filter::Similar(_)) {
                        // A document's name can be long; leave room for the tools.
                        let font = egui::FontId::proportional(20.0);
                        let shown = fit_text(ui.painter(), &title, &font, (ui.available_width() - 420.0).max(120.0));
                        let elided = shown != one_line(&title);
                        let h = ui.heading(egui::RichText::new(shown).color(pal.txt));
                        if elided {
                            h.on_hover_text(&title);
                        }
                        if icon::button(ui, Icon::Close, 22.0, pal.txt_dim, pal.card_hov).on_hover_text(tr("Back to all documents")).clicked() {
                            self.filter = Filter::All;
                        }
                    } else if title_room >= 40.0 {
                        let title = fit_text(ui.painter(), &title, &title_font, title_room);
                        ui.heading(egui::RichText::new(title).color(pal.txt));
                    }
                    if !self.selected.is_empty() {
                        ui.label(egui::RichText::new(trf!("{n} selected", n = self.selected.len())).color(pal.accent).size(12.5));
                        if icon::button(ui, Icon::Close, 22.0, pal.txt_dim, pal.card_hov).on_hover_text(tip("Clear selection", "Esc")).clicked() {
                            self.selected.clear();
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Add PDFs: a solid accent square with a plus.
                        let (r, add) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        let fill = if add.hovered() { pal.accent } else { pal.accent.gamma_multiply(0.92) };
                        ui.painter().rect_filled(r, CornerRadius::same(8), fill);
                        icon::draw(ui.painter(), Icon::Plus, r.shrink(7.0), pal.on_accent);
                        if add.on_hover_text(tr("Add documents")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.add_dialog(ctx);
                        }
                        ui.add_space(10.0);
                        // search with a magnifier
                        ui.add(egui::TextEdit::singleline(&mut self.search).desired_width(150.0).hint_text(egui::RichText::new(tr("Search…")).color(pal.txt_dim.gamma_multiply(0.55))));
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Search, sr, pal.txt_dim);
                        ui.add_space(10.0);
                        // Cover size: one button, its sizes in a menu.
                        if show_sizes {
                            ui.separator();
                            let btn = icon::button(ui, Icon::Image, 26.0, pal.txt_dim, pal.card_hov).on_hover_text(tip("Cover size", "Ctrl+wheel"));
                            let size_id = egui::Id::new("cover-size-menu");
                            if btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(size_id));
                            }
                            egui::popup_below_widget(ui, size_id, &btn, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                                ui.set_min_width(170.0);
                                for (lbl, wv) in [(tr("Small covers"), CARD_SIZES[0]), (tr("Medium covers"), CARD_SIZES[1]), (tr("Large covers"), CARD_SIZES[2])] {
                                    let sel = (self.card_w - wv).abs() < 1.0;
                                    if menu_check(ui, &pal, Icon::Image, pal.txt_dim, lbl, sel).clicked() {
                                        self.card_w = wv;
                                    }
                                }
                            });
                        }
                        // view mode toggle (only meaningful for All PDFs)
                        if matches!(self.filter, Filter::All) {
                            ui.separator();
                            if icon::button(ui, Icon::Groups, 26.0, if self.lib_layout == LibLayout::Grouped { pal.accent } else { pal.txt_dim }, pal.card_hov).on_hover_text(tr("Grouped by topic")).clicked() {
                                self.lib_layout = LibLayout::Grouped;
                            }
                            if icon::button(ui, Icon::Grid, 26.0, if self.lib_layout == LibLayout::Flat { pal.accent } else { pal.txt_dim }, pal.card_hov).on_hover_text(tr("One grid")).clicked() {
                                self.lib_layout = LibLayout::Flat;
                            }
                            if icon::button(ui, Icon::Graph, 26.0, if self.lib_layout == LibLayout::Graph { pal.accent } else { pal.txt_dim }, pal.card_hov).on_hover_text(tr("Topic graph")).clicked() {
                                self.lib_layout = LibLayout::Graph;
                            }
                        }
                    });
                });
                ui.add_space(10.0);

                self.shelf_transition(ui);

                let pdfs = self.filtered_pdfs();
                // Only what's on screen stays chosen.
                if !self.selected.is_empty() {
                    let shown: HashSet<&str> = pdfs.iter().map(|p| p.id.as_str()).collect();
                    self.selected.retain(|id| shown.contains(id.as_str()));
                }
                if self.data.pdfs.is_empty() {
                    self.ui_welcome(ui, ctx);
                    return;
                }
                if matches!(self.filter, Filter::All) && self.lib_layout == LibLayout::Graph {
                    // The panel's own margin (16).
                    self.ui_graph(ui, 16.0, 16.0);
                    return;
                }
                if pdfs.is_empty() {
                    ui.add_space(70.0);
                    ui.vertical_centered(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        let ic = if self.search.is_empty() { Icon::Inbox } else { Icon::Search };
                        icon::draw(ui.painter(), ic, ir, pal.txt_dim.gamma_multiply(0.6));
                        ui.add_space(10.0);
                        let (title, hint) = if self.search.is_empty() {
                            (tr("Nothing here yet"), tr("Add documents, or file some here from a card's menu"))
                        } else {
                            (tr("No matches"), tr("Try other words"))
                        };
                        ui.label(egui::RichText::new(title).color(pal.txt).size(15.0));
                        ui.label(egui::RichText::new(hint).color(pal.txt_dim).size(12.0));
                        // The next step, as a button.
                        ui.add_space(14.0);
                        if !self.search.is_empty() {
                            if settings::button(ui, &pal, Icon::Close, tr("Clear search"), 34.0).clicked() {
                                self.search.clear();
                            }
                        } else if settings::button(ui, &pal, Icon::Plus, tr("Add documents"), 34.0).clicked() {
                            self.add_dialog(ctx);
                        }
                    });
                    return;
                }

                self.wheel_card_size(ui);
                let grouped = matches!(self.filter, Filter::All) && self.lib_layout == LibLayout::Grouped;
                let show_recent = matches!(self.filter, Filter::All) && self.search.is_empty();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if show_recent {
                        self.ui_organize_offer(ui);
                        self.ui_continue(ui);
                    }
                    if grouped {
                        self.ui_grouped(ui, ctx, &pdfs);
                    } else {
                        self.ui_grid(ui, ctx, &pdfs, "all");
                    }
                });
                // Finished dragging a card → persist the new order.
                if self.drag_pdf.is_some() && ui.input(|i| i.pointer.any_released()) {
                    self.drag_pdf = None;
                    self.save();
                }
            });
    }

    /// Ctrl and the wheel over the shelves step the covers through their
    /// sizes.
    fn wheel_card_size(&mut self, ui: &egui::Ui) {
        // egui turns Ctrl+wheel (and a pinch) into a zoom.
        let zoom = ui.input(|i| i.zoom_delta());
        if (zoom - 1.0).abs() < 0.01 || !ui.rect_contains_pointer(ui.max_rect()) {
            return;
        }
        let dy = zoom - 1.0;
        // One step per gesture, not per wheel notch of a fast spin.
        let now = ui.input(|i| i.time);
        let last = ui.ctx().data(|d| d.get_temp::<f64>(egui::Id::new("card-size-wheel"))).unwrap_or(-1.0);
        if now - last < 0.25 {
            return;
        }
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("card-size-wheel"), now));
        let at = CARD_SIZES.iter().position(|w| (self.card_w - w).abs() < 1.0).unwrap_or(1);
        let to = if dy > 0.0 { (at + 1).min(2) } else { at.saturating_sub(1) };
        self.card_w = CARD_SIZES[to];
    }

    /// A new shelf (another topic or tag, another layout, another card size)
    /// fades in and settles from a few points lower. Costs nothing once it
    /// has settled, and nothing at all in performance mode. Returns how far
    /// along it is (0 to 1, eased); the graph uses it to zoom in.
    fn shelf_transition(&mut self, ui: &mut egui::Ui) -> f32 {
        let now = ui.input(|i| i.time);
        let key = (self.filter.clone(), self.lib_layout, self.card_w.round() as u32);
        if self.shelf_seen.as_ref() != Some(&key) {
            let first = self.shelf_seen.is_none();
            self.shelf_seen = Some(key);
            self.shelf_at = if first || self.data.perf_mode { -10.0 } else { now };
        }
        let k = ((now - self.shelf_at) / 0.18).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - k).powi(3);
        if k < 1.0 {
            ui.multiply_opacity(0.3 + 0.7 * e);
            ui.add_space((1.0 - e) * 10.0);
            ui.ctx().request_repaint();
        }
        self.shelf_ease = e;
        e
    }

    /// First-run screen: the wordmark, a line of welcome, and the two ways in.
    fn ui_welcome(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pal = self.pal;
        if !self.data.lang_asked {
            self.ui_pick_language(ui);
            return;
        }
        let mut open = false;
        let mut add = false;
        ui.add_space((ui.available_height() * 0.22).max(30.0));
        ui.vertical_centered(|ui| {
            if let Some(tex) = &self.logo {
                let h = 84.0;
                ui.add(egui::Image::new((tex.id(), Vec2::new(h * tex.aspect_ratio(), h))).tint(pal.accent));
            }
            ui.add_space(14.0);
            ui.label(egui::RichText::new(tr("A calm place to read and keep your documents")).color(pal.txt).size(17.0));
            ui.add_space(4.0);
            let sub = tr("Open a document to read, or build a library, o algo.");
            if self.mobile {
                ui.add_sized(Vec2::new((ui.available_width() - 40.0).min(320.0), 36.0), egui::Label::new(egui::RichText::new(sub).color(pal.txt_dim).size(13.0)).wrap());
                ui.add_space(26.0);
                // Stacked, full-width buttons for thumbs.
                let w = (ui.available_width() - 40.0).min(300.0);
                if mobile::wide_button(ui, &pal, Some(Icon::Open), tr("Open a document"), pal.accent, pal.on_accent, Vec2::new(w, 52.0), true).clicked() {
                    open = true;
                }
                ui.add_space(12.0);
                if mobile::wide_button(ui, &pal, Some(Icon::Plus), tr("Add to library"), pal.card, pal.txt, Vec2::new(w, 52.0), false).clicked() {
                    add = true;
                }
                return;
            }
            ui.label(egui::RichText::new(sub).color(pal.txt_dim).size(12.5));
            ui.add_space(22.0);
            // Natural-width buttons with generous padding, centred as a pair.
            ui.spacing_mut().button_padding = Vec2::new(20.0, 11.0);
            let label_w = |t: &str| ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(14.0), Color32::WHITE).size().x;
            let btn_w = |t: &str| label_w(t) + 16.0 + ui.spacing().icon_spacing + 40.0;
            let total = btn_w(tr("Open a document")) + btn_w(tr("Add to library")) + 12.0 + 4.0;
            ui.allocate_ui_with_layout(Vec2::new(total, 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let primary = egui::Button::image_and_text(
                    egui::Image::new(egui::ImageSource::Uri("bytes://folio-icon/folder-open.svg".into())).tint(pal.on_accent).fit_to_exact_size(Vec2::splat(16.0)),
                    egui::RichText::new(tr("Open a document")).color(pal.on_accent).size(14.0).strong(),
                )
                .fill(pal.accent)
                .corner_radius(CornerRadius::same(9));
                if ui.add(primary).clicked() {
                    open = true;
                }
                ui.add_space(12.0);
                let secondary = egui::Button::image_and_text(
                    egui::Image::new(egui::ImageSource::Uri("bytes://folio-icon/plus.svg".into())).tint(pal.txt).fit_to_exact_size(Vec2::splat(16.0)),
                    egui::RichText::new(tr("Add to library")).color(pal.txt).size(14.0),
                )
                .corner_radius(CornerRadius::same(9));
                if ui.add(secondary).clicked() {
                    add = true;
                }
            });
            ui.add_space(16.0);
            ui.label(egui::RichText::new(tr("or drop documents here")).color(pal.txt_dim.gamma_multiply(0.8)).size(11.5));
        });
        if open {
            self.open_dialog(ctx);
        }
        if add {
            self.add_dialog(ctx);
        }
    }

    /// Very first start: which language? (Changeable later in Settings.)
    fn ui_pick_language(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut pick: Option<&str> = None;
        ui.add_space((ui.available_height() * 0.24).max(30.0));
        ui.vertical_centered(|ui| {
            if let Some(tex) = &self.logo {
                let h = 84.0;
                ui.add(egui::Image::new((tex.id(), Vec2::new(h * tex.aspect_ratio(), h))).tint(pal.accent));
            }
            ui.add_space(18.0);
            ui.label(egui::RichText::new("Choose your language").color(pal.txt).size(17.0));
            ui.label(egui::RichText::new("Elige tu idioma · Escolha seu idioma").color(pal.txt_dim).size(15.0));
            ui.add_space(24.0);
            let size = if self.mobile { Vec2::new((ui.available_width() - 40.0).min(300.0), 52.0) } else { Vec2::new(240.0, 44.0) };
            let sys = i18n::system();
            for (code, label, lang) in [("en", "English", i18n::Lang::En), ("es", "Español", i18n::Lang::Es), ("pt", "Português", i18n::Lang::Pt)] {
                // The system's language is filled in.
                let first = lang == sys;
                let (fill, ink) = if first { (pal.accent, pal.on_accent) } else { (pal.card, pal.txt) };
                if mobile::wide_button(ui, &pal, Some(Icon::Language), label, fill, ink, size, first).clicked() {
                    pick = Some(code);
                }
                ui.add_space(12.0);
            }
        });
        if let Some(code) = pick {
            self.data.lang_asked = true;
            self.set_lang(code);
        }
    }

    /// "Continue reading": the most recently read documents, with progress.
    fn ui_continue(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut recent: Vec<(PdfEntry, ReadPos)> = self
            .data
            .pdfs
            .iter()
            .filter(|p| p.exists)
            .filter_map(|p| self.data.positions.get(&p.id).filter(|r| r.opened > 0 && r.pages > 0).map(|r| (p.clone(), *r)))
            .collect();
        if recent.is_empty() {
            return;
        }
        recent.sort_by(|a, b| b.1.opened.cmp(&a.1.opened));
        let total = recent.len();
        recent.truncate(RECENT_SHOWN);
        let avail = ui.available_width();
        let spacing = 12.0;
        // Up to five in a row; narrower windows wrap them.
        let cols = (((avail + spacing) / (230.0 + spacing)).floor() as usize).clamp(1, RECENT_SHOWN);
        let card_w = ((avail - spacing * (cols - 1) as f32) / cols as f32).min(300.0);

        // Header: fold it away, or see the whole group.
        let shown = !self.data.hide_recent;
        let (mut fold, mut see_all) = (false, false);
        ui.horizontal(|ui| {
            let chev = if shown { Icon::Chevron } else { Icon::ChevronRight };
            fold |= icon::button(ui, chev, 22.0, pal.txt_dim, pal.card_hov).on_hover_text(if shown { tr("Hide") } else { tr("Show") }).clicked();
            let title = ui.add(egui::Label::new(egui::RichText::new(tr("Continue reading")).color(pal.txt).size(14.0).strong()).sense(Sense::click()));
            fold |= title.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            ui.label(egui::RichText::new(total.to_string()).color(pal.txt_dim).size(12.0));
            if total > RECENT_SHOWN || !shown {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Clear of the scroll bar along the right edge.
                    ui.add_space(18.0);
                    let l = ui.add(egui::Label::new(egui::RichText::new(trf!("See all ({n})", n = total)).color(pal.accent).size(12.5)).sense(Sense::click()));
                    see_all = l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                });
            }
        });
        if fold {
            self.data.hide_recent = !self.data.hide_recent;
            self.save();
        }
        if see_all {
            self.filter = Filter::Reading;
        }
        if !shown {
            ui.add_space(14.0);
            return;
        }
        ui.add_space(8.0);
        let mut open: Option<PdfEntry> = None;
        let mut forget: Option<String> = None;
        for row in recent.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for (pdf, pos) in row {
                self.ensure_cover(pdf);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, 92.0), Sense::click());
                // An × in the corner (on hover) takes it out of the row.
                let x_rect = Rect::from_min_size(Pos2::new(rect.right() - 30.0, rect.top() + 4.0), Vec2::splat(26.0));
                let x_resp = ui.interact(x_rect, egui::Id::new(("recent-x", &pdf.id)), Sense::click());
                let p = ui.painter();
                let hov = resp.hovered() || x_resp.hovered();
                let chosen = self.selected.contains(&pdf.id);
                p.rect_filled(rect, CornerRadius::same(10), if hov { pal.card_hov } else { pal.card });
                p.rect_stroke(rect, CornerRadius::same(10), if chosen { Stroke::new(2.0_f32, pal.accent) } else { Stroke::new(1.0_f32, if hov { pal.accent.gamma_multiply(0.6) } else { pal.border }) }, egui::StrokeKind::Inside);
                // small cover
                let cover = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(51.0, 72.0));
                if let Some(Cover::Ready(tex)) = self.covers.get(&pdf.id) {
                    paint_cover(p, tex, cover, 4.0, CornerRadius::same(3), &pal);
                } else {
                    p.rect_filled(cover, CornerRadius::same(3), Color32::WHITE);
                    icon::draw(p, Icon::File, cover.shrink(12.0), pal.txt_dim);
                }
                p.rect_stroke(cover, CornerRadius::same(3), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Outside);
                let x = cover.right() + 12.0;
                let text_w = rect.right() - x - 12.0;
                let name_font = egui::FontId::proportional(13.0);
                // The name stops short of the ×.
                let name_w = text_w - 22.0;
                let title = self.shown_name(pdf);
                let shown_name = fit_text(p, &title, &name_font, name_w);
                let elided = shown_name != title || title != one_line(&pdf.name);
                p.text(Pos2::new(x, rect.top() + 14.0), egui::Align2::LEFT_TOP, shown_name, name_font, pal.txt);
                if hov {
                    if x_resp.hovered() {
                        p.rect_filled(x_rect, CornerRadius::same(6), pal.border);
                    }
                    icon::draw(p, Icon::Close, x_rect.shrink(7.0), if x_resp.hovered() { pal.txt } else { pal.txt_dim });
                }
                let pct = (pos.progress() * 100.0).round() as i32;
                p.text(
                    Pos2::new(x, rect.top() + 36.0),
                    egui::Align2::LEFT_TOP,
                    trf!("Page {page} of {pages} · {pct}%", page = pos.page, pages = pos.pages, pct = pct),
                    egui::FontId::proportional(11.0),
                    pal.txt_dim,
                );
                // progress bar
                let track = Rect::from_min_size(Pos2::new(x, rect.bottom() - 22.0), Vec2::new(text_w, 4.0));
                p.rect_filled(track, CornerRadius::same(2), pal.border);
                p.rect_filled(Rect::from_min_size(track.min, Vec2::new(text_w * pos.progress().max(0.02), 4.0)), CornerRadius::same(2), pal.accent);
                if hov {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if x_resp.on_hover_text(tr("Remove from Continue reading")).clicked() {
                    forget = Some(pdf.id.clone());
                } else if resp.clicked() && self.card_menu.is_none() {
                    if !self.mobile && ui.input(|i| i.modifiers.command) {
                        self.toggle_selected(&pdf.id);
                    } else {
                        open = Some(pdf.clone());
                    }
                }
                let resp = if elided { resp.on_hover_text(self.name_tip(pdf)) } else { resp };
                if resp.secondary_clicked() || resp.long_touched() {
                    self.ask_card_menu(ui, &pdf.id);
                }
            }
        });
        ui.add_space(spacing);
        }
        ui.add_space(10.0);
        if let Some(id) = forget {
            self.forget_recent(ui.ctx(), &id);
        } else if let Some(pdf) = open {
            self.open_reader(&pdf);
        }
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        // footer with export/import (first, so the list gets what's left)
        egui::TopBottomPanel::bottom("sb-foot")
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(10)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    if icon::button(ui, Icon::Export, 26.0, pal.txt, pal.card_hov).on_hover_text(tr("Export library")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.export_library(&ctx);
                    }
                    if icon::button(ui, Icon::Import, 26.0, pal.txt, pal.card_hov).on_hover_text(tr("Import library")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.import_dialog(&ctx);
                    }
                });
                ui.label(egui::RichText::new(library_counts(&self.data)).color(pal.txt_dim).size(11.0));
            });

        ui.add_space(10.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
            // filter rows
            let all_n = self.data.pdfs.len();
            self.sidebar_row(ui, tr("All documents"), Icon::Library, pal.txt_dim, all_n, matches!(self.filter, Filter::All), Filter::All, false, RowTree::Flat);
            let reading = self.data.pdfs.iter().filter(|p| self.last_read(&p.id) > 0).count();
            if reading > 0 {
                self.sidebar_row(ui, tr("Continue reading"), Icon::Recent, pal.txt_dim, reading, matches!(self.filter, Filter::Reading), Filter::Reading, false, RowTree::Flat);
            }
            let uns = self.data.pdfs.iter().filter(|p| p.topic_ids.is_empty()).count();
            if uns > 0 {
                self.sidebar_row(ui, tr("Unsorted"), Icon::Inbox, pal.txt_dim, uns, matches!(self.filter, Filter::Unsorted), Filter::Unsorted, false, RowTree::Flat);
            }

            ui.add_space(10.0);
            // Topics and tags scroll; the shelves above and the footer stay.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
            ui.spacing_mut().scroll.foreground_color = true;
            egui::ScrollArea::vertical().id_salt("sidebar-list").auto_shrink([false, false]).show(ui, |ui| {
                self.ui_sidebar_topics(ui);

                ui.add_space(10.0);
                let (toggle, add, _) = self.section_header(ui, tr("TAGS"), self.show_tags, &[]);
                if toggle { self.show_tags = !self.show_tags; }
                if add {
                    self.show_new_tag = true;
                    self.edit_name.clear();
                    self.edit_color = PALETTE[1].to_string();
                }
                if self.show_tags {
                    let tags = self.data.tags.clone();
                    ui.vertical(|ui| {
                        for t in &tags {
                            // Same row style as topics: tag icon in the tag's colour.
                            let active = matches!(&self.filter, Filter::Tag(id) if id == &t.id);
                            let count = self.data.pdfs.iter().filter(|p| p.tag_ids.contains(&t.id)).count();
                            let resp = self.sidebar_row(ui, &t.name, Icon::Tag, parse_hex(&t.color), count, active, Filter::Tag(t.id.clone()), false, RowTree::Flat);
                            resp.context_menu(|ui| {
                                if ui.button(tr("Delete tag")).clicked() {
                                    self.confirm = Some(Confirm::DeleteTag(t.id.clone()));
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                }
                ui.add_space(8.0);
            });
        });
    }

    fn sidebar_row(&mut self, ui: &mut egui::Ui, label: &str, icon: Icon, tint: Color32, count: usize, active: bool, target: Filter, draggable: bool, tree: RowTree) -> egui::Response {
        let pal = self.pal;
        let sense = if draggable { Sense::click_and_drag() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), sense);
        let p = ui.painter();
        // Hover and selection ease in and out (a few frames each; nothing
        // repaints once they settle).
        let ctx = ui.ctx().clone();
        let hov = ctx.animate_bool_with_time(resp.id.with("hov"), resp.hovered(), motion(0.12));
        let on = ctx.animate_bool_with_time(resp.id.with("on"), active, motion(0.18));
        if on > 0.01 {
            // The selected row stands a little off the panel: raised fill,
            // a hairline edge, and an accent mark at its side.
            p.rect_filled(rect.translate(Vec2::new(0.0, 1.0)), CornerRadius::same(6), Color32::from_black_alpha((26.0 * on) as u8));
            p.rect_filled(rect, CornerRadius::same(6), pal.card_hov.gamma_multiply(on));
            p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border.gamma_multiply(0.6 * on)), egui::StrokeKind::Inside);
            let mark = Rect::from_center_size(Pos2::new(rect.left() + 1.5, rect.center().y), Vec2::new(3.0, 14.0 * on));
            let mark_c = if matches!(target, Filter::Topic(_) | Filter::Tag(_)) { tint } else { pal.accent };
            p.rect_filled(mark, CornerRadius::same(2), mark_c.gamma_multiply(on));
        }
        if hov > 0.01 && on < 0.99 {
            p.rect_filled(rect, CornerRadius::same(6), pal.card.gamma_multiply(hov * (1.0 - on)));
        }
        // Names lean in a touch towards the pointer.
        let nudge = 2.0 * hov.max(on);
        let cy = rect.center().y;
        // In a tree, each level steps in, and a column on the left holds the
        // fold chevron (empty for topics without subtopics, so names align).
        let (depth, fold) = match tree {
            RowTree::Flat => (None, None),
            RowTree::Leaf(d) => (Some(d), None),
            RowTree::Branch(d, f) => (Some(d), Some(f)),
        };
        let left = rect.left() + depth.map_or(0.0, |d| (d.min(6) as f32) * 14.0 + 16.0);
        let chev = Rect::from_center_size(Pos2::new(left - 8.0, cy), Vec2::splat(14.0));
        let on_chev = |pos: Option<Pos2>| fold.is_some() && pos.is_some_and(|q| chev.expand(5.0).contains(q));
        if let Some(folded) = fold {
            let lit = on_chev(resp.hover_pos());
            // The chevron turns as the list folds and unfolds.
            let key = match &target {
                Filter::Topic(id) => egui::Id::new(("fold", id.as_str())),
                _ => resp.id.with("fold"),
            };
            let open = ctx.animate_bool_with_time(key, !folded, motion(0.16));
            icon::draw_turned(p, Icon::ChevronRight, chev, if lit { pal.txt } else { pal.txt_dim }, open * std::f32::consts::FRAC_PI_2);
        }
        let icon_rect = Rect::from_center_size(Pos2::new(left + 15.0 + nudge * 0.5, cy), Vec2::splat(16.0));
        icon::draw(p, icon, icon_rect, if active { tint } else { tint.gamma_multiply(0.9) });
        // A topic shows a dim pencil in place of its count while hovered:
        // clicking it renames the topic.
        let rename_id = match &target {
            Filter::Topic(id) => Some(id.clone()),
            _ => None,
        };
        let pencil = Rect::from_center_size(Pos2::new(rect.right() - 15.0, cy), Vec2::splat(14.0));
        let show_pencil = rename_id.is_some() && resp.hovered() && self.drag_topic.is_none();
        let on_pencil = |pos: Option<Pos2>| pos.is_some_and(|q| pencil.expand(6.0).contains(q));
        let count_g = p.layout_no_wrap(count.to_string(), egui::FontId::proportional(11.0), pal.txt_dim);
        let count_left = rect.right() - 8.0 - count_g.size().x;
        let right_edge = if rename_id.is_some() { count_left.min(pencil.left() - 2.0) } else { count_left };
        if show_pencil {
            let lit = on_pencil(resp.hover_pos());
            icon::draw(p, Icon::Rename, pencil, if lit { pal.txt } else { pal.txt_dim.gamma_multiply(0.8) });
        } else {
            p.galley(Pos2::new(count_left, cy - count_g.size().y / 2.0), count_g, pal.txt_dim);
        }
        let font = egui::FontId::proportional(13.0);
        let full = one_line(label);
        let shown = fit_text(p, label, &font, (right_edge - (left + 30.0) - 8.0 - nudge).max(16.0));
        let elided = shown != full;
        p.text(Pos2::new(left + 30.0 + nudge, cy), egui::Align2::LEFT_CENTER, shown, font, tabs::lerp_color(pal.txt_dim, pal.txt, on.max(hov * 0.6)));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            let at = resp.interact_pointer_pos();
            match rename_id {
                Some(id) if on_chev(at) => {
                    if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == id) {
                        t.folded = !t.folded;
                    }
                    self.save();
                }
                Some(id) if on_pencil(at) => self.start_topic_rename(&id),
                _ => self.filter = target,
            }
        }
        if show_pencil && on_pencil(resp.hover_pos()) {
            return resp.on_hover_text(tr("Rename topic"));
        }
        if fold.is_some() && on_chev(resp.hover_pos()) {
            return resp.on_hover_text(if fold == Some(true) { tr("Show subtopics") } else { tr("Hide subtopics") });
        }
        if elided { resp.on_hover_text(full) } else { resp }
    }

    /// A collapsible sidebar section header: chevron, label, any `extras`
    /// (icon, on, tooltip) and "add". Returns `(toggle_clicked, add_clicked,
    /// extra_clicked)`.
    fn section_header(&self, ui: &mut egui::Ui, label: &str, open: bool, extras: &[(Icon, bool, &str)]) -> (bool, bool, Option<usize>) {
        let pal = self.pal;
        let mut toggle = false;
        let mut add = false;
        let mut extra = None;
        ui.horizontal(|ui| {
            // The chevron turns as the section opens and closes.
            let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
            let turn = ui.ctx().animate_bool_with_time(egui::Id::new(("section", label)), open, motion(0.16));
            if cresp.hovered() {
                ui.painter().rect_filled(cr, CornerRadius::same(5), pal.card);
            }
            icon::draw_turned(ui.painter(), Icon::ChevronRight, cr.shrink(2.0), pal.txt_dim, turn * std::f32::consts::FRAC_PI_2);
            if cresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                toggle = true;
            }
            let lbl = ui.add(egui::Label::new(egui::RichText::new(label).color(pal.txt_dim).size(10.0).strong()).sense(Sense::click()));
            if lbl.clicked() {
                toggle = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon::button(ui, Icon::Plus, 18.0, pal.txt_dim, pal.card).clicked() {
                    add = true;
                }
                if open {
                    for (i, (ic, on, tip)) in extras.iter().enumerate() {
                        if icon::toggle(ui, *ic, 18.0, if *on { pal.accent } else { pal.txt_dim }, pal.accent.gamma_multiply(0.16), pal.card, *on).on_hover_text(*tip).clicked() {
                            extra = Some(i);
                        }
                    }
                }
            });
        });
        (toggle, add, extra)
    }

    /// How many documents each topic holds, counting its subtopics' too
    /// (a document in two of them counts once).
    fn topic_counts(&self) -> HashMap<String, usize> {
        self.data
            .topics
            .iter()
            .map(|t| {
                let inside = self.data.topic_subtree(&t.id);
                let n = self.data.pdfs.iter().filter(|p| p.topic_ids.iter().any(|x| inside.contains(x))).count();
                (t.id.clone(), n)
            })
            .collect()
    }

    /// Open the "New topic" dialog, for a topic inside `parent` if given.
    pub(super) fn start_new_topic(&mut self, parent: Option<String>) {
        self.show_new_topic = true;
        self.edit_name.clear();
        self.edit_color = parent.as_deref().and_then(|p| self.data.topic(p)).map_or_else(|| self.pal.swatch.to_string(), |t| t.color.clone());
        self.new_topic_parent = parent;
    }

    /// Put a topic inside another (or at the top level with `None`). Refuses
    /// to put a topic inside itself or one of its own subtopics.
    pub(super) fn move_topic(&mut self, id: &str, dest: Option<String>) {
        if dest.as_ref().is_some_and(|d| self.data.topic_home_subtree(id).contains(d)) {
            return;
        }
        if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == id) {
            t.parent = dest.clone();
        }
        // Show where it went.
        if let Some(p) = dest.and_then(|d| self.data.topics.iter_mut().find(|t| t.id == d)) {
            p.folded = false;
        }
        self.data.mend_topic_tree();
        self.save();
    }

    fn ui_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pdfs: &[PdfEntry], salt: &str) {
        let card_w = self.card_w;
        let cover_h = card_w / 0.707;
        let spacing = 14.0;
        let avail = ui.available_width();
        let cols = ((avail + spacing) / (card_w + spacing)).floor().max(1.0) as usize;

        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut rects: Vec<(String, Rect)> = Vec::new();
        egui::Grid::new(("pdf-grid", salt)).spacing(Vec2::new(spacing, spacing)).show(ui, |ui| {
            for (i, pdf) in pdfs.iter().enumerate() {
                let resp = self.ui_card(ui, ctx, pdf, card_w, cover_h, salt);
                rects.push((pdf.id.clone(), resp.rect));
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });

        // Drag-to-reorder within this group: when the dragged card hovers over
        // another card here, move it to that card's slot in the library order.
        if let Some(drag_id) = self.drag_pdf.clone() {
            let in_group = pdfs.iter().any(|p| p.id == drag_id);
            if in_group {
                if let Some(ptr) = pointer {
                    if let Some((target, _)) = rects.iter().find(|(id, r)| id != &drag_id && r.contains(ptr)) {
                        let from = self.data.pdfs.iter().position(|p| p.id == drag_id);
                        let to = self.data.pdfs.iter().position(|p| &p.id == target);
                        if let (Some(from), Some(to)) = (from, to) {
                            // `to` is the target's index in the original order; after
                            // removing `from` it lands just past a forward-moved item
                            // and just before a backward-moved one — an intuitive swap.
                            let item = self.data.pdfs.remove(from);
                            self.data.pdfs.insert(to.min(self.data.pdfs.len()), item);
                        }
                    }
                }
            }
        }
    }

    /// "All documents", grouped into topic sections (a PDF may appear under several).
    fn ui_grouped(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pdfs: &[PdfEntry]) {
        // Topics in tree order; a subtopic's section names its whole path.
        let tree = self.data.topic_tree(false);
        for row in &tree {
            let Some(t) = self.data.topic(&row.id).cloned() else { continue };
            let group: Vec<PdfEntry> = pdfs.iter().filter(|p| p.in_topic(&t.id)).cloned().collect();
            if group.is_empty() {
                continue;
            }
            let name = self.data.topic_path(&t.id);
            self.ui_group_header(ui, Icon::Folder, &name, parse_hex(&t.color), group.len());
            self.ui_grid(ui, ctx, &group, &t.id);
            ui.add_space(16.0);
        }
        let unsorted: Vec<PdfEntry> = pdfs.iter().filter(|p| p.topic_ids.is_empty()).cloned().collect();
        if !unsorted.is_empty() {
            self.ui_group_header(ui, Icon::Inbox, tr("Unsorted"), self.pal.txt_dim, unsorted.len());
            self.ui_grid(ui, ctx, &unsorted, "unsorted");
        }
    }

    fn ui_group_header(&self, ui: &mut egui::Ui, ic: Icon, name: &str, accent: Color32, count: usize) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icon::draw(ui.painter(), ic, r, accent);
            let font = egui::FontId::proportional(14.0);
            let shown = fit_text(ui.painter(), name, &font, (ui.available_width() - 60.0).max(40.0));
            let elided = shown != one_line(name);
            let l = ui.label(egui::RichText::new(shown).color(pal.txt).size(14.0).strong());
            if elided {
                l.on_hover_text(one_line(name));
            }
            ui.label(egui::RichText::new(count.to_string()).color(pal.txt_dim).size(12.0));
        });
        let sep_y = ui.cursor().top() + 2.0;
        ui.painter().hline(ui.max_rect().x_range(), sep_y, Stroke::new(1.0_f32, pal.border));
        ui.add_space(8.0);
    }

    /// One library card. `salt` names the group it is drawn in: a PDF filed
    /// under several topics appears once per group, and each copy needs its
    /// own widget ids (otherwise opening one card's menu opens them all).
    fn ui_card(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, pdf: &PdfEntry, w: f32, cover_h: f32, salt: &str) -> egui::Response {
        let pal = self.pal;
        let total_h = cover_h + 46.0;
        // On touch screens a drag scrolls the library; reordering is desktop-only.
        let sense = if self.mobile { Sense::click() } else { Sense::click_and_drag() };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, total_h), sense);
        let dragging = self.drag_pdf.as_deref() == Some(pdf.id.as_str());
        if resp.drag_started() {
            self.drag_pdf = Some(pdf.id.clone());
        }
        let popup_id = egui::Id::new(("card-menu", pdf.id.as_str(), salt));
        let menu_open = self.card_menu.is_some();
        let popup_open = self.card_menu.as_ref().is_some_and(|m| m.ids.contains(&pdf.id));
        let chosen = self.selected.contains(&pdf.id);
        let p = ui.painter().clone();
        let active = resp.hovered() || popup_open || dragging;
        // Cards rest on a soft shadow and lift a little under the pointer
        // (eased over a few frames; still once settled).
        let lift = if self.mobile { 0.0 } else { ui.ctx().animate_bool_with_time(resp.id.with("lift"), active, motion(0.14)) };
        let rect = rect.translate(Vec2::new(0.0, -2.0 * lift));
        for (k, a) in [(1.0_f32, 34.0_f32), (2.5, 18.0), (4.5, 8.0)] {
            let a = a * (0.55 + 0.75 * lift);
            p.rect_filled(rect.translate(Vec2::new(0.0, k * (1.0 + lift))).expand(k * 0.3), CornerRadius::same(11), Color32::from_black_alpha(a as u8));
        }
        p.rect_filled(rect, CornerRadius::same(10), tabs::lerp_color(pal.card, pal.card_hov, lift.max(if active { 1.0 } else { 0.0 })));
        let border = if chosen { Stroke::new(2.0_f32, pal.accent) } else if dragging { Stroke::new(1.6_f32, pal.accent) } else { Stroke::new(1.0_f32, tabs::lerp_color(pal.border, pal.accent.gamma_multiply(0.6), lift)) };
        p.rect_stroke(rect, CornerRadius::same(10), border, egui::StrokeKind::Inside);
        let shine = self.fresh.get(&pdf.id).map(|t0| ui.input(|i| i.time) - t0);
        if let Some(t) = shine {
            if self.scroll_to_fresh {
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
                self.scroll_to_fresh = false;
            }
            if t > FRESH_SECS || resp.clicked() {
                self.fresh.remove(&pdf.id);
            }
        }

        // Cards well out of sight only hold their place: nothing to draw, and
        // no cover to load until they come near.
        let clip = ui.clip_rect();
        if !dragging && !clip.expand2(Vec2::new(0.0, clip.height() * 0.5)).intersects(rect) {
            return resp;
        }

        let cover_rect = Rect::from_min_size(rect.min, Vec2::new(w, cover_h));

        // ensure cover
        self.ensure_cover(pdf);
        match self.covers.get(&pdf.id) {
            Some(Cover::Ready(tex)) => {
                // Rounded at the top to sit inside the card's corners.
                let r = CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 };
                paint_cover(&p, tex, cover_rect.shrink(1.0), w * 0.07, r, &pal);
            }
            Some(Cover::Failed) => {
                icon::draw(&p, Icon::File, Rect::from_center_size(cover_rect.center(), Vec2::splat(34.0)), pal.txt_dim.gamma_multiply(0.7));
            }
            _ => {
                icon::draw(&p, Icon::File, Rect::from_center_size(cover_rect.center(), Vec2::splat(34.0)), pal.txt_dim.gamma_multiply(0.35));
            }
        }

        // A hairline between the cover and the name, so a white page still
        // reads as a cover on a light card.
        p.hline(cover_rect.x_range().shrink(1.0), cover_rect.bottom(), Stroke::new(1.0_f32, pal.border));

        // reading progress along the bottom edge of the cover
        if let Some(pos) = self.data.positions.get(&pdf.id).filter(|r| r.pages > 0 && r.page > 1) {
            let bar = Rect::from_min_size(Pos2::new(cover_rect.left() + 1.0, cover_rect.bottom() - 4.0), Vec2::new(w - 2.0, 3.0));
            p.rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha(70));
            p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * pos.progress(), 3.0)), CornerRadius::ZERO, pal.accent);
        }

        // Topic chips over the cover, tinted with the topic colour. The topic
        // the card is shown under (its section, or the topic open) goes
        // without saying, so only the others are named.
        let context = if self.data.topic(salt).is_some() {
            Some(salt.to_string())
        } else if let Filter::Topic(id) = &self.filter {
            Some(id.clone())
        } else {
            None
        };
        let topic_chips: Vec<(String, Color32)> = pdf
            .topic_ids
            .iter()
            .filter(|id| context.as_deref() != Some(id.as_str()))
            .filter_map(|id| self.data.topic(id))
            .map(|t| (t.name.clone(), parse_hex(&t.color)))
            .collect();
        if let Some((name, col)) = topic_chips.first() {
            let font = egui::FontId::proportional(10.0);
            let extra_w = if topic_chips.len() > 1 { 26.0 } else { 0.0 };
            let label = fit_text(&p, name, &font, w - 40.0 - extra_w);
            let galley = p.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE);
            let extra = if topic_chips.len() > 1 { format!("  +{}", topic_chips.len() - 1) } else { String::new() };
            let cw = (galley.size().x + 14.0 + extra.len() as f32 * 6.0).min(w - 12.0);
            let chip = Rect::from_min_size(Pos2::new(cover_rect.left() + 6.0, cover_rect.bottom() - 22.0), Vec2::new(cw, 16.0));
            p.rect_filled(chip, CornerRadius::same(8), col.gamma_multiply(0.9));
            p.text(chip.left_center() + Vec2::new(7.0, 0.0), egui::Align2::LEFT_CENTER, format!("{label}{extra}"), font, Color32::from_rgb(0x1a, 0x18, 0x14));
        }

        // name + meta
        let name_pos = Pos2::new(rect.left() + 9.0, cover_rect.bottom() + 8.0);
        let name_font = egui::FontId::proportional(12.0);
        let title = self.shown_name(pdf);
        p.text(name_pos, egui::Align2::LEFT_TOP, fit_text(&p, &title, &name_font, w - 18.0), name_font.clone(), pal.txt);
        // Found by something other than its name: say what ("Author: …").
        // Otherwise its size and length; its topics are on the cover.
        let why = if self.search.trim().is_empty() { None } else { self.search_hits().get(&pdf.id).and_then(|h| h.why.clone()) };
        let pages = self.index.docs.get(&pdf.id).map(|m| m.pages).filter(|n| *n > 0).or_else(|| self.data.positions.get(&pdf.id).map(|r| r.pages).filter(|n| *n > 0));
        let meta = match (&why, pages) {
            (Some((f, v)), _) => format!("{}: {v}", f.label()),
            (None, Some(n)) => trf!("{size} · {n} pages", size = fmt_size(pdf.size), n = n),
            (None, None) => fmt_size(pdf.size),
        };
        let meta_font = egui::FontId::proportional(10.5);
        p.text(Pos2::new(rect.left() + 9.0, cover_rect.bottom() + 26.0), egui::Align2::LEFT_TOP, fit_text(&p, &meta, &meta_font, w - 18.0), meta_font, if why.is_some() { pal.accent } else { pal.txt_dim });
        // The full name on hover, since the card may have shortened it (and
        // the whole reason it was found).
        let resp = if dragging {
            resp
        } else if let Some((f, v)) = &why {
            resp.on_hover_text(format!("{}\n{}: {v}", self.name_tip(pdf), f.label()))
        } else {
            resp.on_hover_text(self.name_tip(pdf))
        };

        if !pdf.exists {
            // "Missing" badge: warning glyph + label on a dark pill.
            let red = Color32::from_rgb(0xe0, 0x5d, 0x5d);
            let badge = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top() + 6.0), Vec2::new(66.0, 18.0));
            p.rect_filled(badge, CornerRadius::same(9), pal.panel.gamma_multiply(0.92));
            icon::draw(&p, Icon::Warning, Rect::from_min_size(badge.min + Vec2::new(4.0, 2.0), Vec2::splat(14.0)), red);
            p.text(badge.left_center() + Vec2::new(21.0, 0.0), egui::Align2::LEFT_CENTER, tr("missing"), egui::FontId::proportional(10.0), red);
        }

        // hover overflow (three-dots) button → same menu as right-click
        let dots_rect = if self.mobile {
            // Always shown on a phone, with a finger-sized target.
            Rect::from_min_size(Pos2::new(cover_rect.right() - 38.0, cover_rect.top() + 4.0), Vec2::splat(34.0))
        } else {
            Rect::from_min_size(Pos2::new(cover_rect.right() - 26.0, cover_rect.top() + 6.0), Vec2::splat(20.0))
        };
        let dots_resp = ui.interact(dots_rect, popup_id.with("dots"), Sense::click());
        if self.mobile {
            let c = dots_rect.center();
            p.circle_filled(c, 13.0, pal.panel.gamma_multiply(0.9));
            icon::draw(&p, Icon::DotsV, Rect::from_center_size(c, Vec2::splat(18.0)), pal.txt);
        } else if active {
            p.rect_filled(dots_rect, CornerRadius::same(6), pal.panel.gamma_multiply(0.92));
            p.rect_stroke(dots_rect, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            icon::draw(&p, Icon::DotsV, dots_rect, pal.txt);
        }
        if dots_resp.clicked() {
            if self.mobile {
                self.m_menu = Some(mobile::MMenu::Card(pdf.id.clone()));
            } else {
                self.open_card_menu(&pdf.id, dots_rect.left_bottom() + Vec2::new(0.0, 4.0));
            }
        }
        if chosen {
            // A tick in the corner, and the accent border drawn over the cover.
            p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(2.0_f32, pal.accent), egui::StrokeKind::Inside);
            let bx = Rect::from_min_size(cover_rect.min + Vec2::splat(8.0), Vec2::splat(20.0));
            p.rect_filled(bx, CornerRadius::same(5), pal.accent);
            let pts = [bx.left_center() + Vec2::new(4.5, 0.5), bx.center_bottom() + Vec2::new(-1.5, -5.5), bx.right_top() + Vec2::new(-4.5, 6.0)];
            p.line_segment([pts[0], pts[1]], Stroke::new(2.0_f32, pal.on_accent));
            p.line_segment([pts[1], pts[2]], Stroke::new(2.0_f32, pal.on_accent));
        }

        if let Some(t) = shine {
            draw_shine(ui, &pal, rect, cover_rect, t as f32);
        }

        // open the reader on a plain card click (a drag reorders instead)
        // (a click beside an open menu only closes it; Ctrl+click chooses).
        if resp.clicked() && !dots_resp.hovered() && !menu_open {
            if !self.mobile && ui.input(|i| i.modifiers.command) {
                self.toggle_selected(&pdf.id);
            } else {
                self.selected.clear();
                self.open_reader(pdf);
            }
        }
        if dragging {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if resp.long_touched() || resp.secondary_clicked() {
            self.ask_card_menu(ui, &pdf.id);
        }
        resp
    }

    /// A right click or a long press on a document: its menu (a sheet on
    /// the touch layout).
    fn ask_card_menu(&mut self, ui: &egui::Ui, id: &str) {
        if self.mobile {
            self.m_menu = Some(mobile::MMenu::Card(id.to_string()));
        } else if let Some(at) = ui.input(|i| i.pointer.interact_pos()) {
            self.open_card_menu(id, at);
        }
    }

    /// Take a document out of the library (the file itself stays).
    fn remove_from_library(&mut self, id: &str) {
        let Some(path) = self.data.pdfs.iter().find(|p| p.id == id).map(|p| p.path.clone()) else { return };
        self.data.pdfs.retain(|p| p.id != id);
        self.data.highlights.remove(id);
        self.data.positions.remove(id);
        self.data.unsaved.remove(id);
        self.covers.remove(id);
        engine::forget_cover(&path);
        self.save();
    }

    /// Rename a document's file to match its new name, in the same folder.
    /// If it's open, the reader follows it to the new path.
    fn rename_file_on_disk(&mut self, id: &str, name: &str) -> Result<(), String> {
        let Some(p) = self.data.pdfs.iter().find(|p| p.id == id) else { return Ok(()) };
        let old = std::path::PathBuf::from(&p.path);
        let stem = file_stem_for(name);
        if stem.is_empty() {
            return Err(tr("That name can't be used for a file.").to_string());
        }
        let ext = old.extension().and_then(|e| e.to_str()).unwrap_or("pdf").to_string();
        let new = old.with_file_name(format!("{stem}.{ext}"));
        if new == old {
            return Ok(());
        }
        // Another file of that name (not just this one in other letter case).
        let same = |a: &std::path::Path, b: &std::path::Path| std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok();
        if new.exists() && !same(&new, &old) {
            return Err(trf!("“{name}” is already in that folder.", name = format!("{stem}.{ext}")));
        }
        std::fs::rename(&old, &new).map_err(|e| e.to_string())?;
        let new_path = new.to_string_lossy().into_owned();
        for p in self.data.pdfs.iter_mut().filter(|p| p.id == id) {
            p.path = new_path.clone();
        }
        if let Some(r) = self.reader.as_ref().filter(|r| r.pdf_id == id) {
            let name = r.name.clone();
            if matches!(self.view, View::Reader) {
                self.open_reader_path(id.to_string(), new_path.clone(), name);
            } else {
                // Not on screen: it reopens from the new path next time.
                self.worker.send(Req::Close);
                self.reader = None;
            }
        }
        // A tab waiting with it opens the new path.
        for t in self.tabs.iter_mut().filter(|t| t.id == id) {
            t.path = new_path.clone();
            if let Some(r) = t.parked.as_mut() {
                r.path = new_path.clone();
            }
        }
        Ok(())
    }

    fn start_rename(&mut self, pdf: &PdfEntry) {
        self.renaming = Some(pdf.id.clone());
        self.edit_name = pdf.name.clone();
    }

    /// Ask for a new name for a topic.
    pub(super) fn start_topic_rename(&mut self, id: &str) {
        if let Some(t) = self.data.topic(id) {
            self.edit_name = t.name.clone();
            self.renaming_topic = Some(id.to_string());
        }
    }

    /// Switch the interface language ("" follows the system).
    fn set_lang(&mut self, code: &str) {
        self.data.lang = code.to_string();
        i18n::apply(code);
        self.save();
    }

    /// Keep only so many covers in memory: past that, the ones not shown for
    /// the longest go. They come back from the disk cache in an instant.
    fn trim_covers(&mut self) {
        self.frame_nr += 1;
        let max = if matches!(self.view, View::Library) { COVERS_KEPT } else { COVERS_PARKED };
        let mut idle: Vec<(u64, &String)> = self
            .covers
            .iter()
            .filter(|(_, c)| matches!(c, Cover::Ready(_)))
            .map(|(id, _)| (self.cover_used.get(id).copied().unwrap_or(0), id))
            .collect();
        if idle.len() <= max {
            return;
        }
        idle.sort_unstable();
        let shown = self.frame_nr.saturating_sub(2);
        let go: Vec<String> = idle[..idle.len() - max].iter().take_while(|(used, _)| *used < shown).map(|(_, id)| id.to_string()).collect();
        for id in go {
            self.covers.remove(&id);
            self.cover_used.remove(&id);
        }
    }

    fn ensure_cover(&mut self, pdf: &PdfEntry) {
        match self.cover_used.get_mut(&pdf.id) {
            Some(used) => *used = self.frame_nr,
            None => drop(self.cover_used.insert(pdf.id.clone(), self.frame_nr)),
        }
        if self.covers.contains_key(&pdf.id) {
            return;
        }
        if !pdf.exists || self.engine_err.is_some() {
            self.covers.insert(pdf.id.clone(), Cover::Failed);
            return;
        }
        self.covers.insert(pdf.id.clone(), Cover::Loading);
        self.worker.send(Req::Cover {
            id: pdf.id.clone(),
            path: pdf.path.clone(),
            target_w: COVER_W,
        });
    }

    // ── Modals ──────────────────────────────────────────────────────────────
    fn ui_modals(&mut self, ctx: &egui::Context) {
        let pal = self.pal;

        // Confirm before deleting a topic.
        if let Some(id) = self.confirm_delete_topic.clone() {
            let name = self.data.topic(&id).map(|t| t.name.clone()).unwrap_or_default();
            let n = self.data.pdfs.iter().filter(|p| p.in_topic(&id)).count();
            let subs = self.data.topics.iter().filter(|t| t.parent.as_deref() == Some(id.as_str())).count();
            let mut detail = match n {
                0 => tr("It's empty.").to_string(),
                1 => tr("Your document stays in the library.").to_string(),
                n => trf!("Its {n} documents stay in the library.", n = n),
            };
            match subs {
                0 => {}
                1 => detail = format!("{detail} {}", tr("Its subtopic moves up a level.")),
                _ => detail = format!("{detail} {}", tr("Its subtopics move up a level.")),
            }
            let mut dismiss = backdrop(ctx, "topic-del-backdrop");
            let mut confirm = false;
            dialog(ctx, &pal, "topic-del", |ui| {
                dialog_header(
                    ui,
                    &pal,
                    Icon::Trash,
                    DANGER,
                    &trf!("Delete “{name}”?", name = name),
                    Some(&detail),
                );
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Delete"), true, true);
                confirm |= ok;
                dismiss |= cancel;
            });
            if confirm {
                self.data.pdfs.iter_mut().for_each(|p| p.topic_ids.retain(|x| x != &id));
                let up = self.data.topic(&id).and_then(|t| t.parent.clone());
                for t in self.data.topics.iter_mut().filter(|t| t.parent.as_deref() == Some(id.as_str())) {
                    t.parent = up.clone();
                }
                self.data.topics.retain(|x| x.id != id);
                self.data.mend_topic_tree();
                if matches!(&self.filter, Filter::Topic(f) if f == &id) {
                    self.filter = Filter::All;
                }
                self.drag_topic = None;
                self.save();
                self.confirm_delete_topic = None;
            } else if dismiss {
                self.confirm_delete_topic = None;
            }
        }

        // Confirm a deletion: removing a document, a tag or a highlight.
        if let Some(c) = self.confirm.clone() {
            let (title, detail, button) = match &c {
                Confirm::RemovePdfs(ids) if ids.len() > 1 => {
                    (trf!("Remove {n} documents?", n = ids.len()), Some(tr("The files stay on your device.").to_string()), tr("Remove"))
                }
                Confirm::RemovePdfs(ids) => {
                    let id = ids.first().cloned().unwrap_or_default();
                    let name = self.data.pdfs.iter().find(|p| p.id == id).map(|p| one_line(&p.name)).unwrap_or_default();
                    (trf!("Remove “{name}”?", name = name), Some(tr("The file stays on your device.").to_string()), tr("Remove"))
                }
                Confirm::DeleteTag(id) => {
                    let name = self.data.tag(id).map(|t| t.name.clone()).unwrap_or_default();
                    (trf!("Delete “{name}”?", name = name), Some(tr("Your documents stay. Only the tag goes.").to_string()), tr("Delete"))
                }
                Confirm::DeleteHighlight(h) => (
                    match h.kind {
                        MarkKind::Note => tr("Delete this note?"),
                        MarkKind::Text => tr("Delete this text box?"),
                        MarkKind::Highlight => tr("Delete this highlight?"),
                    }
                    .to_string(),
                    (!self.mobile).then(|| tr("Ctrl+Z brings it back.").to_string()),
                    tr("Delete"),
                ),
            };
            // "Ask before deleting" can be turned off in the settings.
            let ask = !self.data.no_confirm;
            let mut dismiss = ask && backdrop(ctx, "confirm-backdrop");
            let mut ok = !ask;
            if ask {
                dialog(ctx, &pal, "confirm", |ui| {
                    dialog_header(ui, &pal, Icon::Trash, DANGER, &title, detail.as_deref());
                    let (yes, no) = dialog_buttons(ui, &pal, button, true, true);
                    ok |= yes;
                    dismiss |= no;
                });
            }
            if ok {
                match c {
                    Confirm::RemovePdfs(ids) => ids.iter().for_each(|id| self.remove_from_library(id)),
                    Confirm::DeleteTag(id) => {
                        self.data.pdfs.iter_mut().for_each(|p| p.tag_ids.retain(|x| x != &id));
                        self.data.tags.retain(|x| x.id != id);
                        if matches!(&self.filter, Filter::Tag(f) if f == &id) {
                            self.filter = Filter::All;
                        }
                        self.save();
                    }
                    Confirm::DeleteHighlight(h) => self.edit(Edit::Remove(h)),
                }
                self.confirm = None;
            } else if dismiss {
                self.confirm = None;
            }
        }

        // Rename a document: its name in Folio, and the file too if asked.
        if let Some(id) = self.renaming.clone() {
            let mut dismiss = backdrop(ctx, "rename-backdrop");
            let mut done = false;
            let mut flip_file = false;
            // Only files on this device; a Drive document is a cached copy.
            let local_ext = self
                .data
                .pdfs
                .iter()
                .find(|p| p.id == id)
                .filter(|p| p.exists && !is_cached_copy(&p.path))
                .map(|p| std::path::Path::new(&p.path).extension().and_then(|e| e.to_str()).unwrap_or("pdf").to_string());
            dialog(ctx, &pal, "rename", |ui| {
                dialog_header(ui, &pal, Icon::Rename, pal.accent, tr("Rename document"), None);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.edit_name)
                        .desired_width(f32::INFINITY)
                        .char_limit(200)
                        .font(egui::FontId::proportional(if self.mobile { 17.0 } else { 14.0 }))
                        .margin(egui::Margin::symmetric(8, if self.mobile { 10 } else { 5 }))
                        .hint_text(egui::RichText::new(tr("Name")).color(pal.txt_dim.gamma_multiply(0.55))),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    resp.request_focus();
                }
                if let Some(ext) = &local_ext {
                    ui.add_space(4.0);
                    let stem = file_stem_for(&self.edit_name);
                    let hint = if stem.is_empty() { String::new() } else { format!("{stem}.{ext}") };
                    flip_file = settings::toggle(ui, &pal, tr("Rename the file too"), (!hint.is_empty()).then_some(hint.as_str()), self.data.rename_file);
                }
                let valid = !self.edit_name.trim().is_empty();
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Save"), valid, false);
                done |= ok && valid;
                dismiss |= cancel;
            });
            if flip_file {
                self.data.rename_file = !self.data.rename_file;
                self.save();
            }
            if done {
                let name = one_line(self.edit_name.trim());
                if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == id) {
                    p.name = name.clone();
                }
                let meta = self.index.docs.get(&id);
                let shown = display_title_by(&name, meta.map(|m| m.title.as_str()), meta.map(|m| m.author.as_str()).filter(|a| !a.trim().is_empty()));
                if let Some(r) = self.reader.as_mut().filter(|r| r.pdf_id == id) {
                    r.name = shown;
                }
                if self.data.rename_file && local_ext.is_some() {
                    if let Err(e) = self.rename_file_on_disk(&id, &name) {
                        self.notify(ctx, ToastKind::Error, tr("Couldn't rename the file"), Some(e));
                    }
                }
                self.save();
                self.renaming = None;
            } else if dismiss {
                self.renaming = None;
            }
        }

        self.ui_note_dialog(ctx);

        // Rename a topic.
        if let Some(id) = self.renaming_topic.clone() {
            let mut dismiss = backdrop(ctx, "rename-topic-backdrop");
            let mut done = false;
            let tint = self.data.topic(&id).map_or(pal.accent, |t| parse_hex(&t.color));
            dialog(ctx, &pal, "rename-topic", |ui| {
                dialog_header(ui, &pal, Icon::Folder, tint, tr("Rename topic"), None);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.edit_name)
                        .desired_width(f32::INFINITY)
                        .char_limit(80)
                        .font(egui::FontId::proportional(if self.mobile { 17.0 } else { 14.0 }))
                        .margin(egui::Margin::symmetric(8, if self.mobile { 10 } else { 5 }))
                        .hint_text(egui::RichText::new(tr("Name")).color(pal.txt_dim.gamma_multiply(0.55))),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    resp.request_focus();
                }
                let valid = !self.edit_name.trim().is_empty();
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Save"), valid, false);
                done |= ok && valid;
                dismiss |= cancel;
            });
            if done {
                let name = one_line(self.edit_name.trim());
                if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == id) {
                    t.name = name;
                }
                self.save();
                self.renaming_topic = None;
            } else if dismiss || self.data.topic(&id).is_none() {
                self.renaming_topic = None;
            }
        }

        // New topic / new tag: a name and a colour.
        for is_topic in [true, false] {
            let showing = if is_topic { self.show_new_topic } else { self.show_new_tag };
            if !showing {
                continue;
            }
            let id = if is_topic { "new-topic" } else { "new-tag" };
            let mut dismiss = backdrop(ctx, &format!("{id}-backdrop"));
            let mut create = false;
            dialog(ctx, &pal, id, |ui| {
                let parent = if is_topic { self.new_topic_parent.as_deref().and_then(|p| self.data.topic(p)) } else { None };
                let (ic, title, hint) = if parent.is_some() {
                    (Icon::Folder, tr("New subtopic"), tr("Subtopic name"))
                } else if is_topic {
                    (Icon::Folder, tr("New topic"), tr("Topic name"))
                } else {
                    (Icon::Tag, tr("New tag"), tr("Tag name"))
                };
                let inside = parent.map(|t| trf!("Inside “{name}”", name = self.data.topic_path(&t.id)));
                dialog_header(ui, &pal, ic, parse_hex(&self.edit_color), title, inside.as_deref());
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.edit_name)
                        .desired_width(f32::INFINITY)
                        .char_limit(80)
                        .font(egui::FontId::proportional(if self.mobile { 17.0 } else { 14.0 }))
                        .margin(egui::Margin::symmetric(8, if self.mobile { 10 } else { 5 }))
                        .hint_text(egui::RichText::new(hint).color(pal.txt_dim.gamma_multiply(0.55))),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    resp.request_focus();
                }
                ui.add_space(8.0);
                color_picker(ui, &pal, &mut self.edit_color);
                let valid = !self.edit_name.trim().is_empty();
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Create"), valid, false);
                create |= ok && valid;
                dismiss |= cancel;
            });
            if create {
                let name = self.edit_name.trim().to_string();
                let color = self.edit_color.clone();
                if is_topic {
                    let id = uuid::Uuid::new_v4().to_string();
                    let parent = self.new_topic_parent.take().filter(|p| self.data.topic(p).is_some());
                    if let Some(t) = parent.as_ref().and_then(|p| self.data.topics.iter_mut().find(|t| &t.id == p)) {
                        t.folded = false;
                    }
                    self.data.topics.push(Topic::new(id.clone(), one_line(&name), color, parent));
                    // If launched from a PDF's menu, assign the new topic to it.
                    let ids = std::mem::take(&mut self.pending_topic_pdfs);
                    for p in self.data.pdfs.iter_mut().filter(|p| ids.contains(&p.id)) {
                        p.topic_ids.push(id.clone());
                    }
                    self.show_new_topic = false;
                } else {
                    let id = uuid::Uuid::new_v4().to_string();
                    self.data.tags.push(Tag { id: id.clone(), name, color });
                    if let Some(pdf_id) = self.pending_tag_pdf.take() {
                        if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == pdf_id) {
                            if !p.tag_ids.contains(&id) {
                                p.tag_ids.push(id);
                            }
                        }
                    }
                    self.show_new_tag = false;
                }
                self.save();
            } else if dismiss {
                if is_topic {
                    self.show_new_topic = false;
                    self.pending_topic_pdfs.clear();
                    self.new_topic_parent = None;
                } else {
                    self.show_new_tag = false;
                    self.pending_tag_pdf = None;
                }
            }
        }
    }

    // ── Reader ──────────────────────────────────────────────────────────────
    fn ui_reader(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let now = ctx.input(|i| i.time);
        // Signing takes Back / Escape first: the pad, then signing mode.
        self.sign_escape(ctx);
        // While signing, the pointer either moves the page or places a box.
        if let Some(r) = &mut self.reader {
            if r.sign.is_some() && !matches!(r.tool, ReaderTool::Pan | ReaderTool::Sign) {
                r.tool = ReaderTool::Sign;
            } else if r.sign.is_none() && r.tool == ReaderTool::Sign {
                r.tool = ReaderTool::Pan;
            }
        }

        // ── Keyboard shortcuts ───────────────────────────────────────────────
        // While a text box (find, page number) has focus, editing keys belong
        // to it: Ctrl+Z undoes typing there, Ctrl+C copies its text.
        let typing = ctx.wants_keyboard_input();
        let shortcut = |m: egui::Modifiers, k: egui::Key| ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(m, k)));
        let cmd = egui::Modifiers::COMMAND;
        let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        // Shift variants first: shortcut matching ignores an extra Shift.
        let mut want_save_copy = shortcut(cmd_shift, egui::Key::S);
        let mut want_save = shortcut(cmd, egui::Key::S);
        let mut want_close = shortcut(cmd, egui::Key::W);
        let mut want_find = shortcut(cmd, egui::Key::F);
        let zoom_in_key = shortcut(cmd, egui::Key::Plus) || shortcut(cmd, egui::Key::Equals);
        let zoom_out_key = shortcut(cmd, egui::Key::Minus);
        let fit_key = shortcut(cmd, egui::Key::Num0);
        // Turn the pages: Ctrl+] / Ctrl+[, or R / Shift+R (brackets need
        // AltGr on some keyboards).
        let mut rot_step = if shortcut(cmd, egui::Key::CloseBracket) {
            1
        } else if shortcut(cmd, egui::Key::OpenBracket) {
            -1
        } else {
            0
        };
        if !typing && rot_step == 0 {
            rot_step = ctx.input(|i| match i.key_pressed(egui::Key::R) && !i.modifiers.command && !i.modifiers.alt {
                true if i.modifiers.shift => -1,
                true => 1,
                false => 0,
            });
        }
        let (mut want_undo, mut want_redo, mut copy_key) = (false, false, false);
        if !typing {
            want_redo = shortcut(cmd_shift, egui::Key::Z) || shortcut(cmd, egui::Key::Y);
            want_undo = shortcut(cmd, egui::Key::Z);
            // egui turns Ctrl/⌘+C into a Copy event rather than a key press.
            copy_key = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
        }
        let (find_next_key, find_prev_key) = ctx.input(|i| {
            let f3 = i.key_pressed(egui::Key::F3) || (i.modifiers.command && i.key_pressed(egui::Key::G));
            (f3 && !i.modifiers.shift, f3 && i.modifiers.shift)
        });
        // Escape belongs to an open dialog first.
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.modal_open();

        // ── Toolbar ──────────────────────────────────────────────────────────
        let unsaved = self.reader_unsaved();
        let mut zoom_step = 0i32;
        let mut zoom_set: Option<f32> = None;
        let mut fit_set: Option<Fit> = None;
        let mut do_copy = false;
        let mut toggle_outline = false;
        let mut tone_set: Option<Tone> = None;
        let mut book_set: Option<bool> = None;
        // Share: Some(true) copies the file, Some(false) shows it in its
        // folder (desktop); a phone opens the share sheet either way.
        let mut want_share: Option<bool> = None;
        let mut want_sign = false;
        let mut want_refresh = false;
        let cur_tone = self.tone;
        if self.mobile {
            let a = self.ui_mobile_reader_bars(ctx);
            want_save |= a.save;
            want_save_copy |= a.save_copy;
            want_close |= a.close;
            want_find |= a.find;
            want_undo |= a.undo;
            want_redo |= a.redo;
            do_copy |= a.copy;
            fit_set = fit_set.or(a.fit);
            zoom_step += a.type_step;
            if a.rotate != 0 {
                rot_step = a.rotate;
            }
            tone_set = tone_set.or(a.tone);
            book_set = book_set.or(a.book);
            if a.share {
                want_share = Some(true);
            }
            want_sign |= a.sign;
            want_refresh |= a.refresh;
            // A narrow desktop window still has a window to fill.
            let mut want_full = a.full;
            if !platform::is_phone() && ctx.input(|i| i.key_pressed(egui::Key::F11)) {
                want_full = Some(!self.full);
            }
            // Back (Escape on Android) closes the find bar, a pending
            // delete or the selection first (handled below), then the document.
            let back = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let busy = self.reader.as_ref().is_some_and(|r| r.find.open || r.pending_delete.is_some() || r.selection.is_some());
            if back && !busy && !self.show_outline && self.browser.is_none() && !self.modal_open() {
                if self.full {
                    // Escape leaves full screen before anything else.
                    want_full = Some(false);
                } else if self.m_immersive {
                    // First Back brings the bars back.
                    self.m_immersive = false;
                } else {
                    want_close = true;
                }
            }
            if let Some(on) = want_full {
                self.set_full(ctx, on);
            }
        } else {
        let mut want_full: Option<bool> = None;
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            want_full = Some(!self.full);
        }
        let bars = !self.full;
        // A narrow window (a tablet held upright) can't fit the whole bar.
        // What doesn't fit goes elsewhere, in this order: the fit buttons
        // (also in the zoom menu), the tool's colours (to a strip below),
        // then the paper swatches (to the ⋮ menu).
        let widths_id = sid("reader-tb-widths");
        let mut wd = ctx.data(|d| d.get_temp::<TbWidths>(widths_id)).unwrap_or_default();
        let mut palette_below = false;
        egui::TopBottomPanel::top(sid("reader-tb"))
            .exact_height(40.0)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)))
            .show_animated(ctx, bars, |ui| {
                ui.horizontal_centered(|ui| {
                    let x0 = ui.cursor().min.x;
                    let room = ui.available_width();
                    if icon::button(ui, Icon::Contents, 26.0, pal.txt, pal.card_hov).on_hover_text(tr("Contents")).clicked() {
                        toggle_outline = true;
                    }
                    ui.separator();
                    let Some(r) = &mut self.reader else { return };
                    let fits = |w: f32| w + 8.0 <= room;
                    let wants_palette = has_tool_palette(r);
                    let show_tones = fits(wd.base + wd.rest + wd.tones);
                    let show_palette = wants_palette && fits(wd.base + wd.palette + wd.rest + wd.tones);
                    let right = wd.rest + if show_tones { wd.tones } else { 0.0 };
                    let show_opt = fits(wd.base + wd.opt + right + if show_palette { wd.palette } else { 0.0 });
                    // Pages turn in a PDF or DjVu, not while signing.
                    let turnable = r.turnable() && r.sign.is_none();
                    palette_below = wants_palette && !show_palette;

                    // File: save into the PDF, or to a new file. (Other
                    // books keep their highlights in Folio.)
                    let writable = crate::doc::writable(&r.path);
                    let save_tint = if unsaved { pal.accent } else if writable { pal.txt } else { pal.txt_dim.gamma_multiply(0.5) };
                    let save_tip = if r.saving {
                        tr("Saving…").to_string()
                    } else if !writable {
                        tr(engine::ONLY_PDF).to_string()
                    } else if unsaved {
                        tip("Save into the PDF", "Ctrl+S")
                    } else {
                        tr("Nothing to save").to_string()
                    };
                    let save_resp = icon::button(ui, Icon::Save, 26.0, save_tint, pal.card_hov).on_hover_text(save_tip);
                    if unsaved {
                        let c = save_resp.rect.right_top() + Vec2::new(-5.0, 5.0);
                        ui.painter().circle_filled(c, 3.0, pal.accent);
                    }
                    if save_resp.clicked() {
                        want_save = true;
                    }
                    let more = icon::button(ui, Icon::DotsV, 22.0, pal.txt_dim, pal.card_hov).on_hover_text(tr("More"));
                    let more_id = ui.make_persistent_id("reader-more");
                    if more.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(more_id));
                    }
                    egui::popup_below_widget(ui, more_id, &more, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                        ui.set_min_width(250.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if writable {
                            if menu_item(ui, &pal, Icon::Save, tr("Save"), Some("Ctrl+S")).clicked() {
                                want_save = true;
                            }
                            if menu_item(ui, &pal, Icon::SaveCopy, tr("Save a copy…"), Some("Ctrl+Shift+S")).clicked() {
                                want_save_copy = true;
                            }
                            menu_rule(ui, &pal);
                            if menu_item(ui, &pal, Icon::Sign, tr("Sign…"), None).on_hover_text(tr("Draw your signature on a page")).clicked() {
                                want_sign = true;
                            }
                            menu_rule(ui, &pal);
                        }
                        if menu_item(ui, &pal, Icon::Copy, tr("Copy file"), None).on_hover_text(tr("Paste it into a chat, an email or a folder")).clicked() {
                            want_share = Some(true);
                        }
                        if menu_item(ui, &pal, Icon::Open, tr("Show in folder"), None).clicked() {
                            want_share = Some(false);
                        }
                        if menu_item(ui, &pal, Icon::Refresh, tr("Refresh"), Some("F5")).on_hover_text(tr("Read the file again, in case it changed")).clicked() {
                            want_refresh = true;
                        }
                        menu_rule(ui, &pal);
                        if menu_item(ui, &pal, Icon::Search, tr("Find…"), Some("Ctrl+F")).clicked() {
                            want_find = true;
                        }
                        menu_rule(ui, &pal);
                        // Scrolling down or turning pages, always at hand
                        // (the bar's book button goes when space is short).
                        if menu_check(ui, &pal, Icon::Book, pal.txt_dim, tr("Book layout"), r.book).clicked() {
                            book_set = Some(!r.book);
                        }
                        if turnable {
                            if menu_item(ui, &pal, Icon::RotateLeft, tr("Rotate left"), Some("Shift+R")).clicked() {
                                rot_step = -1;
                            }
                            if menu_item(ui, &pal, Icon::RotateRight, tr("Rotate right"), Some("R")).clicked() {
                                rot_step = 1;
                            }
                        }
                        if !show_tones {
                            ui.horizontal(|ui| {
                                ui.add_space(10.0);
                                ui.label(egui::RichText::new(tr("Page colour")).color(pal.txt_dim));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add_space(6.0);
                                    if let Some(t) = tone_swatches(ui, &pal, cur_tone, true) {
                                        tone_set = Some(t);
                                    }
                                });
                            });
                            menu_rule(ui, &pal);
                        }
                        if menu_item(ui, &pal, Icon::Close, tr("Close"), Some("Ctrl+W")).clicked() {
                            want_close = true;
                        }
                    });
                    ui.separator();

                    // Edit: undo / redo highlight changes.
                    let dim = pal.txt_dim.gamma_multiply(0.5);
                    let undo_c = if r.undo.is_empty() { dim } else { pal.txt };
                    if icon::button(ui, Icon::Undo, 26.0, undo_c, pal.card_hov).on_hover_text(tip("Undo", "Ctrl+Z")).clicked() {
                        want_undo = true;
                    }
                    let redo_c = if r.redo.is_empty() { dim } else { pal.txt };
                    if icon::button(ui, Icon::Redo, 26.0, redo_c, pal.card_hov).on_hover_text(tip("Redo", "Ctrl+Shift+Z")).clicked() {
                        want_redo = true;
                    }
                    ui.separator();

                    let total = if r.page_count == 0 { "…".to_string() } else { r.page_count.to_string() };
                    ui.label(egui::RichText::new(trf!("Page {p} / {n}", p = r.current_page, n = total)).color(pal.txt_dim).size(12.0));
                    ui.separator();

                    // View: zoom out / level (with presets) / in, and fit
                    // modes; a flowing book has type sizes instead.
                    let active_bg = pal.accent.gamma_multiply(0.32);
                    let mut opt_w = 0.0;
                    if r.flow {
                        if aa_button(ui, &pal, false).on_hover_text(tip("Smaller text", "Ctrl+-")).clicked() {
                            zoom_step = -1;
                        }
                        if aa_button(ui, &pal, true).on_hover_text(tip("Bigger text", "Ctrl++")).clicked() {
                            zoom_step = 1;
                        }
                        let a = ui.cursor().min.x;
                        if icon::toggle(ui, Icon::Book, 26.0, pal.txt, active_bg, pal.card_hov, r.book)
                            .on_hover_text(tr("Book layout"))
                            .clicked()
                        {
                            book_set = Some(!r.book);
                        }
                        opt_w = ui.cursor().min.x - a;
                    } else {
                    if icon::button(ui, Icon::ZoomOut, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Zoom out", "Ctrl+-")).clicked() {
                        zoom_step = -1;
                    }
                    let pct = format!("{}%", (r.zoom * 100.0).round() as i32);
                    ui.menu_button(egui::RichText::new(pct).color(pal.txt_dim).size(12.0), |ui| {
                        for &z in ZOOM_PRESETS {
                            if ui.selectable_label((r.zoom - z).abs() < 0.005, format!("{}%", (z * 100.0) as i32)).clicked() {
                                zoom_set = Some(z);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.selectable_label(r.fit == Some(Fit::Width), tr("Fit width")).clicked() {
                            fit_set = Some(Fit::Width);
                            ui.close_menu();
                        }
                        if ui.selectable_label(r.fit == Some(Fit::Page), tr("Fit page")).clicked() {
                            fit_set = Some(Fit::Page);
                            ui.close_menu();
                        }
                        if !show_opt && ui.selectable_label(r.book, tr("Book layout")).clicked() {
                            book_set = Some(!r.book);
                            ui.close_menu();
                        }
                        // Turning the pages: here and in ⋮ (and R, Shift+R),
                        // off the bar, which has enough to hold.
                        if turnable {
                            ui.separator();
                            if ui.button(tr("Rotate left")).clicked() {
                                rot_step = -1;
                                ui.close_menu();
                            }
                            if ui.button(tr("Rotate right")).clicked() {
                                rot_step = 1;
                                ui.close_menu();
                            }
                        }
                    });
                    if icon::button(ui, Icon::ZoomIn, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Zoom in", "Ctrl++")).clicked() {
                        zoom_step = 1;
                    }
                    if show_opt {
                        let a = ui.cursor().min.x;
                        if icon::toggle(ui, Icon::FitWidth, 26.0, pal.txt, active_bg, pal.card_hov, r.fit == Some(Fit::Width))
                            .on_hover_text(tip("Fit width", "Ctrl+0"))
                            .clicked()
                        {
                            fit_set = Some(Fit::Width);
                        }
                        if icon::toggle(ui, Icon::FitPage, 26.0, pal.txt, active_bg, pal.card_hov, r.fit == Some(Fit::Page))
                            .on_hover_text(tr("Fit page"))
                            .clicked()
                        {
                            fit_set = Some(Fit::Page);
                        }
                        if icon::toggle(ui, Icon::Book, 26.0, pal.txt, active_bg, pal.card_hov, r.book)
                            .on_hover_text(tr("Book layout"))
                            .clicked()
                        {
                            book_set = Some(!r.book);
                        }
                        opt_w = ui.cursor().min.x - a;
                        wd.opt = opt_w;
                    }
                    }
                    ui.separator();

                    // ISOTYPE tool selector: one pictogram per pointer mode.
                    for (t, ic, tip) in [
                        (ReaderTool::Pan, Icon::Hand, tip("Move", "1")),
                        (ReaderTool::Select, Icon::Cursor, tip("Select", "2")),
                        (ReaderTool::Highlight, Icon::Marker, tip("Highlight", "3")),
                        (ReaderTool::Note, Icon::Note, tip("Note", "4")),
                        (ReaderTool::Text, Icon::Text, tip("Text box", "5")),
                    ] {
                        if icon::toggle(ui, ic, 26.0, pal.txt, active_bg, pal.card_hov, r.tool == t)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            r.tool = t;
                        }
                    }
                    wd.base = ui.cursor().min.x - x0 - opt_w;
                    // The tool's colours appear only once a tool needs them,
                    // rather than always occupying the toolbar.
                    if show_palette {
                        let a = ui.cursor().min.x;
                        tool_palette(ui, &pal, r, &mut do_copy, false);
                        wd.palette = ui.cursor().min.x - a;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let a = ui.cursor().max.x;
                        if show_tones {
                            // Page appearance: paper swatches.
                            if let Some(t) = tone_swatches(ui, &pal, cur_tone, true) {
                                tone_set = Some(t);
                            }
                            ui.separator();
                            wd.tones = a - ui.cursor().max.x;
                        }
                        let b = ui.cursor().max.x;
                        if icon::toggle(ui, Icon::Search, 26.0, pal.txt, active_bg, pal.card_hov, r.find.open)
                            .on_hover_text(tip("Find", "Ctrl+F"))
                            .clicked()
                        {
                            if r.find.open {
                                close_find(&self.worker, r);
                            } else {
                                want_find = true;
                            }
                        }
                        if icon::button(ui, Icon::Maximize, 26.0, pal.txt, pal.card_hov).on_hover_text(tip("Full screen", "F11")).clicked() {
                            want_full = Some(true);
                        }
                        wd.rest = b - ui.cursor().max.x;
                    });
                });
            });
        ctx.data_mut(|d| d.insert_temp(widths_id, wd));
        // The tool's colours, when the bar has no room for them.
        if palette_below {
            egui::TopBottomPanel::top(sid("reader-tb-palette"))
                .exact_height(36.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)))
                .show_animated(ctx, bars, |ui| {
                    ui.horizontal_centered(|ui| {
                        if let Some(r) = &mut self.reader {
                            tool_palette(ui, &pal, r, &mut do_copy, true);
                        }
                    });
                });
        }
        if self.full {
            self.ui_full_bar(ctx, now, &mut want_full, &mut toggle_outline, &mut book_set);
        }
        if escape && self.full && self.reader.as_ref().is_some_and(|r| !r.find.open && r.pending_delete.is_none() && r.selection.is_none()) {
            want_full = Some(false);
        }
        if let Some(on) = want_full {
            self.set_full(ctx, on);
        }
        } // desktop toolbar

        // ── Apply toolbar / keyboard actions ─────────────────────────────────
        if let Some(t) = tone_set {
            self.set_tone(t);
        }
        if let Some(on) = book_set {
            self.set_book(on);
        }
        if toggle_outline {
            self.show_outline = !self.show_outline;
        }
        if want_close {
            self.close_reader_view();
            return;
        }
        if want_refresh {
            self.refresh(ctx);
        }
        if want_sign {
            self.start_signing(ctx);
        }
        if self.reader.as_ref().is_some_and(|r| r.sign.is_some()) {
            self.ui_sign_bar(ctx);
        }
        if let Some(copy) = want_share {
            if let Some((id, path)) = self.reader.as_ref().map(|r| (r.pdf_id.clone(), r.path.clone())) {
                self.share_pdf(ctx, &id, &path, copy);
            }
        }
        if want_save_copy {
            self.save_document(ctx, true);
        } else if want_save {
            self.save_document(ctx, false);
        }
        if want_redo {
            self.redo(ctx);
        } else if want_undo {
            self.undo(ctx);
        }
        if do_copy || copy_key {
            let text = self.reader.as_ref().and_then(|r| r.selection.as_ref()).map(|s| s.text.clone()).filter(|t| !t.is_empty());
            if let Some(text) = text {
                ctx.copy_text(text);
                self.toast(ctx, tr("Copied"));
            }
        }
        // A flowing book: zoom keys and buttons change the type size.
        if self.reader.as_ref().is_some_and(|r| r.flow) {
            let step = zoom_step + zoom_in_key as i32 - zoom_out_key as i32;
            if step != 0 {
                self.step_type_size(step.signum());
            }
            zoom_step = 0;
            zoom_set = None;
            fit_set = None;
        }
        let flow = self.reader.as_ref().is_some_and(|r| r.flow);
        if let Some(r) = &mut self.reader {
            if zoom_in_key && !flow {
                zoom_step = 1;
            }
            if zoom_out_key && !flow {
                zoom_step = -1;
            }
            if fit_key && !flow {
                fit_set = Some(Fit::Width);
            }
            if zoom_step != 0 {
                zoom_set = Some(step_zoom(r.glide.map_or(r.zoom, |g| g.to), zoom_step));
            }
            if let Some(z) = zoom_set {
                r.fit = None;
                r.pending_zoom = Some(z);
            }
            if let Some(f) = fit_set {
                r.fit = Some(f);
                // Where to is worked out with the pages, from the view.
                glide_to(r, r.zoom, Vec2::ZERO, GLIDE_STEP, now);
                r.glide.as_mut().expect("just set").fit = true;
            }
            if rot_step != 0 {
                r.rotate(rot_step);
            }
            if want_find {
                r.find.open = true;
                r.find.focus = true;
            }
            if r.find.open && !r.find.hits.is_empty() && (find_next_key || find_prev_key) {
                find_step(r, if find_prev_key { -1 } else { 1 });
            }
            if escape {
                if r.find.open {
                    close_find(&self.worker, r);
                } else if r.pending_delete.is_some() {
                    r.pending_delete = None;
                } else {
                    r.selection = None;
                }
            }
        }

        // Number keys switch tools — but not while a text field (the page jump
        // box) is focused, where they are ordinary input.
        if !typing {
            let (t1, t2, t3, t4, t5) = ctx.input(|i| (
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::Num2),
                i.key_pressed(egui::Key::Num3),
                i.key_pressed(egui::Key::Num4),
                i.key_pressed(egui::Key::Num5),
            ));
            if let Some(r) = &mut self.reader {
                if t1 { r.tool = ReaderTool::Pan; }
                if t2 { r.tool = ReaderTool::Select; }
                if t3 { r.tool = ReaderTool::Highlight; }
                if t4 { r.tool = ReaderTool::Note; }
                if t5 { r.tool = ReaderTool::Text; }
            }
        }

        // ── Find bar ─────────────────────────────────────────────────────────
        if self.reader.as_ref().is_some_and(|r| r.find.open) {
            egui::TopBottomPanel::top(sid("find-bar"))
                .exact_height(36.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)).stroke(Stroke::new(1.0_f32, pal.border)))
                .show(ctx, |ui| {
                    let Some(r) = &mut self.reader else { return };
                    ui.horizontal_centered(|ui| {
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Search, sr, pal.txt_dim);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut r.find.query)
                                .id(sid("find-input"))
                                .desired_width(260.0)
                                .hint_text(egui::RichText::new(tr("Find in document")).color(pal.txt_dim.gamma_multiply(0.55))),
                        );
                        if std::mem::take(&mut r.find.focus) {
                            resp.request_focus();
                        }
                        if resp.changed() {
                            r.find.edited_at = now;
                        }
                        // Enter: search for new text, otherwise go to the next
                        // match (Shift+Enter: previous). Focus stays in the box.
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if r.find.query != r.find.sent {
                                start_search(&self.worker, r);
                            } else if !r.find.hits.is_empty() {
                                find_step(r, if ui.input(|i| i.modifiers.shift) { -1 } else { 1 });
                            }
                            resp.request_focus();
                        }
                        // Search as you type, once typing pauses.
                        if r.find.query != r.find.sent {
                            let wait = 0.35 - (now - r.find.edited_at);
                            if wait <= 0.0 {
                                start_search(&self.worker, r);
                            } else {
                                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
                            }
                        }

                        let status = if r.find.sent.trim().is_empty() {
                            String::new()
                        } else if r.find.hits.is_empty() {
                            if r.find.done { tr("No matches").to_string() } else { tr("Searching…").to_string() }
                        } else {
                            let more = if r.find.done { "" } else { "+" };
                            match r.find.current {
                                Some(c) => trf!("{c} of {n}", c = c + 1, n = format!("{}{more}", r.find.hits.len())),
                                None if r.find.hits.len() == 1 && r.find.done => tr("1 match").to_string(),
                                None => trf!("{n} matches", n = format!("{}{more}", r.find.hits.len())),
                            }
                        };
                        ui.label(egui::RichText::new(status).color(pal.txt_dim).size(12.0));
                        let nav_c = if r.find.hits.is_empty() { pal.txt_dim.gamma_multiply(0.5) } else { pal.txt };
                        if icon::button(ui, Icon::ChevronUp, 24.0, nav_c, pal.card_hov).on_hover_text(tip("Previous", "Shift+Enter")).clicked()
                            && !r.find.hits.is_empty()
                        {
                            find_step(r, -1);
                        }
                        if icon::button(ui, Icon::Chevron, 24.0, nav_c, pal.card_hov).on_hover_text(tip("Next", "Enter")).clicked()
                            && !r.find.hits.is_empty()
                        {
                            find_step(r, 1);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon::button(ui, Icon::Close, 22.0, pal.txt_dim, pal.card_hov).on_hover_text(tip("Close", "Esc")).clicked() {
                                close_find(&self.worker, r);
                            }
                        });
                    });
                });
        }

        // Okular-style contents panel: jump-to-page + table of contents. On a
        // phone it is a sheet over the page instead.
        if self.mobile {
            self.ui_mobile_sheet(ctx);
        } else if self.show_outline {
            let side = egui::SidePanel::left(sid("outline"))
                .default_width(240.0)
                .width_range(170.0..=440.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(10)))
                .show(ctx, |ui| self.ui_outline(ui));
            // The same soft edge as the library's sidebar.
            let r = side.response.rect;
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("outline-shadow")));
            for (k, a) in [(1.0_f32, 26u8), (3.0, 14), (6.0, 6)] {
                painter.rect_filled(Rect::from_min_max(Pos2::new(r.right(), r.top()), Pos2::new(r.right() + k, r.bottom())), CornerRadius::ZERO, Color32::from_black_alpha(a));
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.page_bg))
            .show(ctx, |ui| {
                self.ui_pages(ui, ctx);
            });
    }

    fn ui_outline(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let tone = self.page_tone();
        let Some(r) = self.reader.as_mut() else { return };

        // Jump-to-page box.
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Page")).color(pal.txt_dim).size(12.0));
            let resp = ui.add(egui::TextEdit::singleline(&mut r.jump_input).desired_width(48.0).hint_text(egui::RichText::new("#").color(pal.txt_dim.gamma_multiply(0.55))));
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let go = icon::button(ui, Icon::ChevronRight, 22.0, pal.txt, pal.card_hov).clicked();
            if (enter || go) && r.page_count > 0 {
                if let Ok(n) = r.jump_input.trim().parse::<u32>() {
                    r.scroll_to = Some((n.clamp(1, r.page_count), 0.0));
                }
            }
            ui.label(egui::RichText::new(format!("/ {}", if r.page_count == 0 { "…".into() } else { r.page_count.to_string() })).color(pal.txt_dim).size(11.0));
        });
        ui.add_space(8.0);

        // Segmented tab bar: Contents · Pages · Highlights.
        let n_hl = self.data.highlights.get(&r.pdf_id).map_or(0, |v| v.len());
        ui.horizontal(|ui| {
            // Exactly fill the row: three tabs plus two gaps. Overshooting
            // would make the resizable panel grow a little every frame.
            // Side by side, so the hairline under them runs unbroken.
            ui.spacing_mut().item_spacing.x = 0.0;
            let gap = 0.0;
            let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
            for (tab, ic, tip) in [
                (SideTab::Contents, Icon::Contents, tr("Contents").to_string()),
                (SideTab::Pages, Icon::Grid, tr("Pages").to_string()),
                (SideTab::Highlights, Icon::Marker, trf!("Notes and highlights ({n})", n = n_hl)),
            ] {
                let active = self.side_tab == tab;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
                // Icon tabs over a hairline; the chosen one is ruled in the
                // accent, drawn out from the middle. Changes ease.
                let on = ui.ctx().animate_bool_with_time(resp.id.with("on"), active, motion(0.16));
                let hov = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), motion(0.1));
                let p = ui.painter();
                if hov > 0.01 && on < 0.99 {
                    p.rect_filled(rect.shrink2(Vec2::new(2.0, 1.0)), CornerRadius::same(4), pal.card_hov.gamma_multiply(hov * (1.0 - on)));
                }
                p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0_f32, pal.border));
                if on > 0.01 {
                    let rule = Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 1.0), Vec2::new((rect.width() - 6.0) * on, 2.0));
                    p.rect_filled(rule, CornerRadius::ZERO, pal.accent);
                }
                icon::draw(p, ic, Rect::from_center_size(rect.center(), Vec2::splat(18.0)), tabs::lerp_color(pal.txt_dim, pal.accent, on));
                if resp.on_hover_text(tip).clicked() {
                    self.side_tab = tab;
                    r.thumb_follow = 0; // scroll the page list to the current page
                }
            }
        });
        ui.add_space(8.0);
        match self.side_tab {
            SideTab::Contents => {}
            SideTab::Pages => {
                let reqs = side_pages(ui, &pal, r, tone);
                for q in reqs {
                    self.worker.send(q);
                }
                return;
            }
            SideTab::Highlights => {
                let hls = self.data.highlights.get(&r.pdf_id).cloned().unwrap_or_default();
                let (edit, note) = side_highlights(ui, &pal, r, &hls);
                match edit {
                    // Deleting asks first.
                    Some(Edit::Remove(h)) => self.confirm = Some(Confirm::DeleteHighlight(h)),
                    Some(e) => self.edit(e),
                    None => {}
                }
                if let Some(h) = note.and_then(|id| hls.into_iter().find(|h| h.id == id)) {
                    self.start_note(h, false);
                }
                return;
            }
        }

        if r.outline.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                icon::draw(ui.painter(), Icon::Contents, ir, pal.txt_dim.gamma_multiply(0.6));
                ui.add_space(6.0);
                ui.label(egui::RichText::new(tr("No contents")).color(pal.txt_dim).size(12.0));
                ui.add_space(2.0);
                ui.label(egui::RichText::new(tr("Try the Pages tab")).color(pal.txt_dim.gamma_multiply(0.75)).size(11.0));
            });
            return;
        }
        // Header, with "expand all" and "collapse all" when there is
        // anything to fold.
        let branches = outline_branches(&r.outline);
        let bs = if self.mobile { 40.0 } else { 22.0 };
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icon::draw(ui.painter(), Icon::Contents, ir, pal.txt_dim);
            ui.label(egui::RichText::new(tr("CONTENTS")).color(pal.txt_dim).size(10.0).strong());
            if !branches.is_empty() {
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), bs), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let all_open = r.collapsed.is_empty();
                    let all_shut = branches.iter().all(|i| r.collapsed.contains(i));
                    let c = |off: bool| if off { pal.txt_dim.gamma_multiply(0.45) } else { pal.txt_dim };
                    if icon::button(ui, Icon::CollapseAll, bs, c(all_shut), pal.card_hov).on_hover_text(tr("Collapse all")).clicked() {
                        r.collapsed = branches.clone();
                    }
                    if icon::button(ui, Icon::ExpandAll, bs, c(all_open), pal.card_hov).on_hover_text(tr("Expand all")).clicked() {
                        r.collapsed.clear();
                    }
                });
            }
        });
        ui.add_space(4.0);

        // Which entry are we currently reading? The deepest item whose page is
        // at or before the current page.
        let cur_page = r.current_page;
        let active = r
            .outline
            .iter()
            .enumerate()
            .filter(|(_, it)| it.page.map(|p| p + 1 <= cur_page).unwrap_or(false))
            .map(|(i, _)| i)
            .last();

        let mut jump: Option<u32> = None;
        let mut toggle: Option<usize> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            // Finger-sized rows on a phone.
            let (row_h, row_font) = if platform::is_mobile() { (40.0, 14.5) } else { (22.0, 12.0) };
            // While collapsed, hide every deeper item until the level returns.
            let mut hide_below: Option<u32> = None;
            for (idx, it) in r.outline.iter().enumerate() {
                if let Some(l) = hide_below {
                    if it.level > l {
                        continue;
                    }
                    hide_below = None;
                }
                // A subtle, pale separator before each top-level chapter.
                if it.level == 0 && idx != 0 {
                    ui.add_space(3.0);
                    let (sr, _) = ui.allocate_exact_size(Vec2::new(avail, 1.0), Sense::hover());
                    ui.painter().hline(sr.x_range(), sr.center().y, Stroke::new(1.0_f32, pal.border.gamma_multiply(0.45)));
                    ui.add_space(3.0);
                }
                let has_children = r.outline.get(idx + 1).map(|n| n.level > it.level).unwrap_or(false);
                let collapsed = r.collapsed.contains(&idx);
                // A row out of view only takes its space. Laying out every
                // title of a long contents (and its dotted leader) each frame
                // made scrolling a big book cost a whole core.
                let size = Vec2::new(avail, row_h);
                if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, size)) {
                    ui.allocate_space(size);
                    if collapsed {
                        hide_below = Some(it.level);
                    }
                    continue;
                }
                let is_active = active == Some(idx);
                let clickable = it.page.is_some();
                let sense = if clickable || has_children { Sense::click() } else { Sense::hover() };
                let (rect, resp) = ui.allocate_exact_size(size, sense);
                let hovered = resp.hovered();
                // Eased: hover, and the section being read (its mark grows
                // as reading reaches it).
                let row_id = sid(("outline-row", idx));
                let hov = ui.ctx().animate_bool_with_time(row_id.with("hov"), hovered && (clickable || has_children), motion(0.1));
                let on = ui.ctx().animate_bool_with_time(row_id.with("on"), is_active, motion(0.22));
                if on > 0.01 {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.accent.gamma_multiply(0.16 * on));
                    let mark = Rect::from_center_size(Pos2::new(rect.left() + 1.25, rect.center().y), Vec2::new(2.5, rect.height() * on));
                    ui.painter().rect_filled(mark, CornerRadius::same(1), pal.accent);
                }
                if hov > 0.01 && on < 0.99 {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.card_hov.gamma_multiply(0.7 * hov * (1.0 - on)));
                }
                // Only the row under the pointer sets the cursor: every row
                // setting it (arrow when not hovered) left the last row's.
                if hovered && (clickable || has_children) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                // Sections already read step back a little.
                let read = active.is_some_and(|a| idx < a);
                let base = if is_active { pal.accent } else if clickable { pal.txt } else { pal.txt_dim };
                let color = if is_active || hovered { base } else { base.gamma_multiply(if read { 0.6 } else { 0.82 }) };
                // A fine guide down each level, as in a printed contents page.
                if it.level > 0 {
                    let gx = rect.left() + 8.0 + (it.level - 1) as f32 * 12.0 + 6.0;
                    let guide = if is_active { pal.accent.gamma_multiply(0.6) } else { pal.border.gamma_multiply(0.9) };
                    ui.painter().vline(gx, rect.y_range(), Stroke::new(1.0_f32, guide));
                }
                let indent = 8.0 + it.level as f32 * 12.0;
                // Collapse chevron for entries that have sub-entries; it turns
                // as they open and close.
                let mut text_x = rect.left() + indent;
                let chev_rect = Rect::from_center_size(Pos2::new(rect.left() + indent + 6.0, rect.center().y), Vec2::splat(14.0));
                if has_children {
                    let open = ui.ctx().animate_bool_with_time(row_id.with("open"), !collapsed, motion(0.16));
                    icon::draw_turned(&ui.painter().with_clip_rect(rect), Icon::ChevronRight, chev_rect, color.gamma_multiply(0.9), open * std::f32::consts::FRAC_PI_2);
                    text_x = chev_rect.right() + 3.0;
                }
                // Titles lean in a touch under the pointer; chapters (the top
                // level) read a little stronger than their sections.
                text_x += 1.5 * hov;
                let font = egui::FontId::proportional(if it.level == 0 { row_font + 0.5 } else { row_font });
                // The page number on the right, joined to the title by a
                // dotted leader.
                let painter = ui.painter().with_clip_rect(rect);
                let num = it.page.map(|pg| painter.layout_no_wrap((pg + 1).to_string(), egui::FontId::proportional(row_font - 1.5), if is_active { pal.accent } else { pal.txt_dim.gamma_multiply(if read { 0.6 } else { 0.85 }) }));
                let num_w = num.as_ref().map_or(0.0, |g| g.size().x + 12.0);
                let title = fit_text(&painter, &it.title, &font, rect.right() - text_x - 6.0 - num_w);
                let shortened = title != one_line(&it.title);
                let tg = painter.layout_no_wrap(title, font, color);
                let title_end = text_x + tg.size().x;
                painter.galley(Pos2::new(text_x, rect.center().y - tg.size().y / 2.0), tg, color);
                if let Some(g) = num {
                    let nx = rect.right() - 6.0 - g.size().x;
                    let base_y = rect.center().y + g.size().y * 0.28;
                    let (from, to) = (title_end + 6.0, nx - 5.0);
                    if to - from > 8.0 {
                        let dots = if is_active { pal.accent.gamma_multiply(0.5) } else { pal.txt_dim.gamma_multiply(0.35) };
                        painter.extend(egui::Shape::dotted_line(&[Pos2::new(from, base_y), Pos2::new(to, base_y)], dots, 4.0, 0.6));
                    }
                    painter.galley(Pos2::new(nx, rect.center().y - g.size().y / 2.0), g, pal.txt_dim);
                }
                let resp = if shortened { resp.on_hover_text(one_line(&it.title)) } else { resp };
                if resp.clicked() {
                    let on_chev = has_children
                        && resp.interact_pointer_pos().map(|p| chev_rect.expand(4.0).contains(p)).unwrap_or(false);
                    if on_chev {
                        toggle = Some(idx);
                    } else if let Some(p) = it.page {
                        jump = Some(p + 1); // outline pages are 0-based
                    }
                }
                if collapsed {
                    hide_below = Some(it.level);
                }
            }
        });
        if let Some(idx) = toggle {
            if !r.collapsed.remove(&idx) {
                r.collapsed.insert(idx);
            }
        }
        if let Some(p) = jump {
            r.scroll_to = Some((p.clamp(1, r.page_count.max(1)), 0.0));
        }
    }

    /// An EPUB flows to fill the view: when the view or the type size
    /// changes, it is laid out again, once the window has stopped changing
    /// size, and the reader comes back to the same words.
    fn follow_flow(&mut self, ctx: &egui::Context, viewport: Rect, now: f64) {
        let Some(r) = self.reader.as_ref().filter(|r| r.flow) else { return };
        let v = viewport.size();
        // Two pages side by side in the book layout, when there's room.
        let two = r.book && v.x >= v.y * 1.2 && v.x >= 900.0;
        let margins = [1.0, 0.55, 1.5][self.data.epub_margins.min(2) as usize];
        let want = crate::epub::Geom::flowing((v.x, v.y), self.type_size(), two, self.mobile, margins);
        if self.flow_sent == Some(want) {
            self.flow_wait = None;
            return;
        }
        // A window being resized is waited for; a new type size or margin
        // (the view is the same) is laid out almost at once.
        let wait = if self.flow_view == Some(v) { 0.06 } else { 0.25 };
        let settled = matches!(self.flow_wait, Some((g, t)) if g == want && now - t >= wait);
        if !(settled || self.flow_sent.is_none() || r.page_count == 0) {
            if self.flow_wait.map(|(g, _)| g) != Some(want) {
                self.flow_wait = Some((want, now));
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait + 0.01));
            return;
        }
        // The words now at the top, or those a jump is about to show.
        let page = r.scroll_to.map_or(r.current_page, |(p, _)| p).max(1);
        let anchor = r.anchors.get(page as usize - 1).copied();
        self.worker.send(Req::Flow(Some(want)));
        self.flow_sent = Some(want);
        self.flow_view = Some(v);
        self.flow_wait = None;
        if let (Some(r), Some(a)) = (self.reader.as_mut(), anchor) {
            r.flow_anchor = Some(a);
        }
    }

    /// The EPUB type size (1 is normal).
    fn type_size(&self) -> f32 {
        if self.data.epub_size > 0.0 { self.data.epub_size } else { 1.0 }
    }

    /// Make an EPUB's type a step bigger (1) or smaller (-1).
    fn step_type_size(&mut self, step: i32) {
        let cur = self.type_size();
        let i = TYPE_SIZES.iter().position(|s| (s - cur).abs() < 0.01).unwrap_or(2) as i32;
        let j = (i + step).clamp(0, TYPE_SIZES.len() as i32 - 1) as usize;
        if TYPE_SIZES[j] != cur {
            self.data.epub_size = TYPE_SIZES[j];
            self.save();
        }
    }

    /// Ctrl/⌘ + scroll (or trackpad pinch) zoom, anchored under the cursor.
    /// Returns a forced vertical scroll offset for this frame that keeps the
    /// point under the pointer visually fixed, or `None` if nothing zoomed.
    fn apply_scroll_zoom(&mut self, ctx: &egui::Context, viewport: Rect, now: f64) -> Option<f32> {
        // A pinch zooms about the point between the fingers (the pointer
        // follows only the first of them), and the page follows the fingers
        // as they move together, so what was under them stays under them.
        let (zoom_delta, hover, pan, touch) = ctx.input(|i| match i.multi_touch() {
            Some(m) => (i.zoom_delta(), Some(m.center_pos), m.translation_delta, true),
            None => (i.zoom_delta(), i.pointer.hover_pos(), Vec2::ZERO, false),
        });
        // A pinch on a trackpad, as opposed to Ctrl and the wheel.
        let pinch = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Zoom(_))));
        #[cfg(target_os = "linux")]
        let pinch = pinch || self.pinch_factor != 1.0;
        // On Linux, egui's zoom_delta is always 1.0 for a trackpad pinch (winit
        // never delivers the gesture), so fold in the factor our libinput reader
        // captured. On other platforms this is a no-op (field absent).
        #[cfg(target_os = "linux")]
        let zoom_delta = zoom_delta * self.pinch_factor;
        // Small threshold — a single libinput pinch step is only ~1e-4, and each
        // is applied once (the factor is reset every frame), so anything the
        // reader forwards must clear this or the zoom stalls.
        let zooms = (zoom_delta - 1.0).abs() >= 5e-5;
        if !zooms && pan == Vec2::ZERO {
            return None;
        }
        let hover = hover?;
        // A flowing book has no zoom: its type size changes instead.
        if self.reader.as_ref().is_some_and(|r| r.flow) {
            return None;
        }
        // Not through a window in front (settings, a menu, a dialog).
        if ctx.layer_id_at(hover).is_some_and(|l| l.order != egui::Order::Background) {
            return None;
        }
        if zooms && !touch {
            // A scroll still gliding would drag the page off the spot.
            self.kinetic.stop();
        }
        let r = self.reader.as_mut()?;
        if r.page_count == 0 {
            return None;
        }
        // The spot under the fingers last frame (they moved by `pan`).
        let from = hover - pan;
        let anchor = (from.y - viewport.top()).max(0.0);
        let anchor_x = (from.x - viewport.left()).clamp(0.0, viewport.width());
        let zoomed = if zooms {
            r.fit = None; // a manual zoom ends fit-to-window
            if !touch {
                // Wheel notches and pinch updates come unevenly: glide after
                // them. (Fingers on the screen are followed exactly, below.)
                let from = r.glide.map_or(r.zoom, |g| g.to);
                glide_to(r, from * zoom_delta, Vec2::new(anchor_x, anchor), if pinch { GLIDE_PINCH } else { GLIDE_WHEEL }, now);
                return None;
            }
            r.glide = None;
            zoom_to(r, r.zoom * zoom_delta, anchor, anchor_x, viewport.width(), now)
        } else {
            None
        };
        if r.book {
            if r.book_zoom.is_none() {
                r.book_zoom = Some((r.zoom, Vec2::new(anchor_x, anchor)));
            }
            r.book_pan += pan;
            return zoomed;
        }
        // Scrolled pages: carry the spot from where the fingers were to
        // where they are.
        if pan == Vec2::ZERO {
            return zoomed;
        }
        let x = r.force_x.unwrap_or(r.scroll_x);
        r.force_x = Some((x - pan.x).max(0.0));
        Some((zoomed.unwrap_or(r.scroll_offset) - pan.y).max(0.0))
    }

    fn ui_pages(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pal = self.pal;
        let ppp = ctx.pixels_per_point();
        let now = ctx.input(|i| i.time);
        // Largest bitmap the GPU accepts (capped: beyond this, memory dominates).
        let max_side = (ctx.input(|i| i.max_texture_side) as f32).min(8192.0);
        let viewport = ui.max_rect();
        let viewport_top = viewport.top();
        // The "current page" is the one crossing this reading line (a little below
        // the very top), so a thin sliver of the previous page is not counted.
        let ref_line = viewport_top + viewport.height() * 0.15;
        let nav = if ctx.wants_keyboard_input() { Nav::default() } else { read_nav(ctx, viewport.height()) };

        // Ctrl/⌘ + scroll (or trackpad pinch) zooms, anchored under the cursor —
        // must run before we snapshot `zoom`, and it may force a scroll offset.
        let mut forced_offset = self.apply_scroll_zoom(ctx, viewport, now);
        self.follow_flow(ctx, viewport, now);

        let mobile = self.mobile;
        let full = self.full;
        let (touch, peek) = (self.touch, self.peek);
        let page_tone = self.page_tone();
        // Phone: a drag scrolls along one axis only (see `free_pan`).
        let lock_pan = mobile && !self.data.free_pan;
        let no_trim = self.data.no_trim;
        let Some(reader) = self.reader.as_mut() else { return };
        // A phone's book layout trims the white margins off fixed pages (a
        // flowing book is laid out to fit already).
        reader.trim = mobile && reader.book && !reader.flow && !no_trim;
        // Pages drawn in another tone (the app's colours changed, or a book
        // took or left them) are drawn again.
        if reader.tone_shown != page_tone {
            reader.tone_shown = page_tone;
            for slot in &mut reader.pages {
                slot.texture = None;
                slot.rendered_scale = -1.0;
                slot.requested_scale = -1.0;
            }
            reader.thumbs.clear();
            reader.thumbs_requested.clear();
        }
        // The window (or a panel beside the pages) changed size this frame.
        let resized = (reader.viewport - viewport.size()).length() > 0.5;
        reader.viewport = viewport.size();
        // A flowing book's pages are made the size of the view.
        if reader.flow {
            reader.fit = Some(Fit::Page);
        }
        if let Some(off) = reader.set_offset.take() {
            forced_offset = Some(off.max(0.0));
        }
        // When the view's top edge moves (bars sliding in or out, the find
        // bar), shift the scroll the same amount so the text stays put.
        if mobile {
            if let Some(prev) = reader.view_top {
                let d = viewport_top - prev;
                if d.abs() > 0.1 && forced_offset.is_none() {
                    forced_offset = Some((reader.scroll_offset + d).max(0.0));
                }
            }
            reader.view_top = Some(viewport_top);
        }

        if let Some(err) = &reader.open_failed {
            ui.centered_and_justified(|ui| {
                ui.colored_label(Color32::from_rgb(0xd9, 0x65, 0x65), format!("{}\n{err}", tr("Can't open this document")));
            });
            return;
        }
        if reader.page_count == 0 {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new(tr("Opening…")).color(pal.txt_dim).size(14.0));
            });
            // No repaint loop while waiting: the worker wakes the UI when the
            // document is open, and redrawing meanwhile only took CPU from it.
            return;
        }

        // Explicit zoom (toolbar / keyboard), anchored at the viewport centre.
        if let Some(z) = reader.pending_zoom.take() {
            glide_to(reader, z, viewport.size() * 0.5, GLIDE_STEP, now);
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        if reader.glide.is_some_and(|g| !g.fit) {
            if let Some(off) = glide_step(reader, viewport.width(), dt, now) {
                forced_offset = Some(off);
            }
        }
        // A phone's book layout fits the whole page to the screen and holds
        // it there: it zooms in, never out past the fit, and a pinch back
        // to the fit (or past it) settles on the fit again.
        if mobile && reader.book && reader.fit != Some(Fit::Page) && reader.glide.is_none() {
            if let Some(z) = fit_zoom(reader, Fit::Page, viewport.size()) {
                let (pinching, dt) = ctx.input(|i| (i.multi_touch().is_some(), i.stable_dt.min(0.1)));
                if reader.zoom < z * 1.0005 {
                    reader.fit = Some(Fit::Page);
                } else if !pinching && reader.zoom < z * 1.04 {
                    // Let go just past the fit: glide onto it, at the same
                    // pace whatever the screen's refresh rate.
                    let to = z + (reader.zoom - z) * (-dt * 14.0).exp();
                    if let Some(off) = zoom_to(reader, to.max(z), viewport.height() * 0.5, viewport.width() * 0.5, viewport.width(), now) {
                        forced_offset = Some(off);
                    }
                    ctx.request_repaint();
                }
            }
        }
        // Fit modes follow the window: re-fit whenever the viewport changes.
        if let Some(fit) = reader.fit {
            if let Some(z) = fit_zoom(reader, fit, viewport.size()) {
                if let Some(g) = reader.glide.as_mut().filter(|g| g.fit) {
                    g.to = z;
                    g.at = Vec2::new(viewport.width() * 0.5, 0.0);
                    if let Some(off) = glide_step(reader, viewport.width(), dt, now) {
                        forced_offset = Some(off);
                    }
                } else if (z - reader.zoom).abs() > 0.002 {
                    if let Some(off) = zoom_to(reader, z, 0.0, viewport.width() * 0.5, viewport.width(), now) {
                        forced_offset = Some(off);
                        if resized {
                            reader.zoom_changed_at += RESIZE_DELAY - RERENDER_DELAY;
                        }
                    }
                }
            }
        }
        if reader.glide.is_some() {
            ctx.request_repaint();
        }
        // Keyboard page navigation becomes a jump target.
        if let Some(g) = nav.goto.filter(|g| !(reader.book && matches!(g, Goto::Prev | Goto::Next))) {
            let n = reader.page_count;
            let target = match g {
                Goto::First => 1,
                Goto::Last => n,
                Goto::Prev => reader.current_page.saturating_sub(1).max(1),
                Goto::Next => (reader.current_page + 1).min(n),
            };
            reader.scroll_to = Some((target, 0.0));
        }

        let zoom = reader.zoom;
        let tool = reader.tool;
        let path = reader.path.clone();
        let pdf_id = reader.pdf_id.clone();
        let hl_color = reader.hl_color.clone();
        let (text_color, text_size, text_style) = (reader.text_color.clone(), reader.text_size, reader.text_style);
        let default_size = reader.default_size;
        let page_count = reader.page_count;
        let mut highlights = self.data.highlights.get(&pdf_id).cloned().unwrap_or_default();
        if reader.flow {
            highlights = flow_marks(reader, highlights);
        }
        // A note being placed shows on the page while it is written; a text
        // box shows as it's being written and styled.
        if let Some(n) = self.note_edit.as_ref().filter(|n| n.pdf_id == pdf_id) {
            if n.mark.kind == MarkKind::Text {
                let (w_pts, h_pts) = reader.pages.get(n.mark.page.saturating_sub(1) as usize).and_then(|s| s.size_pts).unwrap_or(reader.default_size);
                let mut live = PdfHighlight { color: n.color.clone(), note: n.text.trim_end().to_string(), size: n.size, style: n.style, ..n.mark.clone() };
                textbox::fit(ctx, &mut live, w_pts, h_pts);
                highlights.retain(|h| h.id != live.id);
                highlights.push(live);
            } else if n.is_new {
                highlights.push(PdfHighlight { color: n.color.clone(), ..n.mark.clone() });
            }
        }
        let signature = self.data.signature.clone();
        let tone = page_tone;
        let flat = reader.flow && self.data.epub_app_paper;
        let [pr, pg, pb] = tone.paper();
        let paper = Color32::from_rgb(pr, pg, pb);
        // Hold re-renders until the zoom has stopped changing.
        let since_zoom = now - reader.zoom_changed_at;
        let zoom_settled = since_zoom >= RERENDER_DELAY;
        let mut f = PageFrame {
            pal,
            ppp,
            max_side,
            zoom,
            goal_zoom: reader.glide.map_or(zoom, |g| g.to),
            tool,
            path: &path,
            hl_color: &hl_color,
            text_style: (&text_color, text_size, text_style),
            highlights: &highlights,
            tone,
            paper,
            page_shadow: !flat && !(reader.flow && reader.book),
            sheet_shadow: !flat,
            default_size,
            zoom_settled,
            since_zoom,
            mobile,
            clip: viewport,
            prefetch_zone: viewport,
            keep_zone: viewport,
            turn_zones: None,
            wake_in: None,
            new_selection: None,
            edits: Vec::new(),
            start_confirm: None, // clicked a highlight → ask
            deselect: false,     // a plain click on empty text clears the selection
            requests: Vec::new(),
            follow_link: None,
            toggle_bars: false,
            taps_bars: mobile || full || (touch && reader.book),
            touch,
            peek,
            fingers: mobile || touch,
            drawn: Vec::new(),
            pressed_page: None,
            sel_drag: false,
            copied: false,
            turn: 0,
            signature: signature.as_ref(),
            sign_out: sign::SignOut::default(),
            open_note: None,
        };
        let mut top_visible_page = reader.current_page;
        let mut first_visible_set = false;
        let book = reader.book;

        // A pending jump (contents, page box, keyboard, find) wins over zoom
        // anchoring: sum the heights of the pages above the target.
        if book {
            // The book layout handles its own jumps.
        } else if let Some((target, y_pts)) = reader.scroll_to.take() {
            let n = (target.saturating_sub(1) as usize).min(reader.pages.len());
            let mut y = TOP_PAD as f64; // matches the top padding added before the first page
            for i in 0..n {
                y += reader.shown_size(i).1 as f64 * zoom as f64 + PAGE_GAP as f64;
            }
            let y = y as f32;
            // The spot is on the page as it is: upside down it's measured
            // from the bottom; on its side, the page's top will do.
            let y_pts = match reader.turn() {
                0 => y_pts,
                2 if y_pts > 0.0 => (reader.pages.get(n).and_then(|s| s.size_pts).unwrap_or(default_size).1 - y_pts).max(0.01),
                _ => 0.0,
            };
            // A spot inside the page lands a third of the way down the view.
            let off = if y_pts > 0.0 { y + y_pts * zoom - viewport.height() * 0.3 } else { y };
            forced_offset = Some(off.max(0.0));
            reader.current_page = target;
        }

        let (view_rect, progress, max_off) = if book {
            reader.force_x = None; // the book layout places spreads itself
            let view = book_view(ui, &mut f, reader, &nav, self.wheel_raw, forced_offset, viewport, now);
            top_visible_page = reader.current_page;
            let progress = if page_count > 1 { (reader.current_page - 1) as f32 / (page_count - 1) as f32 } else { 1.0 };
            (view, progress, 0.0)
        } else {
            // Phone, pages kept centred: the drag is followed here, along
            // one axis only, instead of by the scroll area.
            let selecting = reader.touch_sel.is_some();
            let lock = lock_pan && tool == ReaderTool::Pan && !selecting;
            if lock {
                lock_drag(ctx, ui.layer_id(), viewport, reader, &mut forced_offset);
            } else {
                reader.pan_axis = None;
                reader.pan_vel = Vec2::ZERO;
            }
            let mut area = egui::ScrollArea::both()
                // Its own place: the library's shelves must not move it.
                .id_salt(sid("reader-pages"))
                .auto_shrink([false, false])
                // In Pan mode a drag moves the page; otherwise drags select text.
                .drag_to_scroll(tool == ReaderTool::Pan && !lock && !selecting);
            if mobile || !self.data.no_lever {
                // A grabbable handle stands in for the scroll bar (below).
                area = area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            }
            // egui draws the pages at the offset asked for and only then keeps
            // it within the pages, so one past the end drew them past it for
            // a frame. A glide into the end did that every frame, by less
            // each time: the page shook at the bottom of the document. It
            // stops at the end instead.
            let end = held_max(reader);
            if let Some(off) = forced_offset {
                let off = match end {
                    Some(m) if off > m.y => {
                        reader.pan_vel.y = 0.0;
                        m.y
                    }
                    _ => off,
                };
                area = area.vertical_scroll_offset(off);
            }
            if let Some(x) = reader.force_x.take() {
                let x = match end {
                    Some(m) if x > m.x => {
                        reader.pan_vel.x = 0.0;
                        m.x
                    }
                    _ => x,
                };
                area = area.horizontal_scroll_offset(x);
            }
            // The page column is as wide as the widest page at this zoom, so a
            // zoomed-in page can be scrolled to both of its edges (centring it
            // in the view alone pushed its left part out of reach).
            let widest = largest_page(reader).map_or(0.0, |(w, _)| w * zoom);
            let area_out = area.show(ui, |ui| {
                if nav.delta != 0.0 {
                    // Animated, like a wheel scroll (positive delta moves content down).
                    ui.scroll_with_delta(Vec2::new(0.0, -nav.delta));
                }
                let clip = ui.clip_rect();
                // Pages within one screen of the viewport are rendered ahead of
                // time, so scrolling reveals finished pages instead of blanks.
                // Bitmaps further away than a screen and a half are released.
                f.clip = clip;
                f.prefetch_zone = clip.expand2(Vec2::new(0.0, clip.height()));
                f.keep_zone = clip.expand2(Vec2::new(0.0, clip.height() * 1.5));
                let col_w = ui.available_width().max(widest);
                let column_id = ui.id().with("page");
                ui.allocate_ui_with_layout(Vec2::new(col_w, ui.available_height()), egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.set_min_width(col_w);
                    // Zero egui's automatic item-spacing so the page column's
                    // layout advance is exactly `height*zoom + PAGE_GAP` per page —
                    // matching the jump-to-page and zoom-anchor math.
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Each page is put exactly where the math says. Laid out
                    // one after another, egui rounds every page's place a
                    // little, differently at each zoom; hundreds of pages in
                    // that adds up to several points, and a zoom shook.
                    let total = TOP_PAD as f64 + (0..page_count as usize).map(|i| reader.shown_size(i).1 as f64 * zoom as f64 + PAGE_GAP as f64).sum::<f64>();
                    let (column, _) = ui.allocate_exact_size(Vec2::new(col_w, total as f32), Sense::hover());
                    let mut y = TOP_PAD as f64;
                    for idx in 0..page_count {
                        let (w_pts, h_pts) = reader.shown_size(idx as usize);
                        let size = Vec2::new(w_pts * zoom, h_pts * zoom);
                        let rect = Rect::from_min_size(Pos2::new(column.center().x - size.x / 2.0, (column.top() as f64 + y) as f32), size);
                        y += h_pts as f64 * zoom as f64 + PAGE_GAP as f64;
                        // Current page = the first one reaching past the reading line.
                        if !first_visible_set && rect.bottom() > ref_line {
                            top_visible_page = idx + 1;
                            first_visible_set = true;
                        }
                        // Pages far away cost nothing (but the one whose text
                        // is selected, which a drag may have scrolled off).
                        if !f.keep_zone.intersects(rect) && reader.selection.as_ref().is_none_or(|s| s.page != idx + 1) {
                            reader.pages[idx as usize].drop_bitmap();
                            continue;
                        }
                        let resp = ui.interact(rect, column_id.with(idx), page_sense(tool));
                        draw_page(ui, &mut f, reader, idx, rect, resp);
                    }
                });
            });

            reader.scroll_max = Some((reader.zoom, (area_out.content_size - area_out.inner_rect.size()).max(Vec2::ZERO)));
            reader.scroll_offset = area_out.state.offset.y;
            reader.scroll_x = area_out.state.offset.x;
            let max_off = (area_out.content_size.y - area_out.inner_rect.height()).max(1.0);
            (area_out.inner_rect, (reader.scroll_offset / max_off).clamp(0.0, 1.0), max_off)
        };
        reader.release_text();
        touchsel::run(ui, &mut f, reader, view_rect, now);
        let PageFrame { wake_in, new_selection, mut edits, start_confirm, deselect, copied, requests, follow_link, toggle_bars, sign_out, mut open_note, .. } = f;

        // Reading progress: a hairline along the top of the page view, and a
        // floating "page / total" pill that appears while scrolling.
        let top = view_rect;
        // Painted in the page view's own layer (after the pages), so menus
        // and popups opening over the view cover it instead of the reverse.
        let fg = ui.painter().with_clip_rect(view_rect);
        if mobile || page_count < 2 {
            fg.rect_filled(
                Rect::from_min_size(top.left_top(), Vec2::new(top.width() * progress, 2.0)),
                CornerRadius::ZERO,
                pal.accent.gamma_multiply(0.85),
            );
        } else {
            // On a desktop the hairline also takes you places.
            progress_rail(ui, &fg, &pal, reader, view_rect, progress, page_count);
        }
        if (reader.scroll_offset - reader.last_offset).abs() > 0.5 {
            reader.last_scroll_at = now;
            reader.last_offset = reader.scroll_offset;
        }
        let since = now - reader.last_scroll_at;
        if since < 1.6 {
            let alpha = if since < 1.0 { 1.0 } else { (1.6 - since) as f32 / 0.6 };
            let text = format!("{} / {}", top_visible_page, page_count);
            let font = egui::FontId::proportional(13.0);
            let galley = fg.layout_no_wrap(text, font, pal.txt.gamma_multiply(alpha));
            let pill = Rect::from_center_size(
                Pos2::new(top.center().x, top.bottom() - 34.0),
                galley.size() + Vec2::new(26.0, 12.0),
            );
            fg.rect_filled(pill, CornerRadius::same(255), pal.panel.gamma_multiply(0.94 * alpha));
            fg.rect_stroke(pill, CornerRadius::same(255), Stroke::new(1.0_f32, pal.border.gamma_multiply(alpha)), egui::StrokeKind::Inside);
            fg.galley(pill.center() - galley.size() / 2.0, galley, pal.txt);
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        match follow_link {
            Some(LinkTarget::Page(p, y)) => {
                // Remember where we were, for "Back to page N".
                reader.link_back = Some(reader.current_page);
                reader.link_back_at = now;
                reader.scroll_to = Some(((p + 1).min(page_count.max(1)), y.unwrap_or(0.0)));
            }
            Some(LinkTarget::Url(u)) => platform::open_url(&u),
            None => {}
        }
        // After following a link: a way back to where you were reading. It
        // fades away after a while (hovering keeps it), and × dismisses it.
        const BACK_SECS: f64 = 10.0;
        const BACK_FADE: f64 = 0.8;
        if let Some(back) = reader.link_back {
            let label = trf!("Back to page {n}", n = back);
            let font = egui::FontId::proportional(14.0);
            let h = if mobile { 44.0 } else { 40.0 };
            let x_w = if mobile { 44.0 } else { 34.0 };
            let max_w = (view_rect.width() - 32.0 - 38.0 - x_w - 10.0).max(40.0);
            let galley = ui.painter().layout_no_wrap(label.clone(), font.clone(), pal.txt);
            let text_w = galley.size().x.min(max_w);
            let w = 38.0 + text_w + 12.0 + x_w;
            let pos = Pos2::new(view_rect.left() + 16.0, view_rect.bottom() - 16.0 - h);
            let r = Rect::from_min_size(pos, Vec2::new(w, h));
            let (main_r, x_r) = r.split_left_right_at_x(r.right() - x_w);
            let resp = ui.interact(main_r, egui::Id::new("link-back"), Sense::click());
            let x_resp = ui.interact(x_r, egui::Id::new("link-back-x"), Sense::click());
            let hovered = resp.hovered() || x_resp.hovered();
            if hovered {
                reader.link_back_at = now;
            }
            let left = BACK_SECS - (now - reader.link_back_at);
            let a = (left / BACK_FADE).clamp(0.0, 1.0) as f32;
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("link-back-paint")));
            let radius = CornerRadius::same((h / 2.0) as u8);
            p.rect_filled(r.translate(Vec2::new(0.0, 2.0)), radius, Color32::from_black_alpha((60.0 * a) as u8));
            p.rect_filled(r, radius, if resp.hovered() { pal.card_hov } else { pal.panel }.gamma_multiply(a));
            p.rect_stroke(r, radius, Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.6 * a)), egui::StrokeKind::Inside);
            icon::draw(&p, Icon::Back, Rect::from_center_size(Pos2::new(r.left() + 22.0, r.center().y), Vec2::splat(18.0)), pal.accent.gamma_multiply(a));
            let shown = fit_text(&p, &label, &font, text_w + 0.5);
            p.text(Pos2::new(r.left() + 38.0, r.center().y), egui::Align2::LEFT_CENTER, shown, font, pal.txt.gamma_multiply(a));
            // The ×: a hairline apart, quieter than the rest.
            let sep_x = x_r.left();
            p.line_segment([Pos2::new(sep_x, r.top() + 11.0), Pos2::new(sep_x, r.bottom() - 11.0)], Stroke::new(1.0_f32, pal.border.gamma_multiply(a)));
            let x_c = if x_resp.hovered() { pal.txt } else { pal.txt_dim };
            icon::draw(&p, Icon::Close, Rect::from_center_size(x_r.center() - Vec2::new(2.0, 0.0), Vec2::splat(14.0)), x_c.gamma_multiply(a));
            let x_resp = x_resp.on_hover_text(tr("Dismiss"));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                reader.scroll_to = Some((back, 0.0));
                reader.link_back = None;
            } else if x_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || left <= 0.0 {
                reader.link_back = None;
            } else if left < BACK_FADE {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left - BACK_FADE));
            }
        }
        // The scroll handle. On a phone: not while selecting or marking text
        // (the edge is needed there), nor on documents short enough to
        // scroll by hand. On a desktop it shows up only when wanted.
        let lever = !self.data.no_lever
            && !book
            && if mobile {
                tool == ReaderTool::Pan && reader.selection.is_none() && max_off > view_rect.height() * 2.0
            } else {
                max_off > 1.0
            };
        if lever {
            let page_label = (!self.data.no_lever_page).then_some((top_visible_page, page_count));
            scroll_lever(ui, &pal, reader, view_rect, max_off, page_label, !mobile, now);
        }
        if toggle_bars {
            if mobile {
                self.m_immersive = !self.m_immersive;
            } else {
                // A finger on the top edge has opened the bar already.
                let top = ctx.screen_rect().top() + 48.0;
                let edge = self.full && self.touch && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| p.y < top);
                if !edge {
                    self.peek = !self.peek;
                }
            }
        }

        if let Some(sel) = new_selection {
            reader.selection = Some(sel);
            reader.pending_delete = None; // starting a selection dismisses the prompt
        } else if deselect {
            reader.selection = None;
            reader.pending_delete = None;
        }
        if let Some((id, pos)) = start_confirm {
            reader.pending_delete = Some((id, pos));
        }
        reader.current_page = top_visible_page;

        // Delete-confirmation popup, anchored just off the cursor where the
        // highlight was clicked. Nothing is removed until "Delete" is pressed.
        let mut note_for: Option<String> = None;
        if let Some((id, pos)) = reader.pending_delete.clone() {
            let mut confirm = false;
            let mut cancel = false;
            egui::Area::new(egui::Id::new("hl-del"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos + Vec2::new(8.0, 8.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                // Its note, if it has one.
                                let note = highlights.iter().find(|h| h.id == id).map(|h| h.note.clone()).unwrap_or_default();
                                if !note.is_empty() {
                                    ui.set_max_width(280.0);
                                    ui.horizontal_top(|ui| {
                                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                        icon::draw(ui.painter(), Icon::Note, ir, pal.txt_dim);
                                        ui.add(egui::Label::new(egui::RichText::new(clip_chars(&note, 400)).color(pal.txt).size(13.0)).wrap());
                                    });
                                    ui.add_space(8.0);
                                }
                                let h = if mobile { 40.0 } else { 28.0 };
                                ui.horizontal(|ui| {
                                    let label = if note.is_empty() { tr("Add note") } else { tr("Edit note") };
                                    let write = egui::Button::new(egui::RichText::new(label).color(pal.txt)).min_size(Vec2::new(0.0, h)).corner_radius(CornerRadius::same(6));
                                    if ui.add(write).clicked() {
                                        note_for = Some(id.clone());
                                    }
                                    let del = egui::Button::new(egui::RichText::new(tr("Delete")).color(Color32::WHITE)).fill(DANGER).min_size(Vec2::new(0.0, h)).corner_radius(CornerRadius::same(6));
                                    if ui.add(del).clicked() {
                                        confirm = true;
                                    }
                                    if ui.add(egui::Button::new(tr("Cancel")).min_size(Vec2::new(0.0, h)).corner_radius(CornerRadius::same(6))).clicked() {
                                        cancel = true;
                                    }
                                });
                                if !mobile {
                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new(tr("Ctrl+Z brings it back.")).color(pal.txt_dim).size(11.0));
                                }
                            });
                        });
                });
            if confirm {
                if let Some(hl) = highlights.iter().find(|h| h.id == id) {
                    edits.push(Edit::Remove(hl.clone()));
                }
                reader.pending_delete = None;
            } else if cancel || note_for.is_some() {
                reader.pending_delete = None;
            }
        }
        if let Some(id) = note_for {
            open_note = Some(OpenNote::Existing(id));
        }

        if let Some(wait) = wake_in {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0) + 0.005));
        }
        for req in requests {
            self.worker.send(req);
        }
        for e in edits {
            self.edit(e);
        }
        if copied {
            self.toast(ctx, tr("Copied"));
        }
        match open_note {
            Some(OpenNote::Existing(id)) => {
                if let Some(h) = self.data.highlights.get(&pdf_id).and_then(|v| v.iter().find(|h| h.id == id)).cloned() {
                    self.start_note(h, false);
                }
            }
            Some(OpenNote::New(h)) => self.start_note(h, true),
            None => {}
        }
        if let Some(b) = sign_out.new_box {
            self.open_pad(Some(b));
        }
    }
}

/// What one frame of page drawing shares between pages, and what the pages
/// asked for while being drawn (applied once the page view is done).
struct PageFrame<'a> {
    pal: Pal,
    ppp: f32,
    max_side: f32,
    zoom: f32,
    /// Where the zoom is going (`zoom` itself once there): pages are drawn
    /// for this one, not for the steps on the way.
    goal_zoom: f32,
    tool: ReaderTool,
    path: &'a str,
    hl_color: &'a str,
    /// Ink, size and style for a new text box.
    text_style: (&'a str, f32, crate::model::TextStyle),
    highlights: &'a [PdfHighlight],
    tone: Tone,
    paper: Color32,
    /// Each page casts its own shadow (not in a flowing book's spread, nor
    /// on pages in the app's own colours, which sit flat on the background).
    page_shadow: bool,
    /// A flowing book's spread casts one shadow (not in the app's colours).
    sheet_shadow: bool,
    default_size: (f32, f32),
    zoom_settled: bool,
    since_zoom: f64,
    mobile: bool,
    clip: Rect,
    /// Pages here get rendered ahead of time; bitmaps outside `keep_zone`
    /// are released.
    prefetch_zone: Rect,
    keep_zone: Rect,
    /// Book layout on a phone: the view whose edges turn the page on a tap.
    turn_zones: Option<Rect>,
    wake_in: Option<f64>,
    new_selection: Option<Selection>,
    edits: Vec<Edit>,
    start_confirm: Option<(String, Pos2)>,
    deselect: bool,
    requests: Vec<Req>,
    follow_link: Option<LinkTarget>,
    toggle_bars: bool,
    /// A tap on the page shows or hides the bars: the touch layout's, or
    /// the full-screen bar.
    taps_bars: bool,
    /// Input by finger: nothing may wait for a hover.
    touch: bool,
    /// Tapped open (see `Folio::peek`): the book arrows stay shown.
    peek: bool,
    /// Text is selected by finger: hold a word, pull the handles.
    fingers: bool,
    /// The pages in view and where they are, the one a finger or button is
    /// held on, and whether a drag across one is selecting its text.
    drawn: Vec<(u32, rotate::Turn)>,
    pressed_page: Option<u32>,
    sel_drag: bool,
    /// The selection was copied.
    copied: bool,
    /// Book layout: a tap asked for the previous (-1) or next (1) page.
    turn: i32,
    /// The saved signature, drawn in signing mode.
    signature: Option<&'a Signature>,
    sign_out: sign::SignOut,
    /// A click asked to write a note.
    open_note: Option<OpenNote>,
}

impl PageFrame<'_> {
    /// Where page `idx` (0-based) is on screen, if it is in view.
    fn turn_of(&self, idx: u32) -> Option<rotate::Turn> {
        self.drawn.iter().find(|(i, _)| *i == idx).map(|(_, t)| *t)
    }
}

/// How a page responds to the pointer. In Pan mode it only takes clicks
/// (links, taps), so drags fall through to the scroll area and move the page.
/// A drag on the page view that scrolls along the axis it started on only
/// (the phone reader with pages kept centred), then glides on when let go.
/// Vertical moves go through `forced_offset`, sideways ones through
/// `force_x`; a jump already under way wins.
fn lock_drag(ctx: &egui::Context, layer: egui::LayerId, viewport: Rect, reader: &mut Reader, forced_offset: &mut Option<f32>) {
    let (down, delta, vel, origin, at, pinch, dt) = ctx.input(|i| {
        (i.pointer.primary_down(), i.pointer.delta(), i.pointer.velocity(), i.pointer.press_origin(), i.pointer.interact_pos(), i.multi_touch().is_some(), i.stable_dt.min(0.1))
    });
    // A drag that began on the pages themselves: not on a bar, sheet or
    // menu over them, not on the scroll handle, not a pinch.
    let ours = origin.is_some_and(|o| viewport.contains(o) && ctx.layer_id_at(o) == Some(layer)) && reader.lever_grab.is_none() && !pinch;
    let mut step = Vec2::ZERO;
    if down && ours {
        reader.pan_vel = Vec2::ZERO;
        if reader.pan_axis.is_none() {
            let moved = at.zip(origin).map_or(Vec2::ZERO, |(a, o)| a - o);
            if moved.length() > 8.0 {
                // Mostly sideways goes sideways; anything else reads down.
                reader.pan_axis = Some(if moved.x.abs() > moved.y.abs() * 1.5 { 0 } else { 1 });
                step = moved; // the movement it took to tell, not lost
            }
        } else {
            step = delta;
        }
    } else {
        if let Some(a) = reader.pan_axis.take() {
            reader.pan_vel[a] = vel[a];
        }
        // Glide, slowing as the scroll area itself would.
        for d in 0..2 {
            let v = reader.pan_vel[d];
            let friction = 1000.0 * dt;
            if v.abs() < 20.0 || friction > v.abs() {
                reader.pan_vel[d] = 0.0;
            } else {
                reader.pan_vel[d] -= friction * v.signum();
                step[d] = reader.pan_vel[d] * dt;
            }
        }
        if reader.pan_vel != Vec2::ZERO {
            ctx.request_repaint();
        }
    }
    let Some(a) = reader.pan_axis.or_else(|| (reader.pan_vel != Vec2::ZERO).then(|| if reader.pan_vel.x != 0.0 { 0 } else { 1 })) else { return };
    if step[a] == 0.0 {
        return;
    }
    if a == 1 {
        if forced_offset.is_none() {
            *forced_offset = Some((reader.scroll_offset - step.y).max(0.0));
        }
    } else if reader.force_x.is_none() {
        reader.force_x = Some((reader.scroll_x - step.x).max(0.0));
    }
}

fn page_sense(tool: ReaderTool) -> Sense {
    match tool {
        ReaderTool::Pan | ReaderTool::Note => Sense::click(),
        _ => Sense::click_and_drag(),
    }
}

/// Draw page `idx` (0-based) into `rect` and handle the pointer on it:
/// links, text selection, highlights. Also asks the worker for the page's
/// bitmap and text as it comes near the view, and drops bitmaps far away.
/// Draw page `idx` in `rect`. With its margins trimmed, the whole page is
/// laid out around `rect` and only `rect` shows, so everything on it
/// (marks, links, text) keeps its place.
fn draw_page(ui: &mut egui::Ui, f: &mut PageFrame, reader: &mut Reader, idx: u32, rect: Rect, resp: egui::Response) {
    let Some(full) = reader.untrimmed(idx as usize, rect, f.zoom) else {
        return draw_whole_page(ui, f, reader, idx, rect, resp);
    };
    let (ui_clip, frame_clip) = (ui.clip_rect(), f.clip);
    ui.set_clip_rect(ui_clip.intersect(rect));
    f.clip = frame_clip.intersect(rect);
    draw_whole_page(ui, f, reader, idx, full, resp);
    ui.set_clip_rect(ui_clip);
    f.clip = frame_clip;
}

/// Where a rendered page has ink, as fractions of it `[left, top, right,
/// bottom]`, with a little room kept around it. `None` when it is blank or
/// has ink nearly to its edges (a picture, a scan): nothing to trim.
fn ink_box(img: &ColorImage) -> Option<[f32; 4]> {
    let [w, h] = img.size;
    if w < 16 || h < 16 {
        return None;
    }
    let px = |x: usize, y: usize| img.pixels[y * w + x];
    // The paper's colour: the corners agree on it (white, sepia or night).
    let corners = [px(1, 1), px(w - 2, 1), px(1, h - 2), px(w - 2, h - 2)];
    let paper = corners.iter().copied().max_by_key(|c| corners.iter().filter(|d| *d == c).count())?;
    let differs = |c: Color32| (c.r() as i32 - paper.r() as i32).abs() + (c.g() as i32 - paper.g() as i32).abs() + (c.b() as i32 - paper.b() as i32).abs() > 60;
    let step = (w.max(h) / 600).max(1);
    let (mut rows, mut cols) = (vec![0u32; h], vec![0u32; w]);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            if differs(px(x, y)) {
                rows[y] += 1;
                cols[x] += 1;
            }
        }
    }
    // A speck or two (dust on a scan) doesn't count as ink.
    let least = 2;
    let first = |v: &[u32]| v.iter().position(|&n| n >= least);
    let last = |v: &[u32]| v.iter().rposition(|&n| n >= least);
    let (x0, x1, y0, y1) = (first(&cols)?, last(&cols)?, first(&rows)?, last(&rows)?);
    let room = 0.025;
    let b = [
        (x0 as f32 / w as f32 - room).max(0.0),
        (y0 as f32 / h as f32 - room).max(0.0),
        ((x1 + 1) as f32 / w as f32 + room).min(1.0),
        ((y1 + 1) as f32 / h as f32 + room).min(1.0),
    ];
    let tight = b[2] - b[0] < 0.94 || b[3] - b[1] < 0.94;
    (tight && b[2] - b[0] > 0.2 && b[3] - b[1] > 0.2).then_some(b)
}

fn draw_whole_page(ui: &mut egui::Ui, f: &mut PageFrame, reader: &mut Reader, idx: u32, rect: Rect, resp: egui::Response) {
    let (zoom, tool, pal, ppp, mobile, clip) = (f.zoom, f.tool, f.pal, f.ppp, f.mobile, f.clip);
    let (highlights, hl_color) = (f.highlights, f.hl_color);
    let q = reader.turn();
    // A finger selecting text lifts without having tapped anything.
    let selecting = reader.touch_sel.is_some();
    let clicked = resp.clicked() && !selecting;
    let has_sel = reader.selection.as_ref().is_some_and(|s| s.start != s.end);
    let slot = &mut reader.pages[idx as usize];
    let (w_pts, h_pts) = slot.size_pts.unwrap_or(f.default_size);
    let disp = Vec2::new(w_pts * zoom, h_pts * zoom);
    // `rect` holds the page turned by `q` quarters. What's on the page is
    // placed in the page's own frame (the page unturned, at the same corner)
    // and carried to the screen by `turn`; the pointer comes back by `at`.
    let turn = rotate::Turn::new(q, rect, disp);
    let shown_rect = rect;
    let rect = turn.flat;
    let at = |pos: Pos2| turn.page_pos(pos);
    // Build the line index once glyphs are available.
    if slot.lines.is_none() && slot.chars.is_some() {
        slot.lines = Some(build_lines(slot.chars.as_ref().unwrap()));
    }
    // Links work with every tool: a hand over them, and a click follows
    // them. A fingertip is broad and a contents line is short at phone zoom,
    // so a tap a little off a link still counts (the nearest one wins).
    let link_slop = if mobile { LINK_SLOP } else { 0.0 };
    let link_at = |pos: Pos2| -> Option<(Rect, LinkTarget)> {
        slot.links
            .as_ref()?
            .iter()
            .map(|l| (Rect::from_min_size(rect.min + Vec2::new(l.x, l.y) * zoom, Vec2::new(l.w, l.h) * zoom), l))
            .filter(|(r, _)| r.expand(link_slop).contains(pos))
            .min_by(|a, b| a.0.distance_sq_to_pos(pos).total_cmp(&b.0.distance_sq_to_pos(pos)))
            .map(|(r, l)| (r, l.target.clone()))
    };
    let hover_link = if mobile { None } else { resp.hover_pos().map(at).and_then(link_at) };
    // A tap with text selected only puts the selection away.
    let dismiss = clicked && f.fingers && has_sel && matches!(tool, ReaderTool::Pan | ReaderTool::Select);
    let clicked_link = if clicked && !dismiss && !resp.dragged() { resp.interact_pointer_pos().map(at).and_then(link_at).map(|(_, t)| t) } else { None };
    // Held down on a link (not scrolling): tinted, so a tap visibly lands.
    let pressed_link = if resp.is_pointer_button_down_on() && !resp.dragged() {
        ui.input(|i| i.pointer.press_origin().map(at)).and_then(link_at).map(|(r, _)| r)
    } else {
        None
    };
    let (on_link, link_clicked) = (hover_link.is_some(), clicked_link.is_some());
    let hover_link_rect = hover_link.as_ref().map(|(r, _)| *r);
    if let Some((_, t)) = hover_link {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if let LinkTarget::Url(u) = t {
            resp.clone().on_hover_text(u);
        }
    }
    // Notes pinned to the page open with a click, whatever the tool.
    let pin_at = |pos: Pos2| {
        highlights
            .iter()
            .filter(|h| h.kind == MarkKind::Note && h.page == idx + 1)
            .rev()
            .find(|h| {
                // A fingertip needs 44 points.
                let r = pin_screen_rect(h, rect, disp, zoom);
                r.expand(if mobile { ((44.0 - r.width()) / 2.0).max(4.0) } else { 4.0 }).contains(pos)
            })
            .map(|h| h.id.clone())
    };
    // Which highlight (if any) is under a screen position?
    let over_highlight = |pos: Pos2| -> Option<String> {
        let fx = (pos.x - rect.left()) / disp.x;
        let fy = (pos.y - rect.top()) / disp.y;
        highlights
            .iter()
            .filter(|h| h.kind.is_highlight() && h.page == idx + 1)
            .find(|h| h.rects.iter().any(|r| fx >= r.x && fx <= r.x + r.w && fy >= r.y && fy <= r.y + r.h))
            .map(|h| h.id.clone())
    };
    let hover_pin = resp.hover_pos().map(at).and_then(pin_at);
    let clicked_pin = if clicked && !dismiss { resp.interact_pointer_pos().map(at).and_then(pin_at) } else { None };
    let pin_clicked = clicked_pin.is_some();
    // A note shows when hovered (desktop; a tap opens it on a phone).
    if !mobile && !resp.dragged() {
        let hovered = hover_pin.clone().or_else(|| resp.hover_pos().map(at).and_then(over_highlight));
        if let Some(note) = hovered.and_then(|id| highlights.iter().find(|h| h.id == id)).map(|h| h.note.as_str()).filter(|n| !n.is_empty()) {
            resp.clone().on_hover_ui(|ui| {
                ui.set_max_width(320.0);
                ui.add(egui::Label::new(clip_chars(note, 600)).wrap());
            });
        }
    }
    if dismiss {
        f.deselect = true;
    } else if let Some(id) = clicked_pin {
        f.open_note = Some(OpenNote::Existing(id));
    } else if clicked_link.is_some() {
        f.follow_link = clicked_link;
    } else if f.taps_bars && tool == ReaderTool::Pan && clicked {
        // In the book layout a tap near either edge turns the
        // page; anywhere else it hides or shows the bars.
        let x = resp.interact_pointer_pos().map(|p| p.x);
        match (f.turn_zones, x) {
            (Some(z), Some(x)) if x < z.left() + turn_edge(z) => f.turn = -1,
            (Some(z), Some(x)) if x > z.right() - turn_edge(z) => f.turn = 1,
            _ => f.toggle_bars = true,
        }
    }
    let visible = clip.intersects(shown_rect);

    // Render at the screen's real pixel density (zoom × HiDPI
    // scale) so one bitmap pixel maps to one screen pixel.
    let ideal_scale = zoom * ppp;
    let target = page_scale(w_pts, h_pts, ideal_scale, f.max_side);
    let goal = page_scale(w_pts, h_pts, f.goal_zoom * ppp, f.max_side);
    if visible || f.prefetch_zone.intersects(shown_rect) {
        let stale = (slot.rendered_scale - goal).abs() > 1e-3;
        let unrequested = (slot.requested_scale - goal).abs() > 1e-3;
        if slot.texture.is_none() || stale {
            if !unrequested {
                // already on its way
            } else if f.zoom_settled || (slot.texture.is_none() && visible) {
                // (While the zoom moves, only a blank page in view is drawn
                // straight away; pages ahead wait for the final size.)
                f.requests.push(Req::Render { path: f.path.to_string(), page: idx, scale: goal, prefetch: !visible, tone: f.tone });
                slot.requested_scale = goal;
            } else {
                // Showing a stretched bitmap: re-render once the zoom settles.
                let wait = RERENDER_DELAY - f.since_zoom;
                f.wake_in = Some(f.wake_in.map_or(wait, |w: f64| w.min(wait)));
            }
        }
    } else if !f.keep_zone.intersects(shown_rect) {
        slot.drop_bitmap();
    }

    if !visible {
        return;
    }
    f.drawn.push((idx, turn));
    if resp.is_pointer_button_down_on() {
        f.pressed_page = Some(idx);
    }
    if slot.chars.is_none() && !slot.chars_requested {
        f.requests.push(Req::Chars { path: f.path.to_string(), page: idx });
        slot.chars_requested = true;
    }

    // Snap the page to the physical pixel grid: a bitmap drawn
    // at a fractional position is resampled by the GPU, which
    // smears thin text strokes — the main source of blur at
    // ordinary zoom levels (smooth scrolling ends on fractions).
    // Not while the zoom moves: stepping from pixel to pixel would shake.
    let moving = f.goal_zoom != zoom || !f.zoom_settled;
    let min = if moving { shown_rect.min } else { Pos2::new((shown_rect.min.x * ppp).round() / ppp, (shown_rect.min.y * ppp).round() / ppp) };
    let exact = slot.texture.as_ref().filter(|_| {
        (slot.rendered_scale - target).abs() <= 1e-3 && (target - ideal_scale).abs() <= 1e-3
    });
    let page_rect = match exact {
        Some(tex) => {
            let [tw, th] = tex.size();
            let (tw, th) = rotate::shown_size((tw as f32, th as f32), q);
            Rect::from_min_size(min, Vec2::new(tw / ppp, th / ppp))
        }
        None => Rect::from_min_size(min, shown_rect.size()),
    };

    let p = ui.painter().clone();
    // Soft drop shadow lifts the sheet off the background.
    if f.page_shadow {
        p.rect_filled(page_rect.translate(Vec2::new(0.0, 1.5)).expand(1.0), CornerRadius::same(3), Color32::from_black_alpha(46));
    }
    p.add(egui::epaint::RectShape::filled(page_rect, CornerRadius::ZERO, f.paper).with_round_to_pixels(!moving));
    if let Some(tex) = &slot.texture {
        rotate::paint_image(&p, tex.id(), page_rect, q, !moving);
    } else {
        p.text(page_rect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(18.0), pal.txt_dim);
    }

    // Links: a thin underline shows where they are (a phone has no hover to
    // find them by), and the one under the pointer or finger is tinted.
    if let Some(links) = slot.links.as_ref() {
        let line = Stroke::new(1.0_f32, LINK_BLUE.gamma_multiply(0.55));
        for l in links {
            let r = Rect::from_min_size(rect.min + Vec2::new(l.x, l.y) * zoom, Vec2::new(l.w, l.h) * zoom);
            if r.width() < 2.0 || r.height() < 2.0 {
                continue;
            }
            let (a, b) = (Pos2::new(r.left() + 1.0, r.bottom() - 0.5), Pos2::new(r.right() - 1.0, r.bottom() - 0.5));
            p.line_segment([turn.screen(a), turn.screen(b)], line);
        }
        for (r, alpha) in [(hover_link_rect, 0.10), (pressed_link, 0.22)] {
            if let Some(r) = r {
                p.rect_filled(turn.screen_rect(r).expand(1.0), CornerRadius::same(2), LINK_BLUE.gamma_multiply(alpha));
            }
        }
    }

    // draw stored highlights for this page
    for hl in highlights.iter().filter(|h| h.kind.is_highlight() && h.page == idx + 1) {
        let col = parse_hex(&hl.color).gamma_multiply(0.42);
        for r in &hl.rects {
            let hr = Rect::from_min_size(
                Pos2::new(rect.left() + r.x * disp.x, rect.top() + r.y * disp.y),
                Vec2::new(r.w * disp.x, r.h * disp.y),
            );
            p.rect_filled(turn.screen_rect(hr), CornerRadius::same(2), col);
        }
        // A highlight with a note wears a small note mark at its start.
        if let (false, Some(r)) = (hl.note.is_empty(), hl.rects.first()) {
            let s = (11.0 * zoom).clamp(12.0, 18.0);
            let start = turn.screen(Pos2::new(rect.left() + r.x * disp.x, rect.top() + r.y * disp.y));
            let badge = Rect::from_center_size(start + Vec2::new(-s * 0.15, -s * 0.15), Vec2::splat(s));
            p.rect_filled(badge, CornerRadius::same(3), parse_hex(&hl.color));
            icon::draw(&p, Icon::Note, badge.shrink(s * 0.18), Color32::from_black_alpha(200));
        }
    }
    // Notes pinned to the page.
    for hl in highlights.iter().filter(|h| h.kind == MarkKind::Note && h.page == idx + 1) {
        let r = pin_screen_rect(hl, rect, disp, zoom);
        let r = Rect::from_center_size(turn.screen(r.center()), r.size());
        let col = parse_hex(&hl.color);
        let radius = CornerRadius::same((r.width() * 0.22) as u8);
        p.rect_filled(r.translate(Vec2::new(0.0, 1.5)), radius, Color32::from_black_alpha(55));
        p.rect_filled(r, radius, col);
        p.rect_stroke(r, radius, Stroke::new(1.0_f32, Color32::from_black_alpha(70)), egui::StrokeKind::Inside);
        icon::draw(&p, Icon::Note, r.shrink(r.width() * 0.2), Color32::from_black_alpha(200));
    }
    // Text boxes: the text itself, on the page. With the text tool, a
    // hairline shows each box (it can be moved or edited).
    for hl in highlights.iter().filter(|h| h.kind == MarkKind::Text && h.page == idx + 1) {
        // Having its width dragged: shown at the new width, wrapping.
        let resizing = reader.text_resize.as_ref().filter(|d| d.id == hl.id).map(|d| d.w);
        // Measured as it's drawn, so the outline always fits the text (a box
        // from an older Folio was measured in another font).
        let mut shown = hl.clone();
        if let Some(w) = resizing {
            shown.style.wrap = true;
            shown.rects[0].w = w;
        }
        if !shown.rects.is_empty() {
            textbox::fit(ui.ctx(), &mut shown, w_pts, h_pts);
        }
        let resized = resizing.map(|_| ());
        let hl = &shown;
        let Some(mut r) = hl.rects.first().copied() else { continue };
        if let Some(d) = reader.text_drag.as_ref().filter(|d| d.id == hl.id) {
            (r.x, r.y) = (d.at.x, d.at.y);
        }
        let b = Rect::from_min_size(Pos2::new(rect.left() + r.x * disp.x, rect.top() + r.y * disp.y), Vec2::new(r.w * disp.x, r.h * disp.y));
        textbox::draw(&p.with_clip_rect(page_rect.intersect(clip)), ui.ctx(), hl, b, zoom, &turn);
        if tool == ReaderTool::Text {
            let busy = reader.text_drag.as_ref().is_some_and(|d| d.id == hl.id) || resized.is_some();
            let near = resp.hover_pos().map(at).is_some_and(|q| b.contains(q) || textbox::handle_rect(b, f.mobile).contains(q));
            let hot = near || busy;
            p.rect_stroke(turn.screen_rect(b), CornerRadius::same(2), Stroke::new(1.0_f32, pal.accent.gamma_multiply(if hot { 0.9 } else { 0.4 })), egui::StrokeKind::Outside);
            // On a phone the handle always shows (there's no hover).
            if hot || f.mobile {
                let on_handle = resized.is_some() || resp.hover_pos().map(at).is_some_and(|q| textbox::handle_rect(b, f.mobile).contains(q));
                textbox::draw_handle(&p, &pal, turn.screen(b.right_bottom()), on_handle);
            }
        }
    }

    // find matches: all in soft amber, the current one stronger
    for (hi, (_, rects)) in reader.find.hits.iter().enumerate().filter(|(_, (pg, _))| *pg == idx) {
        let current = reader.find.current == Some(hi);
        let fill = if current {
            Color32::from_rgba_unmultiplied(0xff, 0x8c, 0x00, 110)
        } else {
            Color32::from_rgba_unmultiplied(0xff, 0xc8, 0x3c, 70)
        };
        for &(x0, y0, x1, y1) in rects {
            let mr = Rect::from_min_max(
                Pos2::new(rect.left() + x0 * zoom, rect.top() + y0 * zoom),
                Pos2::new(rect.left() + x1 * zoom, rect.top() + y1 * zoom),
            )
            .expand(1.0);
            let mr = turn.screen_rect(mr);
            p.rect_filled(mr, CornerRadius::same(2), fill);
            if current {
                p.rect_stroke(mr, CornerRadius::same(2), Stroke::new(1.5_f32, Color32::from_rgb(0xe0, 0x6c, 0x00)), egui::StrokeKind::Outside);
            }
        }
    }

    // selection overlay (only for the page holding the selection).
    // Translucent blue ribbon, à la Okular: one uniform-height row
    // per text line, from the first to the last selected glyph.
    if let Some(sel) = &reader.selection {
        if sel.page == idx + 1 {
            if let (Some(chars), Some(lines)) = (&slot.chars, &slot.lines) {
                for (x0, y0, x1, y1) in selection_rects(chars, lines, sel.start, sel.end) {
                    let sr = Rect::from_min_max(
                        Pos2::new(rect.left() + x0 * zoom, rect.top() + y0 * zoom),
                        Pos2::new(rect.left() + x1 * zoom, rect.top() + y1 * zoom),
                    );
                    p.rect_filled(turn.screen_rect(sr), CornerRadius::same(2), pal.select_fill);
                }
            }
        }
    }

    // Signing: the placed signatures, and dragging out a box for another.
    if let Some(sign) = &mut reader.sign {
        sign::sign_page(ui, sign, f.signature, &pal, idx, rect, disp, &resp, tool == ReaderTool::Sign, &mut f.sign_out);
    }

    // Pan mode: no text interaction, just a grab cursor;
    // the drag is consumed by the scroll area.
    if tool == ReaderTool::Sign {
        // Handled above.
    } else if tool == ReaderTool::Text {
        // Click empty page to write; click a box to edit it; drag one to
        // move it.
        let norm = |q: Pos2| Pos2::new((q.x - rect.left()) / disp.x, (q.y - rect.top()) / disp.y);
        let box_at = |q: Pos2| {
            let n = norm(q);
            highlights
                .iter()
                .filter(|h| h.kind == MarkKind::Text && h.page == idx + 1)
                .rev()
                .find(|h| h.rects.first().is_some_and(|r| n.x >= r.x && n.x <= r.x + r.w && n.y >= r.y && n.y <= r.y + r.h))
        };
        // The corner handle that sets a box's width.
        let screen_box = |r: &HighlightRect| Rect::from_min_size(Pos2::new(rect.left() + r.x * disp.x, rect.top() + r.y * disp.y), Vec2::new(r.w * disp.x, r.h * disp.y));
        let handle_at = |q: Pos2| {
            highlights
                .iter()
                .filter(|h| h.kind == MarkKind::Text && h.page == idx + 1)
                .rev()
                .find(|h| h.rects.first().is_some_and(|r| textbox::handle_rect(screen_box(r), f.mobile).contains(q)))
        };
        if resp.hovered() && !resp.dragged() {
            let pos = resp.hover_pos().map(at);
            let on_handle = pos.and_then(handle_at).is_some();
            let on = pos.and_then(box_at).is_some();
            ui.ctx().set_cursor_icon(if on_handle {
                egui::CursorIcon::ResizeHorizontal
            } else if on {
                egui::CursorIcon::Grab
            } else if on_link || hover_pin.is_some() {
                egui::CursorIcon::PointingHand
            } else {
                egui::CursorIcon::Text
            });
        }
        if resp.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin().map(at)).or(resp.interact_pointer_pos().map(at));
            if let Some(h) = from.and_then(handle_at) {
                reader.text_resize = Some(textbox::TextResize { id: h.id.clone(), w: h.rects[0].w });
            } else if let Some((h, q)) = from.and_then(|q| box_at(q).map(|h| (h, q))) {
                let r = h.rects[0];
                let n = norm(q);
                reader.text_drag = Some(TextDrag { id: h.id.clone(), grab: Vec2::new(n.x - r.x, n.y - r.y), at: Pos2::new(r.x, r.y) });
            }
        }
        if let (Some(d), Some(q)) = (reader.text_drag.as_mut(), resp.interact_pointer_pos().map(at)) {
            if resp.dragged() {
                if let Some(h) = highlights.iter().find(|h| h.id == d.id && h.page == idx + 1) {
                    let r = h.rects[0];
                    let n = norm(q);
                    d.at = Pos2::new((n.x - d.grab.x).clamp(0.0, (1.0 - r.w).max(0.0)), (n.y - d.grab.y).clamp(0.0, (1.0 - r.h).max(0.0)));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
            }
        }
        if let (Some(d), Some(q)) = (reader.text_resize.as_mut(), resp.interact_pointer_pos().map(at)) {
            if resp.dragged() {
                if let Some(h) = highlights.iter().find(|h| h.id == d.id && h.page == idx + 1) {
                    let r = h.rects[0];
                    // At least a couple of letters wide, and on the page.
                    let min_w = (h.size.max(1.0) * (2.0 + 2.0 * TEXT_PAD)) / w_pts;
                    d.w = (norm(q).x - r.x).clamp(min_w.min(1.0 - r.x), (1.0 - r.x).max(min_w));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = reader.text_resize.take() {
                if let Some(h) = highlights.iter().find(|h| h.id == d.id) {
                    let mut resized = h.clone();
                    resized.style.wrap = true;
                    resized.rects[0].w = d.w;
                    textbox::fit(ui.ctx(), &mut resized, w_pts, h_pts);
                    if resized.rects != h.rects || resized.style != h.style {
                        f.edits.push(Edit::Change(h.clone(), resized));
                    }
                }
            }
            if let Some(d) = reader.text_drag.take() {
                if let Some(h) = highlights.iter().find(|h| h.id == d.id) {
                    let mut moved = h.clone();
                    if let Some(r) = moved.rects.first_mut() {
                        (r.x, r.y) = (d.at.x, d.at.y);
                    }
                    if (moved.rects[0].x - h.rects[0].x).abs() > 1e-4 || (moved.rects[0].y - h.rects[0].y).abs() > 1e-4 {
                        f.edits.push(Edit::Change(h.clone(), moved));
                    }
                }
            }
        }
        if resp.clicked() && !pin_clicked && !link_clicked {
            if let Some(q) = resp.interact_pointer_pos().map(at) {
                f.open_note = Some(match box_at(q) {
                    Some(h) => OpenNote::Existing(h.id.clone()),
                    None => {
                        // The text starts where the click was.
                        let (color, size, style) = f.text_style;
                        let n = norm(q);
                        let x = (n.x - TEXT_PAD * size / w_pts).clamp(0.0, 0.98);
                        let y = (n.y - (TEXT_PAD + TEXT_LEAD * 0.5) * size / h_pts).clamp(0.0, 0.98);
                        OpenNote::New(PdfHighlight {
                            id: uuid::Uuid::new_v4().to_string(),
                            words: word_near(slot, y * h_pts),
                            page: idx + 1,
                            rects: vec![HighlightRect { x, y, w: 0.0, h: 0.0 }],
                            color: color.to_string(),
                            kind: MarkKind::Text,
                            size,
                            style,
                            ..Default::default()
                        })
                    }
                });
            }
        }
    } else if tool == ReaderTool::Note {
        // A click on a highlight writes on it; anywhere else pins a note.
        if resp.hovered() {
            let on = hover_pin.is_some() || on_link || resp.hover_pos().map(at).and_then(over_highlight).is_some();
            ui.ctx().set_cursor_icon(if on { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Cell });
        }
        if resp.clicked() && !pin_clicked && !link_clicked {
            if let Some(pos) = resp.interact_pointer_pos().map(at) {
                f.open_note = Some(match over_highlight(pos) {
                    Some(id) => OpenNote::Existing(id),
                    None => {
                        let (w, h) = (PIN_PTS / w_pts, PIN_PTS / h_pts);
                        let x = ((pos.x - rect.left()) / disp.x - w / 2.0).clamp(0.0, (1.0 - w).max(0.0));
                        let y = ((pos.y - rect.top()) / disp.y - h / 2.0).clamp(0.0, (1.0 - h).max(0.0));
                        OpenNote::New(PdfHighlight {
                            id: uuid::Uuid::new_v4().to_string(),
                            words: word_near(slot, y * h_pts),
                            page: idx + 1,
                            rects: vec![HighlightRect { x, y, w, h }],
                            color: hl_color.to_string(),
                            kind: MarkKind::Note,
                            ..Default::default()
                        })
                    }
                });
            }
        }
    } else if tool == ReaderTool::Pan {
        if resp.hovered() && hover_pin.is_none() && !on_link {
            let down = ui.input(|i| i.pointer.primary_down());
            ui.ctx().set_cursor_icon(if down { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
    }
    // text interaction: I-beam cursor, drag-select, word-select, hit-testing
    else if let (Some(chars), Some(lines)) = (&slot.chars, &slot.lines) {
        // Pointer position → caret index (0..=len) in page points.
        let caret = |pos: Pos2| caret_at(chars, lines, (pos.x - rect.left()) / zoom, (pos.y - rect.top()) / zoom);
        let make_highlight = |page: u32, a: usize, b: usize, color: &str| text_mark(slot, (w_pts, h_pts), page, a, b, color);

        // Desktop-style cursor: I-beam over text, hand over a highlight.
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        } else if resp.hovered() {
            let on_hl = hover_pin.is_some() || on_link || resp.hover_pos().map(at).and_then(over_highlight).is_some();
            ui.ctx().set_cursor_icon(if on_hl { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text });
        }

        if selecting {
            // The finger has the selection (see `touchsel`).
        } else if resp.triple_clicked() {
            // Triple-click selects the whole line under the pointer.
            if let Some(pos) = resp.interact_pointer_pos().map(at) {
                let px = (pos.x - rect.left()) / zoom;
                let py = (pos.y - rect.top()) / zoom;
                if let Some(ci) = char_at(chars, lines, px, py) {
                    let (lo, hi) = line_range(lines, ci);
                    let text = selection_text(chars, lo, hi);
                    f.new_selection = Some(Selection { page: idx + 1, start: lo, end: hi, text });
                }
            }
        } else if resp.double_clicked() {
            // Double-click selects the whole word under the pointer.
            if let Some(pos) = resp.interact_pointer_pos().map(at) {
                let px = (pos.x - rect.left()) / zoom;
                let py = (pos.y - rect.top()) / zoom;
                if let Some(ci) = char_at(chars, lines, px, py) {
                    let (lo, hi) = word_range(chars, ci);
                    let text = selection_text(chars, lo, hi);
                    f.new_selection = Some(Selection { page: idx + 1, start: lo, end: hi, text });
                }
            }
        } else if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos().map(at) {
                let c = caret(pos);
                f.new_selection = Some(Selection { page: idx + 1, start: c, end: c, text: String::new() });
            }
        } else if resp.dragged() {
            if let (Some(pos), Some(cur)) = (resp.interact_pointer_pos().map(at), &reader.selection) {
                if cur.page == idx + 1 {
                    f.new_selection = Some(Selection { page: idx + 1, start: cur.start, end: caret(pos), text: String::new() });
                }
            }
        } else if clicked && !pin_clicked && !dismiss {
            // Click a highlight → ask for confirmation near the
            // cursor; click empty text → clear the selection.
            if let Some(pos) = resp.interact_pointer_pos().map(at) {
                match over_highlight(pos) {
                    Some(id) => f.start_confirm = Some((id, turn.screen(pos))),
                    None => f.deselect = true,
                }
            }
        }

        // finished a drag → materialise selection text, and
        // in Highlight mode apply the highlight immediately.
        f.sel_drag |= resp.dragged() && !selecting;
        if resp.drag_stopped() && !selecting {
            if let Some(cur) = &reader.selection {
                if cur.page == idx + 1 {
                    let text = selection_text(chars, cur.start, cur.end);
                    if tool == ReaderTool::Highlight && !text.is_empty() {
                        f.edits.push(Edit::Add(make_highlight(cur.page, cur.start, cur.end, hl_color)));
                    }
                    f.new_selection = Some(Selection { page: cur.page, start: cur.start, end: cur.end, text });
                }
            }
        }

        // A small highlighter button under the end of a finished
        // selection (Select tool), to highlight it in one tap.
        if tool == ReaderTool::Select && !resp.dragged() && !f.fingers {
            if let Some(sel) = reader.selection.as_ref().filter(|s| s.page == idx + 1 && !s.text.is_empty()) {
                if let Some(&(_, _, x1, y1)) = selection_rects(chars, lines, sel.start, sel.end).last() {
                    let end = turn.screen(Pos2::new(rect.left() + x1 * zoom, rect.top() + y1 * zoom));
                    let pos = Pos2::new((end.x - 14.0).clamp(shown_rect.left(), shown_rect.right() - 28.0), end.y + 6.0);
                    if ui.clip_rect().contains(pos) && ui.clip_rect().contains(pos + Vec2::splat(28.0)) {
                        let clicked = egui::Area::new(egui::Id::new(("sel-hl", idx)))
                            .order(egui::Order::Foreground)
                            .fixed_pos(pos)
                            .show(ui.ctx(), |ui| {
                                let (r, b) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                                let p = ui.painter();
                                p.circle_filled(r.center() + Vec2::new(0.0, 1.5), 14.0, Color32::from_black_alpha(55));
                                p.circle_filled(r.center(), 14.0, if b.hovered() { pal.card_hov } else { pal.panel });
                                p.circle_stroke(r.center(), 14.0, Stroke::new(1.0_f32, pal.border));
                                icon::draw(p, Icon::Marker, r.shrink(7.5), parse_hex(hl_color));
                                b.on_hover_text(tr("Highlight")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                            })
                            .inner;
                        if clicked {
                            f.edits.push(Edit::Add(make_highlight(sel.page, sel.start, sel.end, hl_color)));
                            f.deselect = true;
                        }
                    }
                }
            }
        }

        // Right-click on a live selection to highlight or copy it.
        let sel_here = reader
            .selection
            .as_ref()
            .filter(|s| s.page == idx + 1 && s.start != s.end)
            .is_some();
        if f.fingers {
            return; // a long press selects; its bar has all this
        }
        resp.context_menu(|ui| {
            if let Some(sel) = reader.selection.as_ref().filter(|_| sel_here) {
                ui.label(egui::RichText::new(tr("Highlight")).color(pal.txt_dim).size(10.0).strong());
                ui.horizontal(|ui| {
                    for c in HL_COLORS {
                        let (r, cr) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 8.0, parse_hex(c));
                        if cr.clicked() {
                            f.edits.push(Edit::Add(make_highlight(sel.page, sel.start, sel.end, c)));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
                if ui.button(tr("Copy")).clicked() {
                    ui.ctx().copy_text(selection_text(chars, sel.start, sel.end));
                    ui.close_menu();
                }
            } else {
                ui.label(egui::RichText::new(tr("Select some text")).color(pal.txt_dim).size(11.0));
            }
        });
    }
}

// ── Progress rail ───────────────────────────────────────────────────────────

/// How far through the document, as a hairline along the top of the page
/// view (desktop). Under the pointer it thickens and names the page there;
/// a click, or a drag let go, goes to it.
fn progress_rail(ui: &mut egui::Ui, p: &egui::Painter, pal: &Pal, r: &mut Reader, view: Rect, frac: f32, pages: u32) {
    let zone = Rect::from_min_size(view.left_top(), Vec2::new(view.width(), 10.0));
    let resp = ui.interact(zone, egui::Id::new("progress-rail"), Sense::click_and_drag());
    let ctx = ui.ctx().clone();
    let near = ctx.animate_bool_with_time(resp.id.with("near"), resp.hovered() || resp.dragged(), motion(0.12));
    let h = 2.0 + 3.0 * near;
    let bar = Rect::from_min_size(view.left_top(), Vec2::new(view.width(), h));
    if near > 0.01 {
        p.rect_filled(bar, CornerRadius::ZERO, pal.border.gamma_multiply(near));
    }
    p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac.clamp(0.0, 1.0), h)), CornerRadius::ZERO, pal.accent.gamma_multiply(0.85 + 0.15 * near));
    let at = resp.interact_pointer_pos().or(resp.hover_pos());
    let Some(at) = at else { return };
    let to = (((at.x - view.left()) / view.width().max(1.0)).clamp(0.0, 1.0) * (pages - 1) as f32).round() as u32 + 1;
    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    // The page under the pointer, in a label above the rail.
    let text = trf!("Page {page} of {pages}", page = to, pages = pages);
    let galley = p.layout_no_wrap(text, egui::FontId::proportional(12.0), pal.txt);
    let size = galley.size() + Vec2::new(16.0, 8.0);
    let x = (at.x - size.x / 2.0).clamp(view.left() + 4.0, view.right() - size.x - 4.0);
    let tag = Rect::from_min_size(Pos2::new(x, bar.bottom() + 6.0), size);
    p.rect_filled(tag, CornerRadius::same(6), pal.panel);
    p.rect_stroke(tag, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
    p.galley(tag.min + Vec2::new(8.0, 4.0), galley, pal.txt);
    if resp.clicked() || resp.drag_stopped() {
        r.scroll_to = Some((to, 0.0));
    }
}

// ── Touch scroll handle ─────────────────────────────────────────────────────

/// The phone's scroll handle: a slim bar on the right edge of the page view
/// that grows into a grip while scrolling. Drag it like a lever to race
/// through the document; a bubble shows the page you'll land on.
///
/// It keeps out of the way: it fades out a few seconds after scrolling stops
/// (and then takes no touches, so swipes near the edge just scroll). A touch
/// or a scroll brings it back. Pinching to zoom puts it away until the next
/// touch.
#[allow(clippy::too_many_arguments)]
fn scroll_lever(ui: &mut egui::Ui, pal: &Pal, r: &mut Reader, view: Rect, max_off: f32, page_label: Option<(u32, u32)>, desktop: bool, now: f64) {
    if max_off <= 1.0 {
        return;
    }
    let (pinching, touched) = ui.input(|i| {
        let pinch = i.multi_touch().is_some() || (i.zoom_delta() - 1.0).abs() > 1e-4;
        let down = if desktop {
            // A desktop shows it when the cursor nears the right edge.
            i.pointer.hover_pos().is_some_and(|p| view.contains(p) && p.x > view.right() - 72.0)
        } else {
            i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| view.contains(p))
        };
        (pinch, down)
    });
    if pinching {
        r.lever_off = true;
        r.lever_grab = None;
    } else if touched {
        r.lever_off = false;
        r.lever_seen = now;
    }
    if r.lever_off {
        return;
    }
    const GRIP: f64 = 1.6; // full grip for this long after a scroll…
    const SLIM: f64 = 4.0; // …then a slim bar until this long…
    const FADE: f64 = 0.6; // …fading out over the last stretch.
    let since = now - r.last_scroll_at.max(r.lever_seen);
    let held = r.lever_grab.is_some();
    if !held && since >= SLIM {
        return;
    }

    let (grip_w, grip_h) = (28.0, 56.0);
    let top = view.top() + 8.0;
    let travel = (view.height() - 16.0 - grip_h).max(1.0);
    let frac = (r.scroll_offset / max_off).clamp(0.0, 1.0);
    let y = top + frac * travel;
    // Generous touch area around the grip.
    let zone = Rect::from_min_max(Pos2::new(view.right() - 48.0, y - 12.0), Pos2::new(view.right(), y + grip_h + 12.0));
    let resp = ui.interact(zone, egui::Id::new("scroll-lever"), Sense::drag());
    if desktop && resp.hovered() {
        ui.ctx().set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }

    if resp.drag_started() {
        if let Some(p) = resp.interact_pointer_pos() {
            r.lever_grab = Some(p.y - y);
        }
    }
    let dragging = resp.dragged();
    if dragging {
        if let Some(p) = resp.interact_pointer_pos() {
            let grab = r.lever_grab.unwrap_or(grip_h / 2.0);
            let f = ((p.y - grab - top) / travel).clamp(0.0, 1.0);
            r.set_offset = Some(f * max_off);
            r.last_scroll_at = now;
            ui.ctx().request_repaint();
        }
    } else {
        r.lever_grab = None;
    }

    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("scroll-lever-paint")));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    if !dragging && since >= GRIP {
        // Slim and faint, then gone.
        let fade = ((SLIM - since) / FADE).clamp(0.0, 1.0) as f32;
        let bar = Rect::from_min_size(Pos2::new(view.right() - 7.0, y + 8.0), Vec2::new(3.5, grip_h - 16.0));
        p.rect_filled(bar, CornerRadius::same(2), pal.txt_dim.gamma_multiply(0.45 * fade));
        return;
    }
    let grip = Rect::from_min_size(Pos2::new(view.right() - grip_w - 4.0, y), Vec2::new(grip_w, grip_h));
    let alpha = if dragging || since < 1.0 { 1.0 } else { ((GRIP - since) / 0.6) as f32 };
    let fill = if dragging { pal.accent } else { pal.panel };
    p.rect_filled(grip.translate(Vec2::new(0.0, 2.0)), CornerRadius::same(14), Color32::from_black_alpha((60.0 * alpha) as u8));
    p.rect_filled(grip, CornerRadius::same(14), fill.gamma_multiply(0.96 * alpha));
    p.rect_stroke(grip, CornerRadius::same(14), Stroke::new(1.0_f32, pal.border.gamma_multiply(alpha)), egui::StrokeKind::Inside);
    let ink = if dragging { pal.on_accent } else { pal.txt }.gamma_multiply(alpha);
    let c = grip.center();
    icon::draw(&p, Icon::ChevronUp, Rect::from_center_size(c - Vec2::new(0.0, 11.0), Vec2::splat(16.0)), ink);
    icon::draw(&p, Icon::Chevron, Rect::from_center_size(c + Vec2::new(0.0, 11.0), Vec2::splat(16.0)), ink);

    // While dragging, the page it will land on (can be turned off).
    if let (true, Some((page, pages))) = (dragging, page_label) {
        let text = trf!("Page {page} of {pages}", page = page, pages = pages);
        let galley = p.layout_no_wrap(text, egui::FontId::proportional(15.0), pal.txt);
        let bubble = Rect::from_min_size(
            Pos2::new(grip.left() - 14.0 - galley.size().x - 28.0, grip.center().y - galley.size().y / 2.0 - 10.0),
            galley.size() + Vec2::new(28.0, 20.0),
        );
        p.rect_filled(bubble.translate(Vec2::new(0.0, 2.0)), CornerRadius::same(10), Color32::from_black_alpha(60));
        p.rect_filled(bubble, CornerRadius::same(10), pal.panel);
        p.rect_stroke(bubble, CornerRadius::same(10), Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        p.galley(bubble.min + Vec2::new(14.0, 10.0), galley, pal.txt);
    }
}

// ── Reader side panel: Pages & Highlights ───────────────────────────────────

/// The Pages tab: a scrolling column of page previews that follows the page
/// being read; click one to go there. Returns preview requests for the worker.
fn side_pages(ui: &mut egui::Ui, pal: &Pal, r: &mut Reader, tone: Tone) -> Vec<Req> {
    let mut reqs = Vec::new();
    if r.page_count == 0 {
        return reqs;
    }
    let ppp = ui.ctx().pixels_per_point();
    let mut jump = None;
    let follow = r.current_page != r.thumb_follow;
    egui::ScrollArea::vertical().id_salt("thumbs").auto_shrink([false, false]).show(ui, |ui| {
        let full_w = ui.available_width();
        let thumb_w = (full_w - 28.0).clamp(60.0, 220.0);
        let clip = ui.clip_rect();
        let keep = clip.expand2(Vec2::new(0.0, clip.height() * 2.0));
        let near = clip.expand2(Vec2::new(0.0, clip.height() * 0.5));
        let [pr, pg, pb] = tone.paper();
        let q = r.turn();
        for idx in 0..r.page_count {
            let (w_pts, h_pts) = r.shown_size(idx as usize);
            let th = thumb_w * h_pts / w_pts.max(1.0);
            let (cell, resp) = ui.allocate_exact_size(Vec2::new(full_w, th + 30.0), Sense::click());
            let img = Rect::from_min_size(Pos2::new(cell.center().x - thumb_w / 2.0, cell.top() + 6.0), Vec2::new(thumb_w, th));
            let current = idx + 1 == r.current_page;
            if follow && current {
                ui.scroll_to_rect(cell, Some(egui::Align::Center));
                r.thumb_follow = r.current_page;
            }
            if near.intersects(cell) {
                if !r.thumbs.contains_key(&idx) && r.thumbs_requested.insert(idx) {
                    reqs.push(Req::Thumb { path: r.path.clone(), page: idx, width_px: (thumb_w * ppp).round() as u32, tone });
                }
            } else if !keep.intersects(cell) && r.thumbs_requested.remove(&idx) {
                r.thumbs.remove(&idx);
            }
            if !clip.intersects(cell) {
                continue;
            }
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(cell.shrink2(Vec2::new(4.0, 0.0)), CornerRadius::same(8), pal.card_hov.gamma_multiply(0.6));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            p.rect_filled(img.translate(Vec2::new(0.0, 1.5)).expand(1.0), CornerRadius::same(3), Color32::from_black_alpha(50));
            p.rect_filled(img, CornerRadius::ZERO, Color32::from_rgb(pr, pg, pb));
            if let Some(tex) = r.thumbs.get(&idx) {
                rotate::paint_image(p, tex.id(), img, q, true);
            }
            if current {
                p.rect_stroke(img.expand(2.5), CornerRadius::same(4), Stroke::new(2.0_f32, pal.accent), egui::StrokeKind::Middle);
            }
            p.text(
                Pos2::new(cell.center().x, img.bottom() + 12.0),
                egui::Align2::CENTER_CENTER,
                (idx + 1).to_string(),
                egui::FontId::proportional(11.0),
                if current { pal.accent } else { pal.txt_dim },
            );
            if resp.clicked() {
                jump = Some(idx + 1);
            }
        }
    });
    if let Some(p) = jump {
        r.scroll_to = Some((p, 0.0));
        r.thumb_follow = p; // the list is already showing it
    }
    reqs
}

/// The Notes and highlights tab: everything marked in reading order, with
/// its text and note; click to jump to it, right-click (long-press) to write
/// a note or delete. Returns an edit to apply, and a note to open.
fn side_highlights(ui: &mut egui::Ui, pal: &Pal, r: &mut Reader, hls: &[PdfHighlight]) -> (Option<Edit>, Option<String>) {
    if hls.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            icon::draw(ui.painter(), Icon::Note, ir, pal.txt_dim.gamma_multiply(0.6));
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr("No notes or highlights yet")).color(pal.txt_dim).size(12.0));
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(tr("Drag over text with the marker, or tap the page with the note or text tool.")).color(pal.txt_dim.gamma_multiply(0.75)).size(11.0)).wrap());
        });
        return (None, None);
    }
    let mut sorted: Vec<&PdfHighlight> = hls.iter().collect();
    let top = |h: &PdfHighlight| h.rects.iter().map(|q| q.y).fold(f32::MAX, f32::min);
    sorted.sort_by(|a, b| a.page.cmp(&b.page).then(top(a).total_cmp(&top(b))));
    let (mut out, mut note) = (None, None);
    egui::ScrollArea::vertical().id_salt("hl-list").auto_shrink([false, false]).show(ui, |ui| {
        for h in sorted {
            // Black ink would vanish on the dark theme.
            let col = if h.color == TEXT_COLORS[0] { pal.txt_dim } else { parse_hex(&h.color) };
            let resp = egui::Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin { left: 12, right: 10, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let head = match h.kind {
                        MarkKind::Note => format!("{} · {}", trf!("Page {p}", p = h.page), tr("Note")),
                        MarkKind::Text => format!("{} · {}", trf!("Page {p}", p = h.page), tr("Text box")),
                        MarkKind::Highlight => trf!("Page {p}", p = h.page),
                    };
                    ui.label(egui::RichText::new(head).color(pal.txt_dim).size(10.5).strong());
                    if h.kind.is_highlight() {
                        let text = if h.text.is_empty() { tr("(highlight)").to_string() } else { h.text.clone() };
                        let color = if h.note.is_empty() { pal.txt } else { pal.txt_dim };
                        ui.add(egui::Label::new(egui::RichText::new(clip_chars(&text, 220)).color(color).size(12.0)).wrap());
                    }
                    if !h.note.is_empty() {
                        if h.kind.is_highlight() {
                            ui.add_space(3.0);
                        }
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            let ic = if h.kind == MarkKind::Text { Icon::Text } else { Icon::Note };
                            icon::draw(ui.painter(), ic, ir, if h.kind == MarkKind::Text { pal.txt_dim } else { col });
                            ui.add(egui::Label::new(egui::RichText::new(clip_chars(&h.note, 400)).color(pal.txt).size(12.0)).wrap());
                        });
                    }
                })
                .response;
            // colour bar on the left edge
            ui.painter().rect_filled(
                Rect::from_min_size(resp.rect.min + Vec2::new(0.0, 6.0), Vec2::new(3.5, resp.rect.height() - 12.0)),
                CornerRadius::same(2),
                col,
            );
            let resp = ui.interact(resp.rect, sid(("hl-item", &h.id)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_stroke(resp.rect, CornerRadius::same(8), Stroke::new(1.0_f32, col.gamma_multiply(0.8)), egui::StrokeKind::Inside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                let (_, h_pts) = r.pages.get(h.page.saturating_sub(1) as usize).and_then(|s| s.size_pts).unwrap_or(r.default_size);
                r.scroll_to = Some((h.page, (top(h) * h_pts).max(0.01)));
            }
            resp.context_menu(|ui| {
                let write = match h.kind {
                    MarkKind::Text => tr("Edit text"),
                    _ if h.note.is_empty() => tr("Add note"),
                    _ => tr("Edit note"),
                };
                if ui.button(write).clicked() {
                    note = Some(h.id.clone());
                    ui.close_menu();
                }
                let del = match h.kind {
                    MarkKind::Note => tr("Delete note"),
                    MarkKind::Text => tr("Delete text box"),
                    MarkKind::Highlight => tr("Delete highlight"),
                };
                if ui.button(del).clicked() {
                    out = Some(Edit::Remove(h.clone()));
                    ui.close_menu();
                }
            });
            ui.add_space(6.0);
        }
    });
    (out, note)
}

// ── Reader helpers ──────────────────────────────────────────────────────────

/// Render scale (physical px per point) for a page: the ideal scale, reduced
/// only as far as needed to respect the GPU's texture limit and the per-page
/// memory budget. Quantised so tiny float noise never triggers a re-render.
fn page_scale(w_pts: f32, h_pts: f32, ideal: f32, max_side: f32) -> f32 {
    let mut s = ideal.min(max_side / w_pts.max(1.0)).min(max_side / h_pts.max(1.0));
    let px = w_pts * h_pts * s * s;
    if px > MAX_PAGE_PIXELS {
        s *= (MAX_PAGE_PIXELS / px).sqrt();
    }
    (s * 1000.0).round() / 1000.0
}

/// Map a content-space y (scroll offset + `anchor`) laid out at zoom `old`
/// to its position at zoom `new`, returning the scroll offset that keeps it at
/// the same height in the viewport. Pages scale with zoom but the top pad and
/// inter-page gaps do not, so a flat multiply would drift deep in a long book.
fn remap_offset(r: &Reader, old: f32, new: f32, anchor: f32) -> f32 {
    if r.book {
        return ((r.scroll_offset + anchor) * (new / old) - anchor).max(0.0);
    }
    // In f64: hundreds of pages of f32 sums would be off by a point or so.
    let (old, new, anchor) = (old as f64, new as f64, anchor as f64);
    let (pad, gap) = (TOP_PAD as f64, PAGE_GAP as f64);
    let target = r.scroll_offset as f64 + anchor;
    let (mut y_old, mut y_new) = (pad, pad);
    let mut mapped = None;
    for i in 0..r.pages.len() {
        let h = r.shown_size(i).1 as f64;
        let (po, pn) = (h * old, h * new);
        if target < y_old + po {
            let frac = if po > 0.0 { (target - y_old).max(0.0) / po } else { 0.0 };
            mapped = Some(y_new + frac * pn);
            break;
        }
        if target < y_old + po + gap {
            mapped = Some(y_new + pn + (target - y_old - po)); // inside a fixed gap
            break;
        }
        y_old += po + gap;
        y_new += pn + gap;
    }
    let content_new = mapped.unwrap_or_else(|| target * (new / old));
    (content_new - anchor).max(0.0) as f32
}

/// Change the zoom keeping the content at `anchor` (px below the viewport
/// top) fixed on screen. Returns the scroll offset to force this frame.
/// Links in a PDF: underlined and tinted in this blue.
const LINK_BLUE: Color32 = Color32::from_rgb(37, 99, 235);
/// How far off a link (points) a tap on a phone still follows it.
const LINK_SLOP: f32 = 10.0;

/// Below this window width (points) a desktop window uses the touch layout…
const COMPACT_IN: f32 = 700.0;
/// …and above this one it goes back to the desktop layout.
const COMPACT_OUT: f32 = 760.0;

/// A zoom on its way: each frame covers part of what's left, the same share
/// of the way whatever the screen's refresh rate.
#[derive(Clone, Copy)]
struct ZoomGlide {
    to: f32,
    /// The spot of the view (from its top left) that stays put.
    at: Vec2,
    rate: f32,
    /// Going to what the fit asks for, which may change on the way.
    fit: bool,
}

impl ZoomGlide {
    /// The zoom after `dt` seconds more. Even steps in proportion, not in
    /// percent, are what looks even.
    fn next(&self, zoom: f32, dt: f32) -> f32 {
        let left = (self.to / zoom).ln();
        let now = left * (-dt.max(1e-4) * self.rate).exp();
        if now.abs() < 0.0004 {
            self.to
        } else {
            self.to * (-now).exp()
        }
    }
}

/// Send the zoom to `to`, gliding (at once in performance mode).
fn glide_to(r: &mut Reader, to: f32, at: Vec2, rate: f32, now: f64) {
    r.glide = Some(ZoomGlide { to: to.clamp(ZOOM_MIN, ZOOM_MAX), at, rate: if motion(1.0) > 0.0 { rate } else { f32::INFINITY }, fit: false });
    r.zoom_changed_at = now;
}

/// How far the pages could be scrolled last frame, if they're still drawn
/// the same size (a zoom moves the end).
fn held_max(r: &Reader) -> Option<Vec2> {
    r.scroll_max.filter(|(z, _)| (*z - r.zoom).abs() < 1e-4).map(|(_, m)| m)
}

/// One frame of the glide. Returns the scroll offset to force, if it moved.
fn glide_step(r: &mut Reader, view_w: f32, dt: f32, now: f64) -> Option<f32> {
    let g = r.glide?;
    let next = g.next(r.zoom, dt);
    if next == g.to {
        r.glide = None;
    }
    // Pages are drawn again from when the goal last changed, not from the
    // last frame of the way there.
    let since = r.zoom_changed_at;
    let off = zoom_to(r, next, g.at.y, g.at.x, view_w, now);
    r.zoom_changed_at = since;
    off
}

fn zoom_to(r: &mut Reader, new: f32, anchor: f32, anchor_x: f32, view_w: f32, now: f64) -> Option<f32> {
    let new = new.clamp(ZOOM_MIN, ZOOM_MAX);
    let old = r.zoom;
    if (new - old).abs() < 1e-4 {
        return None;
    }
    let off = remap_offset(r, old, new, anchor);
    if r.book {
        // The book layout places its spread itself; it keeps this spot put.
        if r.book_zoom.is_none() {
            r.book_zoom = Some((old, Vec2::new(anchor_x, anchor)));
        }
        r.zoom = new;
        r.zoom_changed_at = now;
        return Some(off);
    }
    // Sideways: pages sit centred in a column as wide as the view or the
    // widest page, whichever is wider. Keep the spot under the anchor fixed.
    if let Some((w, _)) = largest_page(r) {
        let left = |z: f32| ((view_w - w * z) / 2.0).max(0.0); // page's left edge in the column
        let x_pts = (r.scroll_x + anchor_x - left(old)) / old;
        let max_x = (w * new - view_w).max(0.0);
        r.force_x = Some((left(new) + x_pts * new - anchor_x).clamp(0.0, max_x));
    }
    r.zoom = new;
    r.zoom_changed_at = now;
    Some(off)
}

/// The next zoom level up or down: the neighbouring preset, or ×/÷1.2 past
/// the ends of the preset list.
fn step_zoom(zoom: f32, dir: i32) -> f32 {
    if dir > 0 {
        ZOOM_PRESETS.iter().copied().find(|&z| z > zoom + 0.01).unwrap_or(zoom * 1.2)
    } else {
        ZOOM_PRESETS.iter().rev().copied().find(|&z| z < zoom - 0.01).unwrap_or(zoom / 1.2)
    }
    .clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Zoom that fits the widest page across the viewport (and, for `Fit::Page`,
/// the tallest page within its height too).
fn fit_zoom(r: &Reader, fit: Fit, view: Vec2) -> Option<f32> {
    // The book layout fits the pages most of the book is made of: one
    // odd page (a table turned sideways, a smaller cover) would otherwise
    // shrink every spread to make room for its size.
    let (w, h) = if r.book { typical_page(r)? } else { largest_page(r)? };
    // In the book layout, a two-page spread fits as one.
    let w = if r.book && book_two(r, view) { 2.0 * w + book_gap(r) } else { w };
    Some(fit_size(w, h, fit, view))
}

/// The widest and the tallest page size, in points.
fn largest_page(r: &Reader) -> Option<(f32, f32)> {
    let (mut w, mut h) = (0.0f32, 0.0f32);
    for i in 0..r.pages.len() {
        let (pw, ph) = r.shown_size(i);
        w = w.max(pw);
        h = h.max(ph);
    }
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// The page size most pages have, in points (pages not measured yet count
/// as the document's default size).
fn typical_page(r: &Reader) -> Option<(f32, f32)> {
    let mut counts: HashMap<(i32, i32), u32> = HashMap::new();
    for i in 0..r.pages.len() {
        let (w, h) = r.shown_size(i);
        *counts.entry((w.round() as i32, h.round() as i32)).or_default() += 1;
    }
    let ((w, h), _) = counts.into_iter().max_by_key(|&(k, c)| (c, k))?;
    (w > 0 && h > 0).then_some((w as f32, h as f32))
}

/// The room left either side of a page that fits the view. A phone gives
/// its narrow screen to the page; a desktop window keeps a margin.
fn side_pad() -> f32 {
    if platform::is_mobile() {
        4.0
    } else {
        20.0
    }
}

fn fit_size(w: f32, h: f32, fit: Fit, view: Vec2) -> f32 {
    // Leave a margin either side (and room for the scrollbar).
    let zw = (view.x - 2.0 * side_pad()).max(80.0) / w;
    let z = match fit {
        Fit::Width => zw,
        Fit::Page => zw.min((view.y - 2.0 * TOP_PAD).max(80.0) / h),
    };
    z.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Book layout: show two pages side by side when the view is wide enough
/// that a whole spread is nearly as big as a whole single page would be.
fn book_two(r: &Reader, view: Vec2) -> bool {
    let Some((w, h)) = typical_page(r) else { return false };
    r.page_count > 2 && fit_size(2.0 * w + BOOK_GAP, h, Fit::Page, view) >= 0.9 * fit_size(w, h, Fit::Page, view)
}

/// Book layout: the first page (1-based) of the spread holding `page`. With
/// two pages side by side the cover stands alone, then 2–3, 4–5…, as in a
/// printed book.
fn spread_start(page: u32, two: bool) -> u32 {
    if !two || page <= 1 {
        page.max(1)
    } else {
        page - (page % 2)
    }
}

/// The pages of the spread starting at `first`.
fn spread_pages(first: u32, n: u32, two: bool) -> (u32, Option<u32>) {
    if !two || first == 1 || first >= n {
        (first, None)
    } else {
        (first, Some(first + 1))
    }
}

fn next_spread(first: u32, n: u32, two: bool) -> Option<u32> {
    let next = if !two || first == 1 { first + 1 } else { first + 2 };
    (next <= n).then_some(next)
}

fn prev_spread(first: u32, two: bool) -> Option<u32> {
    match first {
        0 | 1 => None,
        2 => Some(1),
        _ => Some(if two { first - 2 } else { first - 1 }),
    }
}

/// Book layout on a phone: how far in from either edge of the view a tap
/// turns the page. A strip under a thumb's width: a tap meant for the
/// page (to bring back the bars) rarely lands there.
fn turn_edge(view: Rect) -> f32 {
    (view.width() * 0.16).min(72.0)
}

/// Book layout: how far the spread is shifted sideways right now, by a
/// finger or by a page turn still sliding into place.
fn book_shift(r: &Reader, now: f64) -> f32 {
    if let Some(d) = r.book_drag {
        return d;
    }
    let _ = now;
    let eased = 1.0 - (1.0 - r.book_p).powi(3);
    r.book_slide0 * (1.0 - eased)
}

/// The book layout: one page at a time (two side by side on a wide view),
/// turned sideways by a swipe, a tap near either edge (phone), the arrow
/// keys, the wheel, or the arrows at the sides (desktop). Returns the page
/// view's rectangle.
#[allow(clippy::too_many_arguments)]
fn book_view(ui: &mut egui::Ui, f: &mut PageFrame, reader: &mut Reader, nav: &Nav, wheel: (Vec2, Vec2), forced_offset: Option<f32>, viewport: Rect, now: f64) -> Rect {
    let dt = ui.input(|i| i.unstable_dt).clamp(0.0, 1.0 / 30.0);
    reader.book_p = (reader.book_p + dt / TURN_SECS as f32).min(1.0);
    let n = reader.page_count;
    let zoom = f.zoom;
    let two = book_two(reader, viewport.size());
    let pts = |r: &Reader, p: u32| r.shown_size((p - 1) as usize);
    // The size of the spread starting at `first`, on screen.
    let spread_at = |r: &Reader, first: u32, zoom: f32| {
        let (a, b) = spread_pages(first, n, two);
        let (aw, ah) = pts(r, a);
        let (bw, bh) = b.map_or((0.0, 0.0), |b| pts(r, b));
        let gap = if b.is_some() { book_gap(r) } else { 0.0 };
        Vec2::new((aw + bw) * zoom + gap, ah.max(bh) * zoom)
    };
    let spread_size = |r: &Reader, first: u32| spread_at(r, first, zoom);

    let mut cur = spread_start(reader.current_page.clamp(1, n), two);
    let size = spread_size(reader, cur);
    let fits_x = size.x + 2.0 * side_pad() <= viewport.width() + 0.5;
    let fits_y = size.y + 2.0 * TOP_PAD <= viewport.height() + 0.5;
    // How far apart neighbouring spreads sit while sliding.
    let pitch = viewport.width().max(size.x + 2.0 * side_pad()) + 24.0;
    let mut forced = forced_offset;
    let mut turn = 0i32;

    // A zoom keeps the spot under the fingers (or the pointer) where it is.
    // The spread sits centred in the view, or a margin in from the edge of
    // a scrolled area once it's bigger than the view.
    let mut force_x = None;
    let pan = std::mem::take(&mut reader.book_pan);
    if let Some((old, at)) = reader.book_zoom.take() {
        let before = spread_at(reader, cur, old);
        let edge = |view: f32, len: f32, pad: f32| ((view - len) / 2.0).max(pad);
        let (vw, vh) = (viewport.width(), viewport.height());
        let k = zoom / old;
        let x = edge(vw, size.x, side_pad()) + (reader.scroll_x + at.x - edge(vw, before.x, side_pad())) * k - at.x - pan.x;
        let y = edge(vh, size.y, TOP_PAD) + (reader.scroll_offset + at.y - edge(vh, before.y, TOP_PAD)) * k - at.y - pan.y;
        force_x = Some(x.clamp(0.0, (size.x + 2.0 * side_pad() - vw).max(0.0)));
        forced = Some(y.clamp(0.0, (size.y + 2.0 * TOP_PAD - vh).max(0.0)));
    }

    // A jump (contents, page box, Home/End, find, a link) shows that page's
    // spread; one spread over slides there like a turn.
    if let Some((target, y_pts)) = reader.scroll_to.take() {
        let t = spread_start(target.clamp(1, n), two);
        if Some(t) == next_spread(cur, n, two) {
            turn = 1;
        } else if Some(t) == prev_spread(cur, two) {
            turn = -1;
        } else {
            cur = t;
        }
        // A spot inside the page lands a third of the way down the view.
        forced = Some(if y_pts > 0.0 { (TOP_PAD + y_pts * zoom - viewport.height() * 0.3).max(0.0) } else { 0.0 });
    }

    // A page taller than the view scrolls first; at its top or bottom edge
    // the next push turns the page.
    let max_off = (size.y + 2.0 * TOP_PAD - viewport.height()).max(0.0);
    let at_top = reader.scroll_offset <= 1.0;
    let at_bottom = reader.scroll_offset >= max_off - 1.0;
    // Going back from the top of a page lands at the bottom of the one
    // before, so reading backwards stays continuous.
    let mut back_to_bottom = false;

    // Keyboard: ←/→ always turn; the other keys scroll a page taller than
    // the view, and turn once its edge is reached.
    match nav.goto {
        Some(Goto::Prev) => turn = -1,
        Some(Goto::Next) => turn = 1,
        _ => {}
    }
    let mut scroll_delta = nav.delta;
    if (nav.delta > 0.0 && at_bottom) || (nav.delta < 0.0 && at_top) {
        turn = if nav.delta > 0.0 { 1 } else { -1 };
        back_to_bottom = !fits_y && turn < 0;
        scroll_delta = 0.0;
    }

    // Mouse wheel: every notch turns one page, once the page's edge is in
    // view (a page taller than the view scrolls first). Trackpad: one turn
    // per swipe of the fingers; a swipe that scrolled within a tall page
    // doesn't turn it. Neither counts the glide that follows.
    let (mut notches, mut pad) = wheel;
    // A high-resolution wheel (an MX Master, its thumb wheel) or a trackpad
    // through X11 sends fractions of a notch, many to a gesture. Turning a
    // page on each raced through the book; they count like trackpad travel
    // instead: one turn per gesture. A plain wheel's whole notches still
    // turn a page each.
    if notches.x.fract() != 0.0 || notches.y.fract() != 0.0 {
        pad += notches * 50.0;
        notches = Vec2::ZERO;
    }
    // Only over the page itself: not through settings or a menu in front.
    if ui.rect_contains_pointer(viewport) {
        let n = notches.y + if fits_x { notches.x } else { 0.0 };
        if n < 0.0 && at_bottom {
            turn = 1;
        } else if n > 0.0 && at_top {
            turn = -1;
            back_to_bottom = !fits_y;
        }
        if pad != Vec2::ZERO {
            if now - reader.book_wheel_at > 0.25 {
                reader.book_wheel = 0.0;
                reader.book_wheel_used = false;
            }
            reader.book_wheel_at = now;
            let edge = (pad.y < 0.0 && at_bottom) || (pad.y > 0.0 && at_top);
            if pad.y != 0.0 && !edge {
                reader.book_wheel_used = true;
            }
            reader.book_wheel += if edge { pad.y } else { 0.0 } + if fits_x { pad.x } else { 0.0 };
            if !reader.book_wheel_used && reader.book_wheel.abs() >= 50.0 {
                turn = if reader.book_wheel < 0.0 { 1 } else { -1 };
                back_to_bottom = !fits_y && turn < 0;
                reader.book_wheel_used = true;
            }
        }
    }

    // Swipe: in Move mode the spread follows a sideways drag; let go past a
    // fifth of the way (or with a flick) and the page turns.
    let (down, origin, pos, vel, multi) =
        ui.input(|i| (i.pointer.primary_down(), i.pointer.press_origin(), i.pointer.interact_pos(), i.pointer.velocity(), i.multi_touch().is_some()));
    // Where the finger went down and came up this frame, if it did: egui
    // forgets the press position the moment the finger lifts.
    let (pressed_at, released_at) = ui.input(|i| {
        let (mut pr, mut rl) = (None, None);
        for e in &i.events {
            if let egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } = e {
                if *pressed {
                    pr = Some(*pos);
                } else {
                    rl = Some(*pos);
                }
            }
        }
        (pr, rl)
    });
    let has_prev = prev_spread(cur, two).is_some();
    let has_next = next_spread(cur, n, two).is_some();
    // Zoomed in, a sideways drag moves about the page; one that starts with
    // the page's edge already in view swipes on to the next page (or back).
    // Not zoomed, both edges are always in view.
    let max_x = (size.x + 2.0 * side_pad() - viewport.width()).max(0.0);
    if pressed_at.is_some() {
        reader.book_edge = (reader.scroll_x <= 1.0, reader.scroll_x >= max_x - 1.0);
    }
    let edge_ok = |dx: f32, e: (bool, bool)| (dx > 0.0 && e.0) || (dx < 0.0 && e.1);
    let mut swiped = false;
    if !down && released_at.is_none() {
        reader.book_pinched = false;
    }
    if multi || reader.book_pinched || reader.touch_sel.is_some() {
        // A second finger means a pinch: put the spread back, never turn,
        // not even by the finger still down once the other one lifts.
        reader.book_pinched = down || released_at.is_none();
        reader.book_press = None;
        if reader.book_drag.take().is_some() {
            reader.book_slide0 = 0.0;
        }
    } else if down && f.tool == ReaderTool::Pan {
        reader.book_press = origin.filter(|o| viewport.contains(*o));
        if let (Some(o), Some(p)) = (origin.filter(|o| viewport.contains(*o)), pos) {
            let d = p - o;
            let starts = d.x.abs() > 12.0 && d.x.abs() > d.y.abs() * 1.2 && edge_ok(d.x, reader.book_edge);
            if reader.book_drag.is_none() && starts {
                // Follow the finger from where it went down, so a quick
                // swipe noticed late still counts its whole length.
                reader.book_drag_from = book_shift(reader, now);
            }
            if reader.book_drag.is_some() || starts {
                let mut shift = reader.book_drag_from + d.x;
                // Past the first or last page the spread only gives a little.
                if (shift > 0.0 && !has_prev) || (shift < 0.0 && !has_next) {
                    shift *= 0.3;
                }
                reader.book_drag = Some(shift);
                if vel.x != 0.0 {
                    reader.book_vel = vel.x;
                }
            }
        }
    } else if let Some(shift) = reader.book_drag.take() {
        let v = reader.book_vel;
        reader.book_vel = 0.0;
        let far = viewport.width() * 0.2;
        if shift < 0.0 && has_next && (shift < -far || v < -350.0) {
            turn = 1;
        } else if shift > 0.0 && has_prev && (shift > far || v > 350.0) {
            turn = -1;
        }
        swiped = turn != 0;
        // Slide on from where the finger left the spread.
        reader.book_slide0 = shift;
        reader.book_t0 = now;
        reader.book_p = 0.0;
        reader.book_press = None;
    } else if let (Some(o), Some(p)) = (pressed_at.or(reader.book_press.take()), released_at) {
        // A flick so quick that no frame saw the finger move (or even down):
        // judge it by where it went down and where it came up.
        reader.book_press = None;
        if viewport.contains(o) && f.tool == ReaderTool::Pan {
            let d = p - o;
            if d.x.abs() > 60.0 && d.x.abs() > d.y.abs() * 1.2 && edge_ok(d.x, reader.book_edge) {
                swiped = true;
                if d.x < 0.0 && has_next {
                    turn = 1;
                } else if d.x > 0.0 && has_prev {
                    turn = -1;
                }
            }
        }
    }

    // Turn: the new spread starts where it sat beside the old one and
    // slides into place.
    let mut turned = false;
    let target = match turn {
        1 => next_spread(cur, n, two),
        -1 => prev_spread(cur, two),
        _ => None,
    };
    let mut turn_x = None;
    if let Some(t) = target {
        let shift = book_shift(reader, now);
        reader.book_drag = None;
        // Zoomed in, the next page shows from its left edge and the one
        // before from its right, as they sat beside this one; the slide
        // makes up for the view moving there, so nothing jumps.
        let wide = spread_size(reader, t).x + 2.0 * side_pad() - viewport.width();
        let x = if wide <= 0.0 || turn > 0 { 0.0 } else { wide };
        turn_x = Some(x);
        let moved = x - reader.scroll_x;
        reader.book_slide0 = if crate::app::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) { 0.0 } else { shift + turn as f32 * pitch + moved };
        reader.book_t0 = now;
        reader.book_p = 0.0;
        reader.book_stop_glide = true;
        reader.last_scroll_at = now; // shows the page number
        cur = t;
        turned = true;
        // A swipe on a zoomed page keeps its height, so the slide doesn't
        // jump; other turns start at the top.
        if forced.is_none() && !(swiped && !fits_x) {
            forced = Some(0.0);
        }
    }
    reader.current_page = cur;

    let size = spread_size(reader, cur);
    if turned && back_to_bottom {
        forced = Some((size.y + 2.0 * TOP_PAD - viewport.height()).max(0.0));
    }
    let content = Vec2::new(viewport.width().max(size.x + 2.0 * side_pad()), viewport.height().max(size.y + 2.0 * TOP_PAD));
    let mut area = egui::ScrollArea::both()
        .id_salt("book-pages")
        .auto_shrink([false, false])
        .drag_to_scroll(f.tool == ReaderTool::Pan && reader.book_drag.is_none() && !multi && !reader.book_pinched && reader.touch_sel.is_none())
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    if let Some(off) = forced {
        area = area.vertical_scroll_offset(off);
    }
    if let Some(x) = turn_x {
        area = area.horizontal_scroll_offset(x.min((content.x - viewport.width()).max(0.0)));
    } else if let Some(x) = force_x {
        area = area.horizontal_scroll_offset(x);
    }
    let shift = book_shift(reader, now);
    let out = area.show(ui, |ui| {
        if scroll_delta != 0.0 {
            ui.scroll_with_delta(Vec2::new(0.0, -scroll_delta));
        }
        let (crect, _) = ui.allocate_exact_size(content, Sense::hover());
        f.clip = ui.clip_rect();
        // The spreads either side are rendered ahead of time.
        f.prefetch_zone = f.clip.expand2(Vec2::new(pitch, 0.0));
        f.keep_zone = Rect::EVERYTHING;
        // Zoomed in, a tap near the edge is reading there: it doesn't turn.
        f.turn_zones = (f.mobile && fits_x).then_some(viewport);
        // The neighbours wait just off screen, a pitch away: past the
        // spread's edges even zoomed in, ready for a swipe from there.
        let (prev, next) = (prev_spread(cur, two), next_spread(cur, n, two));
        for (first, dx) in [(Some(cur), shift), (prev, shift - pitch), (next, shift + pitch)] {
            let Some(first) = first else { continue };
            let s = spread_size(reader, first);
            let top = crect.top() + ((crect.height() - s.y) / 2.0).max(TOP_PAD);
            let mut x = crect.center().x - s.x / 2.0 + dx;
            let (a, b) = spread_pages(first, n, two);
            // A flowing book's spread is one sheet: one shadow under both
            // pages (each page's own would mark a fold between them).
            if !f.page_shadow && f.sheet_shadow {
                let sheet = Rect::from_min_size(Pos2::new(x, top), s);
                ui.painter().rect_filled(sheet.translate(Vec2::new(0.0, 1.5)).expand(1.0), CornerRadius::same(3), Color32::from_black_alpha(46));
            }
            for page in std::iter::once(a).chain(b) {
                let (w, h) = pts(reader, page);
                let rect = Rect::from_min_size(Pos2::new(x, top + (s.y - h * zoom) / 2.0), Vec2::new(w * zoom, h * zoom));
                x += w * zoom + book_gap(reader);
                let resp = ui.interact(rect, egui::Id::new(("book-page", page)), page_sense(f.tool));
                draw_page(ui, f, reader, page - 1, rect, resp);
            }
        }
    });
    reader.scroll_offset = out.state.offset.y;
    reader.scroll_x = out.state.offset.x;

    // Release bitmaps of pages well away from the open spread.
    for (i, slot) in reader.pages.iter_mut().enumerate() {
        let p = i as u32 + 1;
        if p + 2 < cur || p > cur + 3 {
            slot.drop_bitmap();
        }
    }
    // Desktop: an arrow on either side, to turn with the mouse. They float
    // above the pages so a page zoomed under them can't take their clicks.
    // Like the full-screen bar they keep out of the way: each shows while
    // the cursor is near its side, for a moment when the book layout opens,
    // and (touch, where nothing hovers) after a tap on the page until the
    // next one.
    if !f.mobile {
        let pal = f.pal;
        let ctx = ui.ctx().clone();
        let pointer = if f.touch { None } else { ctx.input(|i| i.pointer.hover_pos()) };
        let fresh = book_arrows_fresh(&ctx, now);
        for (dir, ok) in [(-1, prev_spread(cur, two).is_some()), (1, next_spread(cur, n, two).is_some())] {
            let id = egui::Id::new(("book-arrow", dir));
            let near = pointer.is_some_and(|p| {
                let band = (viewport.width() * 0.2).clamp(60.0, 140.0);
                p.y > viewport.top() && p.y < viewport.bottom() && if dir < 0 { p.x < viewport.left() + band } else { p.x > viewport.right() - band }
            });
            let t = ctx.animate_bool_with_time(id.with("t"), ok && (near || fresh || f.peek), motion(0.18));
            if t <= 0.0 {
                continue;
            }
            // Slides in from its edge as it fades in.
            let x = if dir < 0 { viewport.left() + 30.0 - (1.0 - t) * 24.0 } else { viewport.right() - 30.0 + (1.0 - t) * 24.0 };
            let at = Pos2::new(x, viewport.center().y) - Vec2::splat(20.0);
            let clicked = egui::Area::new(id)
                .order(egui::Order::Middle)
                .fixed_pos(at)
                .show(&ctx, |ui| {
                    ui.set_opacity(t);
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                    let p = ui.painter();
                    let a = if resp.hovered() { 1.0 } else { 0.6 };
                    p.circle_filled(r.center(), 20.0, if resp.hovered() { pal.card_hov } else { pal.panel.gamma_multiply(0.92) });
                    p.circle_stroke(r.center(), 20.0, Stroke::new(1.0_f32, pal.border.gamma_multiply(a)));
                    let ic = if dir < 0 { Icon::Back } else { Icon::ChevronRight };
                    icon::draw(p, ic, r.shrink(11.0), pal.txt.gamma_multiply(a));
                    let label = if dir < 0 { tr("Previous page") } else { tr("Next page") };
                    resp.on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                })
                .inner;
            if clicked && ok {
                f.turn = dir;
            }
        }
    }

    // A tap near an edge (phone) or an arrow turns the page next frame.
    if f.turn != 0 {
        let t = if f.turn > 0 { next_spread(cur, n, two) } else { prev_spread(cur, two) };
        if let Some(t) = t {
            reader.scroll_to = Some((t, 0.0));
        }
        f.turn = 0;
        ui.ctx().request_repaint();
    }
    if reader.book_drag.is_some() || reader.book_p < 1.0 {
        ui.ctx().request_repaint();
    }
    out.inner_rect
}

/// Whether the book layout opened (or the document did) less than two
/// seconds ago, so its arrows show for a moment to say where they are.
fn book_arrows_fresh(ctx: &egui::Context, now: f64) -> bool {
    let key = egui::Id::new("book-arrows-since");
    let pass = ctx.cumulative_pass_nr();
    let (start, last) = ctx.data(|d| d.get_temp::<(f64, u64)>(key)).unwrap_or((now, 0));
    // Not drawn for a few passes: the book layout was away.
    let start = if last + 3 < pass { now } else { start };
    ctx.data_mut(|d| d.insert_temp(key, (start, pass)));
    let fresh = now - start < 2.0;
    if fresh {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    fresh
}

/// Keyboard navigation for the page view: arrows scroll a little, PgUp/PgDn
/// and Space a screenful, Home/End jump to the ends, ←/→ turn the page.
fn read_nav(ctx: &egui::Context, view_h: f32) -> Nav {
    ctx.input(|i| {
        let mut nav = Nav::default();
        if i.modifiers.command || i.modifiers.alt {
            return nav;
        }
        let screen = (view_h * 0.9).max(40.0);
        if i.key_pressed(egui::Key::ArrowDown) {
            nav.delta += 60.0;
        }
        if i.key_pressed(egui::Key::ArrowUp) {
            nav.delta -= 60.0;
        }
        if i.key_pressed(egui::Key::PageDown) || (i.key_pressed(egui::Key::Space) && !i.modifiers.shift) {
            nav.delta += screen;
        }
        if i.key_pressed(egui::Key::PageUp) || (i.key_pressed(egui::Key::Space) && i.modifiers.shift) {
            nav.delta -= screen;
        }
        if i.key_pressed(egui::Key::Home) {
            nav.goto = Some(Goto::First);
        } else if i.key_pressed(egui::Key::End) {
            nav.goto = Some(Goto::Last);
        } else if i.key_pressed(egui::Key::ArrowLeft) {
            nav.goto = Some(Goto::Prev);
        } else if i.key_pressed(egui::Key::ArrowRight) {
            nav.goto = Some(Goto::Next);
        }
        nav
    })
    .with_volume_buttons()
}

impl Nav {
    /// The phone's volume buttons, when they turn pages (down is forward).
    fn with_volume_buttons(mut self) -> Self {
        if self.goto.is_none() {
            let turns = platform::take_volume_turns();
            if turns != 0 {
                self.goto = Some(if turns > 0 { Goto::Next } else { Goto::Prev });
            }
        }
        self
    }
}

/// Send the find box's text to the worker as a new search.
fn start_search(worker: &Worker, r: &mut Reader) {
    let f = &mut r.find;
    f.gen += 1;
    f.sent = f.query.clone();
    f.hits.clear();
    f.current = None;
    f.done = f.sent.trim().is_empty();
    worker.send(Req::Search { path: r.path.clone(), query: f.sent.clone(), gen: f.gen });
}

/// Move to the next (`dir` > 0) or previous match, wrapping around.
fn find_step(r: &mut Reader, dir: i32) {
    let n = r.find.hits.len();
    if n == 0 {
        return;
    }
    r.find.current = Some(match r.find.current {
        Some(c) if dir > 0 => (c + 1) % n,
        Some(c) => (c + n - 1) % n,
        None if dir > 0 => 0,
        None => n - 1,
    });
    jump_to_hit(r);
}

/// Scroll so the current match is in view.
fn jump_to_hit(r: &mut Reader) {
    if let Some((page, rects)) = r.find.current.and_then(|c| r.find.hits.get(c)) {
        let y = rects.first().map(|q| q.1).unwrap_or(0.0).max(0.01);
        r.scroll_to = Some((page + 1, y));
    }
}

fn close_find(worker: &Worker, r: &mut Reader) {
    worker.send(Req::Search { path: r.path.clone(), query: String::new(), gen: r.find.gen + 1 });
    r.find.open = false;
    r.find.hits.clear();
    r.find.current = None;
    r.find.sent.clear();
    r.find.query.clear();
    r.find.gen += 1; // ignore results still in flight
}

/// Whether `h` is the highlight described by (0-based `page`, `rects`), within
/// the rounding a round-trip through a PDF file introduces.
/// Whether a mark read from the file is this one. A text box matches by
/// where it starts (the file's box may be a little wider: see
/// `Doc::save_with_highlights`).
fn same_mark(h: &PdfHighlight, m: &crate::pdf::Mark) -> bool {
    if h.kind != m.kind {
        return false;
    }
    match (h.kind, h.rects.first(), m.rects.first()) {
        (MarkKind::Text, Some(a), Some(b)) => h.page == m.page + 1 && (a.x - b[0]).abs() < 0.003 && (a.y - b[1]).abs() < 0.003,
        _ => same_highlight(h, m.page, &m.rects),
    }
}

fn same_highlight(h: &PdfHighlight, page: u32, rects: &[[f32; 4]]) -> bool {
    h.page == page + 1
        && h.rects.len() == rects.len()
        && h.rects.iter().zip(rects).all(|(a, b)| {
            (a.x - b[0]).abs() < 0.003 && (a.y - b[1]).abs() < 0.003 && (a.w - b[2]).abs() < 0.003 && (a.h - b[3]).abs() < 0.003
        })
}

/// Whether two paths name the same file.
fn same_file(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

// ── helpers ─────────────────────────────────────────────────────────────────

fn setup_style(ctx: &egui::Context, pal: &Pal, dark: bool) {
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.override_text_color = Some(pal.txt);
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.panel;
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.extreme_bg_color = pal.card;
    visuals.widgets.inactive.bg_fill = pal.card;
    visuals.widgets.hovered.bg_fill = pal.card_hov;
    visuals.widgets.active.bg_fill = pal.card_hov;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.selection.bg_fill = pal.accent.gamma_multiply(0.35);
    ctx.set_visuals(visuals);
    // Ctrl +/-/0 should zoom the page only, not egui's whole-UI scale factor.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Development aid (debug builds only): with `FOLIO_SCREENSHOT=out.png` set,
/// capture the window once it has settled (`FOLIO_SCREENSHOT_DELAY` seconds,
/// default 3), save it, and quit — so UI changes can be checked visually.
#[cfg(debug_assertions)]
fn debug_screenshot(ctx: &egui::Context) {
    let Some(out) = std::env::var_os("FOLIO_SCREENSHOT") else { return };
    let delay: f64 = std::env::var("FOLIO_SCREENSHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0);
    let requested = egui::Id::new("debug-screenshot-requested");
    let time = ctx.input(|i| i.time);
    let shot = ctx.input(|i| {
        i.raw.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    if let Some(img) = shot {
        let [w, h] = img.size;
        let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
        if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
            let _ = buf.save(&out);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    } else if time >= delay && !ctx.data(|d| d.get_temp::<bool>(requested).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(requested, true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
}

/// Decode the embedded wordmark. Mipmapped, since it is drawn well below its
/// stored resolution (which keeps it sharp on HiDPI screens).
fn load_logo(ctx: &egui::Context) -> Option<TextureHandle> {
    let img = image::load_from_memory(include_bytes!("../assets/logo/wordmark.png")).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let color = ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
    let opts = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    Some(ctx.load_texture("folio-wordmark", color, opts))
}

fn upload(ctx: &egui::Context, name: &str, img: ColorImage) -> TextureHandle {
    ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
}

fn color_picker(ui: &mut egui::Ui, pal: &Pal, current: &mut String) {
    ui.horizontal_wrapped(|ui| {
        for c in accent::topic_colors(pal) {
            let sel = current == c;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 11.0, parse_hex(c));
            if sel {
                ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(2.0_f32, pal.txt));
            }
            if resp.clicked() {
                *current = c.to_string();
            }
        }
    });
}

/// Group glyphs (in reading order) into text lines. A glyph joins the current
/// line when their vertical extents overlap by more than half the smaller
/// height, *or* when either box's vertical centre lies inside the other's
/// extent. The centre test is essential: pdfium gives space glyphs a
/// zero-height box sitting on the baseline, which has no overlap with the
/// letters' band — without it every space would start a new line, and a
/// selection would render as disconnected words rather than whole sentences.
fn build_lines(chars: &[CharBox]) -> Vec<LineBox> {
    let mut lines: Vec<LineBox> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let (mut top, mut bottom) = (chars[i].y, chars[i].y + chars[i].h);
        let (mut left, mut right) = (chars[i].x, chars[i].x + chars[i].w);
        i += 1;
        while i < chars.len() {
            let c = &chars[i];
            let (c_top, c_bottom) = (c.y, c.y + c.h);
            let c_center = (c_top + c_bottom) * 0.5;
            let line_center = (top + bottom) * 0.5;
            let overlap = bottom.min(c_bottom) - top.max(c_top);
            let min_h = (bottom - top).min(c.h).max(1.0);
            let joins = overlap > 0.5 * min_h
                || (c_center >= top && c_center <= bottom)
                || (line_center >= c_top && line_center <= c_bottom);
            if joins {
                top = top.min(c_top);
                bottom = bottom.max(c_bottom);
                left = left.min(c.x);
                right = right.max(c.x + c.w);
                i += 1;
            } else {
                break;
            }
        }
        lines.push(LineBox { start, end: i, top, bottom, left, right });
    }
    lines
}

/// Distance from `p` to the closed interval `[lo, hi]` (0 when inside).
fn axis_dist(lo: f32, hi: f32, p: f32) -> f32 {
    if p < lo {
        lo - p
    } else if p > hi {
        p - hi
    } else {
        0.0
    }
}

/// The line best matching a page-point position: vertical distance dominates
/// (so we land on the right row), horizontal distance breaks ties — which lets
/// multiple columns or same-height lines resolve by which one the pointer is in.
fn line_at(lines: &[LineBox], px: f32, py: f32) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut best_key = (f32::MAX, f32::MAX);
    for (i, l) in lines.iter().enumerate() {
        let key = (axis_dist(l.top, l.bottom, py), axis_dist(l.left, l.right, px));
        if key.0 < best_key.0 || (key.0 == best_key.0 && key.1 < best_key.1) {
            best_key = key;
            best = Some(i);
        }
    }
    best
}

/// Nearest glyph to a page-point position, restricted to its line (word/line select).
fn char_at(chars: &[CharBox], lines: &[LineBox], px: f32, py: f32) -> Option<usize> {
    let li = line_at(lines, px, py)?;
    let line = lines[li];
    let mut best = line.start;
    let mut best_d = f32::MAX;
    for i in line.start..line.end {
        let c = &chars[i];
        let d = (c.x + c.w * 0.5 - px).abs();
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    Some(best)
}

/// Caret index (0..=len) nearest a page-point position. Snaps to the best line,
/// then to the glyph boundary nearest the pointer within that line — dragging
/// past the last glyph selects to the line's end, like a real editor.
fn caret_at(chars: &[CharBox], lines: &[LineBox], px: f32, py: f32) -> usize {
    let Some(li) = line_at(lines, px, py) else { return 0 };
    let line = lines[li];
    for i in line.start..line.end {
        let c = &chars[i];
        if px < c.x + c.w * 0.5 {
            return i;
        }
    }
    line.end
}

/// Half-open caret range `[lo, hi)` covering the word (a run of non-whitespace
/// glyphs on one line) that contains glyph `i`.
fn word_range(chars: &[CharBox], i: usize) -> (usize, usize) {
    if i >= chars.len() {
        return (chars.len(), chars.len());
    }
    if chars[i].ch.is_whitespace() {
        return (i, i + 1);
    }
    let same_line = |a: &CharBox, b: &CharBox| (a.y - b.y).abs() < a.h.max(b.h) * 0.6;
    let mut lo = i;
    while lo > 0 && !chars[lo - 1].ch.is_whitespace() && same_line(&chars[lo - 1], &chars[lo]) {
        lo -= 1;
    }
    let mut hi = i;
    while hi + 1 < chars.len() && !chars[hi + 1].ch.is_whitespace() && same_line(&chars[hi], &chars[hi + 1]) {
        hi += 1;
    }
    (lo, hi + 1)
}

/// Half-open caret range `[lo, hi)` for the whole line that contains glyph `i`.
fn line_range(lines: &[LineBox], i: usize) -> (usize, usize) {
    for l in lines {
        if i >= l.start && i < l.end {
            return (l.start, l.end);
        }
    }
    (i, i + 1)
}

/// Selection rectangles (page points) for the half-open caret range `[a, b)`:
/// one uniform-height row per intersected text line, spanning from the first to
/// the last selected glyph on that line. Uniform rows avoid the ragged, glyph-
/// hugging boxes that read as "generic" — this is the Okular/Poppler look.
/// The page (1-based) that word `w` is on, from where each page starts.
fn page_of_word(anchors: &[u32], w: u32) -> u32 {
    anchors.iter().rposition(|&x| x <= w).map_or(1, |i| i as u32 + 1)
}

/// In an EPUB, the word on the line nearest `y` (page points), for a note
/// or a text box to stay by when the book flows anew.
fn word_near(slot: &PageSlot, y: f32) -> Option<[u32; 2]> {
    let (chars, words) = (slot.chars.as_ref()?, slot.words.as_ref()?);
    let i = (0..chars.len().min(words.len())).min_by(|&a, &b| {
        let d = |c: &CharBox| (c.y + c.h / 2.0 - y).abs();
        d(&chars[a]).total_cmp(&d(&chars[b]))
    })?;
    Some([words[i], words[i]])
}

/// A flowing book's marks as drawn now: a highlight covers its words on
/// every page they reach (a page whose text hasn't arrived yet shows it
/// once it has); a note or a text box sits by its word, at that line.
fn flow_marks(r: &Reader, marks: Vec<PdfHighlight>) -> Vec<PdfHighlight> {
    let mut out = Vec::with_capacity(marks.len());
    for h in marks {
        let Some([a, b]) = h.words.filter(|_| !r.anchors.is_empty()) else {
            out.push(h);
            continue;
        };
        let first = page_of_word(&r.anchors, a);
        if h.kind != MarkKind::Highlight {
            let mut m = PdfHighlight { page: first, ..h };
            let slot = r.pages.get(first as usize - 1);
            if let (Some(slot), Some(rect)) = (slot, m.rects.first_mut()) {
                if let (Some(chars), Some(words), Some((_, ph))) = (&slot.chars, &slot.words, slot.size_pts) {
                    if let Some(c) = words.iter().position(|&w| w == a).and_then(|i| chars.get(i)) {
                        rect.y = (c.y / ph).clamp(0.0, (1.0 - rect.h).max(0.0));
                    }
                }
            }
            out.push(m);
            continue;
        }
        let last = page_of_word(&r.anchors, b);
        for page in first..=last.min(r.page_count) {
            let Some(slot) = r.pages.get(page as usize - 1) else { continue };
            let (Some(chars), Some(words), Some((pw, ph))) = (&slot.chars, &slot.words, slot.size_pts) else { continue };
            let Some(lo) = words.iter().position(|&w| w >= a) else { continue };
            let hi = words.iter().rposition(|&w| w <= b).map_or(0, |i| i + 1);
            if lo >= hi {
                continue;
            }
            let lines = slot.lines.clone().unwrap_or_else(|| build_lines(chars));
            let rects = selection_rects(chars, &lines, lo, hi)
                .into_iter()
                .map(|(x0, y0, x1, y1)| HighlightRect { x: x0 / pw, y: y0 / ph, w: (x1 - x0) / pw, h: (y1 - y0) / ph })
                .collect();
            out.push(PdfHighlight { page, rects, ..h.clone() });
        }
    }
    out
}

/// The text between two carets on a page → a highlight in normalised page
/// coordinates (and, in an EPUB, the words it covers).
fn text_mark(slot: &PageSlot, (w, h): (f32, f32), page: u32, a: usize, b: usize, color: &str) -> PdfHighlight {
    let chars = slot.chars.as_deref().unwrap_or_default();
    let lines = slot.lines.as_deref().unwrap_or_default();
    PdfHighlight {
        id: uuid::Uuid::new_v4().to_string(),
        words: slot.words.as_ref().and_then(|w| {
            let (lo, hi) = (a.min(b), a.max(b).min(w.len()));
            (lo < hi).then(|| [w[lo], w[hi - 1]])
        }),
        page,
        rects: selection_rects(chars, lines, a, b)
            .into_iter()
            .map(|(x0, y0, x1, y1)| HighlightRect { x: x0 / w, y: y0 / h, w: (x1 - x0) / w, h: (y1 - y0) / h })
            .collect(),
        color: color.to_string(),
        text: selection_text(chars, a, b).split_whitespace().collect::<Vec<_>>().join(" "),
        ..Default::default()
    }
}

fn selection_rects(chars: &[CharBox], lines: &[LineBox], a: usize, b: usize) -> Vec<(f32, f32, f32, f32)> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let hi = hi.min(chars.len());
    if lo >= hi {
        return vec![];
    }
    let mut rects = Vec::new();
    for l in lines {
        let s = l.start.max(lo);
        let e = l.end.min(hi);
        if s >= e {
            continue;
        }
        // Walk the line's selected glyphs, merging them into a single row and
        // filling the small gaps between words. A gap wider than a couple of line
        // heights is treated as a column gutter (or table cell break): flush the
        // current run and start a new rect, so two columns never fuse into one bar.
        let gutter = (l.bottom - l.top).max(1.0) * 2.0;
        let mut cur: Option<(f32, f32)> = None; // (x0, x1) of the run in progress
        let mut prev_right = f32::MIN;
        for c in &chars[s..e] {
            let (cl, cr) = (c.x, c.x + c.w);
            cur = match cur {
                Some((x0, x1)) if cl - prev_right <= gutter => Some((x0.min(cl), x1.max(cr))),
                Some((x0, x1)) => {
                    if x1 > x0 {
                        rects.push((x0, l.top, x1, l.bottom));
                    }
                    Some((cl, cr))
                }
                None => Some((cl, cr)),
            };
            prev_right = prev_right.max(cr);
        }
        if let Some((x0, x1)) = cur {
            if x1 > x0 {
                rects.push((x0, l.top, x1, l.bottom));
            }
        }
    }
    rects
}

/// Text for the half-open caret range `[a, b)`, inserting newlines between lines.
fn selection_text(chars: &[CharBox], a: usize, b: usize) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let hi = hi.min(chars.len());
    if lo >= hi {
        return String::new();
    }
    let mut s = String::new();
    let mut last_y = chars[lo].y;
    for c in &chars[lo..hi] {
        if (c.y - last_y).abs() > c.h * 0.6 {
            s.push('\n');
        }
        s.push(c.ch);
        last_y = c.y;
    }
    s
}

fn merge_into(dst: &mut AppData, src: AppData) {
    for t in src.topics {
        if !dst.topics.iter().any(|x| x.id == t.id) {
            dst.topics.push(t);
        }
    }
    for t in src.tags {
        if !dst.tags.iter().any(|x| x.id == t.id) {
            dst.tags.push(t);
        }
    }
    for p in src.pdfs {
        if !dst.pdfs.iter().any(|x| x.path == p.path) {
            dst.pdfs.push(p);
        }
    }
    for (k, v) in src.highlights {
        dst.highlights.entry(k).or_insert(v);
    }
    dst.mend_topic_tree();
}

/// "9 PDFs · 2 topics · 1 tag", with singular and plural right.
fn library_counts(d: &AppData) -> String {
    let (p, t, g) = (d.pdfs.len(), d.topics.len(), d.tags.len());
    let p = if p == 1 { trf!("{n} document", n = p) } else { trf!("{n} documents", n = p) };
    let t = if t == 1 { trf!("{n} topic", n = t) } else { trf!("{n} topics", n = t) };
    let g = if g == 1 { trf!("{n} tag", n = g) } else { trf!("{n} tags", n = g) };
    format!("{p} · {t} · {g}")
}

fn fmt_size(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1_048_576 {
        format!("{} KB", b / 1024)
    } else {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    }
}

/// What a click on a Drive document row means.
#[cfg(feature = "drive")]
enum RowAct {
    None,
    Open,
    Save,
}

/// One document row in the Drive picker: a hoverable, clickable card with a PDF
/// glyph, name and size. Left-click opens; right-click offers open / save.
#[cfg(feature = "drive")]
fn drive_row(ui: &mut egui::Ui, pal: Pal, f: &crate::drive::DriveFile) -> RowAct {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(8), pal.card_hov);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let g = Rect::from_min_size(Pos2::new(rect.left() + 8.0, rect.center().y - 10.0), Vec2::splat(20.0));
    icon::draw(ui.painter(), Icon::File, g, pal.accent);
    // Size first, so the name can be shortened to the space left of it.
    let size_left = if f.size > 0 {
        ui.painter()
            .text(Pos2::new(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, fmt_size(f.size), egui::FontId::proportional(11.0), pal.txt_dim)
            .left()
    } else {
        rect.right()
    };
    let font = egui::FontId::proportional(13.0);
    let name = fit_text(ui.painter(), &f.name, &font, size_left - (g.right() + 12.0) - 12.0);
    ui.painter().text(Pos2::new(g.right() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, name, font, pal.txt);
    let mut act = if resp.clicked() { RowAct::Open } else { RowAct::None };
    resp.context_menu(|ui| {
        if ui.button(tr("Open")).clicked() {
            act = RowAct::Open;
            ui.close_menu();
        }
        if ui.button(tr("Save to device…")).clicked() {
            act = RowAct::Save;
            ui.close_menu();
        }
    });
    act
}

/// Accent for destructive actions.
const DANGER: Color32 = Color32::from_rgb(0xd0, 0x4f, 0x4f);

/// A button showing "Aa", small or big: the EPUB type size down or up.
fn aa_button(ui: &mut egui::Ui, pal: &Pal, big: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), pal.card_hov);
    }
    paint_aa(ui.painter(), rect, big, pal.txt);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "Aa" in `rect`: small for a smaller type size, big for a bigger one.
fn paint_aa(p: &egui::Painter, rect: Rect, big: bool, color: Color32) {
    let size = rect.height() * if big { 0.72 } else { 0.46 };
    p.text(rect.center() + Vec2::new(0.0, rect.height() * 0.04), egui::Align2::CENTER_CENTER, "Aa", egui::FontId::proportional(size), color);
}

/// Multiplier on wheel / trackpad scrolling (egui's default felt sluggish).
const SCROLL_SPEED: f32 = 1.8;
const DIALOG_W: f32 = 360.0;

/// Dim everything behind a modal dialog and swallow clicks meant for it.
/// Returns true when the dimmed area is clicked (which dismisses the dialog).
/// A language choice as shown in menus: each language in its own words.
fn lang_name(code: &str) -> &'static str {
    match code {
        "en" => "English",
        "es" => "Español",
        "pt" => "Português",
        _ => tr("System"),
    }
}

fn backdrop(ctx: &egui::Context, id: &str) -> bool {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            let t = mobile::appear(ctx, id, 0.18);
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((110.0 * t) as u8));
            resp.clicked()
        })
        .inner
}

/// A centred, fixed-width modal dialog drawn above `backdrop`.
fn dialog(ctx: &egui::Context, pal: &Pal, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    if platform::is_mobile() {
        // Phones: a sheet from the bottom, above the keyboard.
        mobile::sheet_frame(ctx, pal, id, |ui| {
            ui.add_space(2.0);
            add(ui);
        });
        return;
    }
    egui::Window::new(id)
        .id(egui::Id::new(id))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(
            egui::Frame::new()
                .fill(pal.panel)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(18))
                .shadow(egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(80) }),
        )
        .show(ctx, |ui| {
            ui.set_width(DIALOG_W);
            add(ui);
        });
}

/// Library or Lab, in the title bar: two words, the page on screen
/// underlined. Returns the choice when it changes (true: the Lab).
fn view_switch(ui: &mut egui::Ui, pal: &Pal, lab: bool) -> Option<bool> {
    let font = egui::FontId::proportional(13.5);
    let bottom = ui.max_rect().bottom();
    let mut out = None;
    ui.spacing_mut().item_spacing.x = 4.0;
    for (i, label) in [tr("Library"), tr("Lab")].into_iter().enumerate() {
        if i == 1 {
            // A short rule between the two.
            let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover());
            ui.painter().vline(r.center().x, r.center().y - 7.0..=r.center().y + 7.0, Stroke::new(1.0_f32, pal.border));
        }
        let on = (i == 1) == lab;
        let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.txt).size().x + 16.0;
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
        let c = if on || resp.hovered() { pal.txt } else { pal.txt_dim };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, font.clone(), c);
        if on {
            let y = bottom.max(r.bottom() + 2.0) - 1.0;
            ui.painter().hline(r.left() + 6.0..=r.right() - 6.0, y, Stroke::new(2.0_f32, pal.accent));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
            out = Some(i == 1);
        }
    }
    out
}

/// Dialog heading: a tinted icon beside a title and optional explanation,
/// both wrapping within the dialog width.
fn dialog_header(ui: &mut egui::Ui, pal: &Pal, ic: Icon, accent: Color32, title: &str, detail: Option<&str>) {
    ui.horizontal_top(|ui| {
        let (bg, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        ui.painter().rect_filled(bg, CornerRadius::same(9), accent.gamma_multiply(0.16));
        icon::draw(ui.painter(), ic, bg.shrink(7.0), accent);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(title).color(pal.txt).size(15.0).strong()).wrap());
            if let Some(d) = detail {
                ui.add(egui::Label::new(egui::RichText::new(d).color(pal.txt_dim).size(12.5)).wrap());
            }
        });
    });
    ui.add_space(14.0);
}

/// Right-aligned "Cancel" + primary button row. Enter triggers the primary
/// action (when enabled — but never a destructive one, which needs a
/// deliberate click) and Escape cancels. Returns `(confirmed, cancelled)`.
fn dialog_buttons(ui: &mut egui::Ui, pal: &Pal, primary: &str, enabled: bool, danger: bool) -> (bool, bool) {
    dialog_buttons_ex(ui, pal, primary, enabled, danger, true)
}

/// `dialog_buttons`, where Enter confirms only if `enter_ok` (not while
/// writing several lines).
fn dialog_buttons_ex(ui: &mut egui::Ui, pal: &Pal, primary: &str, enabled: bool, danger: bool, enter_ok: bool) -> (bool, bool) {
    ui.add_space(16.0);
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let mut ok = enabled && enter && enter_ok && !danger;
    let mut cancel = esc;
    let (fill, text) = if danger { (DANGER, Color32::WHITE) } else { (pal.accent, pal.on_accent) };
    if platform::is_mobile() {
        // Two equal, finger-sized buttons across the sheet.
        let w = ((ui.available_width() - 10.0) / 2.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let cancel_btn = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt).size(16.0)).fill(pal.card).corner_radius(CornerRadius::same(12));
            if ui.add_sized(Vec2::new(w, 48.0), cancel_btn).clicked() {
                cancel = true;
            }
            let btn = egui::Button::new(egui::RichText::new(primary).color(text).size(16.0).strong()).fill(fill).corner_radius(CornerRadius::same(12));
            if ui.add_enabled_ui(enabled, |ui| ui.add_sized(Vec2::new(w, 48.0), btn)).inner.clicked() {
                ok = true;
            }
        });
        return (ok, cancel);
    }
    // A fixed-height row: a centred right-to-left layout would otherwise
    // stretch to all the height the window offers.
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let btn = egui::Button::new(egui::RichText::new(primary).color(text).strong())
            .fill(fill)
            .min_size(Vec2::new(84.0, 30.0))
            .corner_radius(CornerRadius::same(7));
        if ui.add_enabled(enabled, btn).clicked() {
            ok = true;
        }
        let cancel_btn = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt))
            .min_size(Vec2::new(84.0, 30.0))
            .corner_radius(CornerRadius::same(7));
        if ui.add(cancel_btn).clicked() {
            cancel = true;
        }
    });
    (ok, cancel)
}

/// Where a cover of `size` goes in its placeholder, and which part of it
/// shows, never stretched. A page about the placeholder's shape (A4, Letter)
/// fills it, losing a sliver of margin; any other (slides, square or very tall
/// pages) is shown whole, centred, at least `pad` from every edge.
fn fit_cover(size: Vec2, area: Rect, pad: f32) -> (Rect, Rect) {
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let size = size.max(Vec2::splat(1.0));
    // Over 1: the page is wider than the placeholder.
    let k = (size.x / size.y) / (area.width() / area.height());
    if (0.8..=1.25).contains(&k) {
        let shown = Vec2::new((1.0 / k).min(1.0), k.min(1.0));
        return (area, Rect::from_center_size(whole.center(), shown));
    }
    let room = area.shrink(pad);
    let s = (room.width() / size.x).min(room.height() / size.y);
    (Rect::from_center_size(area.center(), size * s), whole)
}

/// Draw a cover in its placeholder, on a plain background if it doesn't fill it.
fn paint_cover(p: &egui::Painter, tex: &TextureHandle, area: Rect, pad: f32, radius: CornerRadius, pal: &Pal) {
    let (page, uv) = fit_cover(tex.size_vec2(), area, pad);
    let radius = if page == area {
        radius
    } else {
        p.rect_filled(area, radius, pal.page_bg);
        CornerRadius::same(2)
    };
    p.add(egui::epaint::RectShape::filled(page, radius, Color32::WHITE).with_texture(tex.id(), uv));
}

/// Shorten `s` with a trailing "…" so it fits in `max_w` points when drawn in
/// `font` — measured, unlike a character count, so wide letters or CJK text
/// never spill out of their box. Layouts are cached by egui, so repeating this
/// every frame is cheap.
fn fit_text(p: &egui::Painter, s: &str, font: &egui::FontId, max_w: f32) -> String {
    // Always one line: a newline (some file names and PDF titles have them)
    // would otherwise break the label and run it into whatever is below.
    let s = &one_line(s);
    let width = |t: String| p.layout_no_wrap(t, font.clone(), Color32::WHITE).size().x;
    if width(s.to_string()) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    // Largest prefix that fits together with the ellipsis.
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>().trim_end().to_string() + "…";
        if width(t) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
}

/// A row in a drop-down menu: an icon, the label, and the keyboard shortcut
/// (dim, on the right). The row tints on hover and the icon takes the accent.
fn menu_item(ui: &mut egui::Ui, pal: &Pal, ic: Icon, label: &str, shortcut: Option<&str>) -> egui::Response {
    menu_item_tinted(ui, pal, ic, label, shortcut, None)
}

/// `menu_item` in a colour of its own (red for removing, gold for adding).
fn menu_item_tinted(ui: &mut egui::Ui, pal: &Pal, ic: Icon, label: &str, shortcut: Option<&str>, tint: Option<Color32>) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
    let hov = resp.hovered();
    let p = ui.painter();
    if hov {
        p.rect_filled(rect, CornerRadius::same(6), pal.card_hov);
    }
    let ir = Rect::from_center_size(Pos2::new(rect.left() + 17.0, rect.center().y), Vec2::splat(17.0));
    icon::draw(p, ic, ir, tint.unwrap_or(if hov { pal.accent } else { pal.txt_dim }));
    let sc_font = egui::FontId::proportional(11.5);
    let sc_w = shortcut.map_or(0.0, |s| p.layout_no_wrap(s.to_string(), sc_font.clone(), pal.txt_dim).size().x + 16.0);
    let font = egui::FontId::proportional(13.5);
    let label_w = (rect.width() - 36.0 - sc_w - 8.0).max(20.0);
    p.text(Pos2::new(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, fit_text(p, label, &font, label_w), font, tint.unwrap_or(pal.txt));
    if let Some(s) = shortcut {
        p.text(rect.right_center() - Vec2::new(10.0, 0.0), egui::Align2::RIGHT_CENTER, s, sc_font, pal.txt_dim.gamma_multiply(0.8));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small heading over a group of menu rows.
fn menu_heading(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    let font = egui::FontId::proportional(10.5);
    let p = ui.painter();
    p.text(Pos2::new(r.left() + 10.0, r.center().y + 1.0), egui::Align2::LEFT_CENTER, fit_text(p, &text.to_uppercase(), &font, r.width() - 20.0), font, pal.txt_dim);
}

/// The entries that have sub-entries in a document's contents: folding all
/// of them leaves only the top level showing.
fn outline_branches(items: &[OutlineItem]) -> HashSet<usize> {
    items.windows(2).enumerate().filter(|(_, w)| w[1].level > w[0].level).map(|(i, _)| i).collect()
}

/// "Move into" for a topic: the top level, then every topic it may go into
/// (not itself, its own subtopics, or where it already is), as a tree.
/// Returns the one picked: `Some(None)` for the top level.
fn move_menu(ui: &mut egui::Ui, pal: &Pal, data: &AppData, t: &Topic) -> Option<Option<String>> {
    let inside = data.topic_home_subtree(&t.id);
    let mut picked = None;
    let row = |ui: &mut egui::Ui, depth: usize, ic: Icon, tint: Color32, label: &str, enabled: bool| -> bool {
        let w = ui.available_width().max(200.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), if enabled { Sense::click() } else { Sense::hover() });
        let p = ui.painter();
        if enabled && resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(5), pal.card_hov);
        }
        let x = rect.left() + 8.0 + depth.min(6) as f32 * 14.0;
        let a = if enabled { 1.0 } else { 0.4 };
        icon::draw(p, ic, Rect::from_center_size(Pos2::new(x + 7.0, rect.center().y), Vec2::splat(14.0)), tint.gamma_multiply(a));
        let font = egui::FontId::proportional(13.0);
        let text = fit_text(p, label, &font, (rect.right() - x - 30.0).max(20.0));
        p.text(Pos2::new(x + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, pal.txt.gamma_multiply(a));
        enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    };
    if row(ui, 0, Icon::Library, pal.txt_dim, tr("Top level"), t.parent.is_some()) {
        picked = Some(None);
    }
    for r in data.topic_tree(false) {
        if inside.contains(&r.id) {
            continue;
        }
        let Some(dest) = data.topic(&r.id) else { continue };
        let here = t.parent.as_deref() == Some(r.id.as_str());
        if row(ui, r.depth, Icon::Folder, parse_hex(&dest.color), &dest.name, !here) {
            picked = Some(Some(r.id.clone()));
        }
    }
    picked
}

/// A menu row that turns on and off: an icon in the item's colour (a
/// topic's folder, a tag), its name, and a check box on the right.
fn menu_check(ui: &mut egui::Ui, pal: &Pal, ic: Icon, color: Color32, label: &str, on: bool) -> egui::Response {
    menu_check_in(ui, pal, ic, color, label, on, 0)
}

/// `menu_check`, stepped in `depth` levels (a subtopic under its topic).
fn menu_check_in(ui: &mut egui::Ui, pal: &Pal, ic: Icon, color: Color32, label: &str, on: bool, depth: usize) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let hov = resp.hovered();
    let p = ui.painter();
    if hov {
        p.rect_filled(rect, CornerRadius::same(6), pal.card_hov);
    }
    let left = rect.left() + depth.min(6) as f32 * 14.0;
    icon::draw(p, ic, Rect::from_center_size(Pos2::new(left + 17.0, rect.center().y), Vec2::splat(16.0)), color);
    // The box: filled gold with a drawn check when on, an outline when off.
    let bx = Rect::from_center_size(Pos2::new(rect.right() - 18.0, rect.center().y), Vec2::splat(16.0));
    if on {
        p.rect_filled(bx, CornerRadius::same(4), pal.accent);
        let pts = [bx.left_center() + Vec2::new(3.5, 0.5), bx.center_bottom() + Vec2::new(-1.5, -4.0), bx.right_top() + Vec2::new(-3.5, 4.5)];
        p.line_segment([pts[0], pts[1]], Stroke::new(2.0_f32, pal.on_accent));
        p.line_segment([pts[1], pts[2]], Stroke::new(2.0_f32, pal.on_accent));
    } else {
        p.rect_stroke(bx, CornerRadius::same(4), Stroke::new(1.3_f32, if hov { pal.txt_dim } else { pal.border }), egui::StrokeKind::Inside);
    }
    let font = egui::FontId::proportional(13.5);
    let label_w = (bx.left() - left - 36.0 - 8.0).max(20.0);
    let shown = fit_text(p, label, &font, label_w);
    let elided = shown != one_line(label);
    p.text(Pos2::new(left + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, shown, font, if on { pal.txt } else { pal.txt.gamma_multiply(0.85) });
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if elided { resp.on_hover_text(label) } else { resp }
}

/// A hairline between groups of menu rows.
fn menu_rule(ui: &mut egui::Ui, pal: &Pal) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment([Pos2::new(r.left() + 8.0, r.center().y), Pos2::new(r.right() - 8.0, r.center().y)], Stroke::new(1.0_f32, pal.border));
}

/// A name made safe to use as a file name on any system: no path or
/// reserved characters, no leading or trailing dots and spaces.
fn file_stem_for(name: &str) -> String {
    let cleaned: String = one_line(name)
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c })
        .collect();
    cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace()).chars().take(150).collect()
}

/// Whether `path` is Folio's own cached copy (a Drive download), not a
/// file the user keeps.
fn is_cached_copy(path: &str) -> bool {
    #[cfg(feature = "drive")]
    {
        std::path::Path::new(path).starts_with(crate::drive::cache_dir())
    }
    #[cfg(not(feature = "drive"))]
    {
        let _ = path;
        false
    }
}

/// A just-added card: a gold outline that breathes, and a band of light
/// that sweeps across the cover twice. It fades out after `FRESH_SECS`.
fn draw_shine(ui: &egui::Ui, pal: &Pal, rect: Rect, cover: Rect, t: f32) {
    let ease = |x: f32| x.clamp(0.0, 1.0);
    let env = ease(t / 0.25) * ease((FRESH_SECS as f32 - t) / 1.2);
    let pulse = 0.8 + 0.2 * (t * std::f32::consts::TAU / 1.4).cos();
    let p = ui.painter();
    p.rect_stroke(rect.expand(1.0), CornerRadius::same(11), Stroke::new(2.5_f32, pal.accent.gamma_multiply(env * pulse)), egui::StrokeKind::Outside);
    p.rect_stroke(rect.expand(4.0), CornerRadius::same(14), Stroke::new(3.0_f32, pal.accent.gamma_multiply(0.3 * env * pulse)), egui::StrokeKind::Outside);
    // Two sweeps of light across the cover.
    for start in [0.15_f32, 1.9] {
        let k = (t - start) / 1.1;
        if !(0.0..=1.0).contains(&k) {
            continue;
        }
        let k = k * k * (3.0 - 2.0 * k);
        let band = cover.width() * 0.35;
        let skew = cover.height() * 0.45;
        let x = cover.left() - band - skew + k * (cover.width() + 2.0 * band + skew);
        let clip = p.with_clip_rect(cover.shrink(1.0));
        clip.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x + skew, cover.top()),
                Pos2::new(x + skew + band, cover.top()),
                Pos2::new(x + band, cover.bottom()),
                Pos2::new(x, cover.bottom()),
            ],
            // Gold, so it shows on white covers as well as dark ones.
            pal.accent.gamma_multiply(0.38 * env),
            Stroke::NONE,
        ));
    }
    ui.ctx().request_repaint();
}

#[cfg_attr(not(feature = "drive"), allow(dead_code))]
fn elide(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{t}…")
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;

    /// Walk every spread forwards, then backwards, and check each page is
    /// shown exactly once and the walk comes back to the cover.
    fn walk(n: u32, two: bool) -> Vec<(u32, Option<u32>)> {
        let mut out = Vec::new();
        let mut cur = Some(1);
        while let Some(c) = cur {
            assert_eq!(spread_start(c, two), c, "a spread starts on its own first page");
            out.push(spread_pages(c, n, two));
            cur = next_spread(c, n, two);
        }
        let mut back = spread_start(n, two);
        let mut steps = 1;
        while let Some(p) = prev_spread(back, two) {
            back = p;
            steps += 1;
        }
        assert_eq!(back, 1);
        assert_eq!(steps, out.len(), "back and forth visit the same spreads");
        out
    }

    #[test]
    fn covers_keep_their_shape() {
        let area = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(141.4, 200.0));
        for size in [(595.0, 842.0), (612.0, 792.0), (1600.0, 900.0), (400.0, 300.0), (500.0, 500.0), (200.0, 900.0)] {
            let (page, uv) = fit_cover(Vec2::new(size.0, size.1), area, 10.0);
            let shown = (uv.width() * size.0) / (uv.height() * size.1);
            assert!((page.width() / page.height() - shown).abs() < 0.01, "{size:?} is stretched");
            let fills = size.0 < 620.0 && size.1 > 790.0 && size.1 < 850.0;
            assert_eq!(page == area, fills, "{size:?}");
            assert!(fills || area.shrink(9.9).contains_rect(page), "{size:?} has no padding");
        }
    }

    /// The zoom's glide gets there, never past it, at the same pace at any
    /// refresh rate.
    #[test]
    fn zoom_glides_evenly() {
        let run = |from: f32, to: f32, fps: f32, secs: f32| {
            let g = ZoomGlide { to, at: Vec2::ZERO, rate: GLIDE_STEP, fit: false };
            let mut z = from;
            for _ in 0..(secs * fps).round() as usize {
                let n = g.next(z, 1.0 / fps);
                assert!((n - z) * (to - from) >= 0.0 && (to - n) * (to - from) >= 0.0);
                z = n;
            }
            z
        };
        assert!((run(1.0, 2.0, 60.0, 0.1) - run(1.0, 2.0, 120.0, 0.1)).abs() < 1e-3);
        assert_eq!(run(1.0, 2.0, 60.0, 0.6), 2.0);
        assert_eq!(run(4.0, 0.5, 60.0, 0.8), 0.5);
        let g = ZoomGlide { to: 2.0, at: Vec2::ZERO, rate: f32::INFINITY, fit: false };
        assert_eq!(g.next(1.0, 1.0 / 60.0), 2.0);
    }

    #[test]
    fn single_pages() {
        assert_eq!(walk(3, false), vec![(1, None), (2, None), (3, None)]);
        assert_eq!(walk(1, false), vec![(1, None)]);
    }

    #[test]
    fn spreads_keep_the_cover_alone() {
        assert_eq!(walk(5, true), vec![(1, None), (2, Some(3)), (4, Some(5))]);
        // An even count ends on a page alone.
        assert_eq!(walk(6, true), vec![(1, None), (2, Some(3)), (4, Some(5)), (6, None)]);
        assert_eq!(walk(2, true), vec![(1, None), (2, None)]);
    }

    #[test]
    fn any_page_finds_its_spread() {
        assert_eq!(spread_start(3, true), 2);
        assert_eq!(spread_start(4, true), 4);
        assert_eq!(spread_start(1, true), 1);
        assert_eq!(spread_start(7, false), 7);
        assert_eq!(spread_start(0, false), 1);
    }
}
