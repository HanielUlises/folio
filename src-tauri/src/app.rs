//! Folio — native egui application.

use crate::engine::{self, MatchRects, Req, Res, SaveHighlight, Worker};
use crate::icon::{self, Icon};
use crate::model::*;
use crate::pdf::{CharBox, OutlineItem};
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
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::light(),
            "sepia" => Self::sepia(),
            _ => Self::dark(),
        }
    }

    /// Whether a theme name wants egui's dark base visuals.
    fn is_dark(name: &str) -> bool {
        !matches!(name, "light" | "sepia")
    }
}

const COVER_W: u32 = 300;

// ── Reader layout & rendering ───────────────────────────────────────────────
const ZOOM_MIN: f32 = 0.25;
const ZOOM_MAX: f32 = 6.0;
/// Space above the first page and between pages, in points. The page column's
/// layout, jump-to-page and zoom anchoring all rely on these exact values.
const TOP_PAD: f32 = 12.0;
const PAGE_GAP: f32 = 10.0;
/// After a zoom change, pages keep showing their (stretched) old bitmap until
/// the zoom has been still this long, then re-render once at the final size —
/// instead of rendering every intermediate step of a pinch or wheel zoom.
const RERENDER_DELAY: f64 = 0.16;
/// Upper bound on one page bitmap (pixels). Beyond this, very high zoom on a
/// HiDPI screen is rendered slightly below native resolution rather than
/// allocating hundreds of megabytes per page.
const MAX_PAGE_PIXELS: f32 = 24_000_000.0;
/// Zoom presets offered in the toolbar menu (100% = one pixel per point).
const ZOOM_PRESETS: &[f32] = &[0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

#[derive(Clone, PartialEq)]
enum Filter {
    All,
    Unsorted,
    Topic(String),
    Tag(String),
}

enum View {
    Library,
    Reader,
}

/// The active pointer modality in the reader. Following the ISOTYPE idea, each
/// mode is a single clear pictogram rather than a hidden modifier: the hand
/// drags the page, the I-beam selects text, the marker selects and highlights.
#[derive(Clone, Copy, PartialEq)]
enum ReaderTool {
    Pan,       // drag to move the page; no text selection
    Select,    // drag to select text
    Highlight, // drag to select text and highlight it in one gesture
}

/// How the "All PDFs" view arranges cards.
#[derive(Clone, Copy, PartialEq)]
enum LibLayout {
    Grouped, // sectioned by topic, ISOTYPE-style folders
    Flat,    // every PDF in one grid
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
    lines: Option<Vec<LineBox>>,
    chars_requested: bool,
}

impl Default for PageSlot {
    fn default() -> Self {
        Self {
            size_pts: None,
            texture: None,
            rendered_scale: -1.0,
            requested_scale: -1.0,
            chars: None,
            lines: None,
            chars_requested: false,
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

/// Zoom that tracks the window size until the user zooms by hand.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Width,
    Page,
}

/// A reversible change to the document's highlights.
#[derive(Clone)]
enum Edit {
    Add(PdfHighlight),
    Remove(PdfHighlight),
}

impl Edit {
    fn inverse(&self) -> Edit {
        match self {
            Edit::Add(h) => Edit::Remove(h.clone()),
            Edit::Remove(h) => Edit::Add(h.clone()),
        }
    }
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
    zoom: f32, // pixels per point
    pages: Vec<PageSlot>,
    current_page: u32,
    hl_color: String,
    selection: Option<Selection>,
    open_failed: Option<String>,
    scroll_offset: f32, // last vertical scroll offset, for zoom-to-cursor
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
    zoom_changed_at: f64,
    /// Page to return to once page sizes are known (restored position).
    restore_page: Option<u32>,
    viewport: Vec2,
    saving: bool,
    /// Counts highlight edits; `saved_seq` is the count a save in flight
    /// captured, so edits made during the save keep the document unsaved.
    edit_seq: u64,
    saved_seq: u64,
    find: Find,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

pub struct Folio {
    worker: Worker,
    engine_err: Option<String>,
    data: AppData,
    pal: Pal,
    view: View,
    filter: Filter,
    search: String,
    covers: HashMap<String, Cover>,
    reader: Option<Reader>,

    // simple modal state
    show_new_topic: bool,
    show_new_tag: bool,
    edit_name: String,
    edit_color: String,
    /// When creating a topic from a PDF's menu, assign it to this PDF on create.
    pending_topic_pdf: Option<String>,
    toast: Option<(String, f64)>,
    // library layout customization
    card_w: f32,
    show_sidebar: bool,
    show_outline: bool, // reader: table-of-contents panel
    lib_layout: LibLayout,
    show_topics: bool, // sidebar: topics section expanded
    show_tags: bool,   // sidebar: tags section expanded
    drag_topic: Option<usize>, // sidebar: index of the topic being dragged to reorder
    drag_pdf: Option<String>,  // library: id of the PDF card being dragged to reorder
    confirm_delete_topic: Option<String>, // topic id awaiting delete confirmation
    #[cfg(feature = "drive")]
    drive: crate::drive::DriveState,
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
}

impl Folio {
    pub fn new(cc: &eframe::CreationContext<'_>, startup_open: Option<std::path::PathBuf>) -> Self {
        let mut data = AppData::load();
        if data.theme.is_empty() {
            data.theme = "dark".to_string();
        }
        let pal = Pal::from_name(&data.theme);
        setup_style(&cc.egui_ctx, &pal, Pal::is_dark(&data.theme));
        let worker = Worker::spawn(cc.egui_ctx.clone());
        // verify existence for the "missing" badge
        for p in &mut data.pdfs {
            p.exists = std::path::Path::new(&p.path).exists();
        }
        Self {
            worker,
            engine_err: None,
            data,
            pal,
            view: View::Library,
            filter: Filter::All,
            search: String::new(),
            covers: HashMap::new(),
            reader: None,
            show_new_topic: false,
            show_new_tag: false,
            edit_name: String::new(),
            edit_color: PALETTE[0].to_string(),
            pending_topic_pdf: None,
            toast: None,
            card_w: 156.0,
            show_sidebar: true,
            show_outline: true,
            lib_layout: LibLayout::Grouped,
            show_topics: true,
            show_tags: true,
            drag_topic: None,
            drag_pdf: None,
            confirm_delete_topic: None,
            #[cfg(feature = "drive")]
            drive: crate::drive::DriveState::new(),
            #[cfg(target_os = "linux")]
            pinch: crate::pinch::PinchListener::spawn(cc.egui_ctx.clone()),
            #[cfg(target_os = "linux")]
            pinch_factor: 1.0,
            startup_open,
            last_title: String::new(),
        }
    }

    /// Switch to a named theme ("dark" | "light" | "sepia") and persist it.
    fn set_theme(&mut self, ctx: &egui::Context, name: &str) {
        if self.data.theme == name {
            return;
        }
        self.data.theme = name.to_string();
        self.pal = Pal::from_name(name);
        setup_style(ctx, &self.pal, Pal::is_dark(name));
        self.save();
    }

    fn save(&self) {
        self.data.save();
    }

    fn toast(&mut self, ctx: &egui::Context, msg: &str) {
        self.toast_for(ctx, msg, 2.2);
    }

    fn toast_for(&mut self, ctx: &egui::Context, msg: &str, secs: f64) {
        self.toast = Some((msg.to_string(), ctx.input(|i| i.time) + secs));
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
        egui::Window::new("drive-picker")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size([520.0, 460.0])
            .min_width(380.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0_f32, pal.border)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
                // ── Header: logo + title + account ────────────────────────────
                ui.horizontal(|ui| {
                    let (lr, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    icon::draw_drive(ui.painter(), lr, true);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Google Drive").color(pal.txt).size(15.0).strong());
                        let sub = match &self.drive.status {
                            Status::Connected(email) => format!("Signed in as {email}"),
                            _ => "Select a PDF to open".to_string(),
                        };
                        ui.label(egui::RichText::new(sub).color(pal.txt_dim).size(11.0));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let acct = icon::button(ui, Icon::Account, 24.0, pal.txt_dim, pal.card_hov).on_hover_text("Account");
                        let popup_id = ui.make_persistent_id("drive-account-menu");
                        if acct.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(popup_id));
                        }
                        egui::popup_below_widget(ui, popup_id, &acct, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                            ui.set_min_width(160.0);
                            if ui.button("Switch account…").clicked() {
                                switch = true;
                            }
                            if ui.button("Disconnect").clicked() {
                                disconnect = true;
                            }
                        });
                    });
                });
                if let Status::Error(e) = &self.drive.status {
                    ui.add_space(4.0);
                    ui.colored_label(Color32::from_rgb(0xd9, 0x65, 0x65), egui::RichText::new(e.clone()).size(11.0));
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
                        ui.label(egui::RichText::new("Loading your PDFs…").color(pal.txt_dim).size(12.0));
                    });
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(340.0).show(ui, |ui| {
                        // Quick access: recently opened documents.
                        if !self.drive.recents.is_empty() {
                            ui.label(egui::RichText::new("RECENT").color(pal.txt_dim).size(10.0).strong());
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
                                ui.label(egui::RichText::new("Browse hasn't loaded — press Refresh.").color(pal.txt_dim).size(12.0));
                            });
                        } else {
                            ui.label(egui::RichText::new(format!("ALL · {} document(s)", self.drive.files.len())).color(pal.txt_dim).size(10.0).strong());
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
                    if ui.add_enabled(!self.drive.is_busy(), egui::Button::new("Refresh")).clicked() {
                        refresh = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
            });

        if disconnect {
            self.drive.disconnect();
            self.toast(ctx, "Disconnected from Google Drive");
        } else if switch {
            // Forget the current account and re-run consent (with the account
            // chooser); the picker closes and reopens via the top-bar logo.
            self.drive.disconnect();
            self.drive.connect();
        } else if refresh {
            self.drive.browse();
        }
        if let Some(f) = open_file {
            // Download in the background so the loading animation can spin.
            self.drive.start_download(f);
        }
        if let Some(f) = save_file {
            // Save a Drive PDF to a location the user chooses on this device.
            if let Some(dest) = rfd::FileDialog::new().set_file_name(&f.name).add_filter("PDF", &["pdf"]).save_file() {
                self.toast(ctx, "Saving…");
                match self.drive.fetch_to_cache(&f) {
                    Ok(cache) => match std::fs::copy(&cache, &dest) {
                        Ok(_) => {
                            self.drive.note_opened(&f);
                            self.toast(ctx, "Saved to device");
                        }
                        Err(e) => self.drive.status = Status::Error(e.to_string()),
                    },
                    Err(e) => self.drive.status = Status::Error(e),
                }
            }
        }
        if close {
            self.drive.browsing = false;
        }
    }

    fn filtered_pdfs(&self) -> Vec<PdfEntry> {
        let q = self.search.to_lowercase();
        self.data
            .pdfs
            .iter()
            .filter(|p| match &self.filter {
                Filter::All => true,
                Filter::Unsorted => p.topic_ids.is_empty(),
                Filter::Topic(id) => p.in_topic(id),
                Filter::Tag(id) => p.tag_ids.iter().any(|t| t == id),
            })
            .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    fn add_pdfs(&mut self, ctx: &egui::Context, paths: Vec<std::path::PathBuf>) {
        let mut added = 0;
        let mut dup = 0;
        for path in paths {
            let ps = path.to_string_lossy().to_string();
            if self.data.pdfs.iter().any(|p| p.path == ps) {
                dup += 1;
                continue;
            }
            let entry = self.new_entry(&path);
            self.data.pdfs.push(entry);
            added += 1;
        }
        if added > 0 {
            self.save();
        }
        let msg = match (added, dup) {
            (0, 0) => None,
            (0, d) => Some(format!("Already in library ({d} skipped)")),
            (a, 0) => Some(format!("Added {a} PDF{}", if a == 1 { "" } else { "s" })),
            (a, d) => Some(format!("Added {a}, {d} already in library")),
        };
        if let Some(msg) = msg {
            self.toast(ctx, &msg);
        }
    }

    /// A library entry for `path`, filed under the topic or tag being viewed.
    fn new_entry(&self, path: &std::path::Path) -> PdfEntry {
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("untitled").to_string();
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
            self.toast_for(ctx, &format!("File not found: {}", path.display()), 4.0);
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
        if let Some(path) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() {
            self.open_path(ctx, path);
        }
    }

    /// Remember the page and zoom of the open document for next time.
    fn remember_position(&mut self) {
        if let Some(r) = &self.reader {
            if r.page_count > 0 {
                self.data.positions.insert(r.pdf_id.clone(), ReadPos { page: r.current_page, zoom: r.zoom });
                self.save();
            }
        }
    }

    /// Leave the reader for the library.
    fn close_reader_view(&mut self) {
        self.remember_position();
        self.view = View::Library;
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
        let dest = if copy {
            let original = std::path::Path::new(&r.path);
            let mut dialog = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name(format!("{} (annotated).pdf", r.name));
            if let Some(dir) = original.parent() {
                dialog = dialog.set_directory(dir);
            }
            let Some(mut dest) = dialog.save_file() else { return };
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
                    .map(|h| (h.page.saturating_sub(1), h.rects.iter().map(|q| [q.x, q.y, q.w, q.h]).collect(), h.color.clone()))
                    .collect()
            })
            .unwrap_or_default();
        self.worker.send(Req::Save { path: r.path.clone(), dest, highlights });
        if let Some(r) = &mut self.reader {
            r.saving = true;
            r.saved_seq = r.edit_seq;
        }
        self.toast(ctx, "Saving…");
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
            Edit::Remove(h) => {
                if let Some(v) = self.data.highlights.get_mut(&id) {
                    v.retain(|x| x.id != h.id);
                }
                if r.pending_delete.as_ref().is_some_and(|(d, _)| d == &h.id) {
                    r.pending_delete = None;
                }
            }
        }
        self.data.unsaved.insert(id);
        self.save();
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
        self.toast(ctx, "Undone");
    }

    fn redo(&mut self, ctx: &egui::Context) {
        let Some(e) = self.reader.as_mut().and_then(|r| r.redo.pop()) else { return };
        self.apply_edit(&e);
        if let Some(r) = &mut self.reader {
            r.undo.push(e);
        }
        self.toast(ctx, "Redone");
    }

    fn open_reader(&mut self, pdf: &PdfEntry) {
        if !pdf.exists {
            self.engine_err = Some(format!("File not found: {}", pdf.path));
            return;
        }
        self.open_reader_path(pdf.id.clone(), pdf.path.clone(), pdf.name.clone());
    }

    /// Open the reader on an explicit local path. `id` keys the document's
    /// highlights, so a stable id (e.g. a Drive file id) keeps them across runs.
    fn open_reader_path(&mut self, id: String, path: String, name: String) {
        self.remember_position();
        // Ask the worker to (re)open the document; pages/chars stream in later.
        self.worker.send(Req::Close);
        self.worker.send(Req::Open(path.clone()));
        let pos = self.data.positions.get(&id).copied();
        self.reader = Some(Reader {
            pdf_id: id,
            path,
            name,
            page_count: 0,
            default_size: (595.0, 842.0),
            zoom: pos.map(|p| p.zoom.clamp(ZOOM_MIN, ZOOM_MAX)).unwrap_or(1.4),
            pages: Vec::new(),
            current_page: 1,
            hl_color: HL_COLORS[0].to_string(),
            selection: None,
            open_failed: None,
            scroll_offset: 0.0,
            pending_delete: None,
            outline: Vec::new(),
            scroll_to: None,
            jump_input: String::new(),
            tool: ReaderTool::Pan,
            collapsed: HashSet::new(),
            fit: None,
            pending_zoom: None,
            zoom_changed_at: 0.0,
            restore_page: pos.map(|p| p.page).filter(|&p| p > 1),
            viewport: Vec2::new(800.0, 600.0),
            saving: false,
            edit_seq: 0,
            saved_seq: 0,
            find: Find::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        });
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
                    }
                }
            }
            Res::Outline { path, items } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        r.outline = items;
                    }
                }
            }
            Res::Sizes { path, sizes } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        for (slot, size) in r.pages.iter_mut().zip(sizes) {
                            slot.size_pts = Some(size);
                        }
                        // Exact sizes are needed to land on the right spot.
                        if let Some(p) = r.restore_page.take() {
                            r.scroll_to = Some((p.min(r.page_count), 0.0));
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
            Res::Page { path, page, scale, size_pts, img } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        if let Some(slot) = r.pages.get_mut(page as usize) {
                            let tex = upload(ctx, &format!("pg-{}-{}", r.pdf_id, page), img);
                            slot.texture = Some(tex);
                            slot.rendered_scale = scale;
                            slot.size_pts = Some(size_pts);
                        }
                    }
                }
            }
            Res::Chars { path, page, chars } => {
                if let Some(r) = &mut self.reader {
                    if r.path == path {
                        if let Some(slot) = r.pages.get_mut(page as usize) {
                            slot.chars = Some(chars);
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
                        self.toast(ctx, &format!("Saved {fname}"));
                    }
                    Err(e) => {
                        let hint = if e.to_lowercase().contains("permission") {
                            " — try “Save a copy…”"
                        } else {
                            ""
                        };
                        self.toast_for(ctx, &format!("Couldn't save: {e}{hint}"), 6.0);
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
        if self.data.unsaved.contains(&id) {
            return;
        }
        let list = self.data.highlights.entry(id.clone()).or_default();
        let mut changed = false;
        for (page, rects, color) in &from_file {
            if !list.iter().any(|h| same_highlight(h, *page, rects)) {
                list.push(PdfHighlight {
                    id: uuid::Uuid::new_v4().to_string(),
                    page: page + 1,
                    rects: rects.iter().map(|r| HighlightRect { x: r[0], y: r[1], w: r[2], h: r[3] }).collect(),
                    color: color.clone(),
                });
                changed = true;
            }
        }
        let ahead = list.iter().any(|h| !from_file.iter().any(|(p, rects, _)| same_highlight(h, *p, rects)));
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
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember_position();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let pal = self.pal;
        // Drain any trackpad pinch that arrived since the last frame. Done every
        // frame (not only in the reader) so factors never pile up in the channel
        // and fire late; `apply_scroll_zoom` consumes this when a doc is open.
        #[cfg(target_os = "linux")]
        {
            self.pinch_factor = self.pinch.take_factor();
        }
        // absorb everything the worker produced since the last frame
        for res in self.worker.drain() {
            self.handle_res(ctx, res);
        }
        // A PDF passed on the command line (or via "Open with") opens directly.
        if let Some(path) = self.startup_open.take() {
            self.open_path(ctx, path);
        }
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
            self.ui_drive(ctx);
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
                                    ui.label(egui::RichText::new("Loading from Drive").color(pal.txt).size(13.0).strong());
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
                .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
                .collect()
        });
        if dropped.len() == 1 {
            // A single PDF is opened straight away (and kept in the library).
            let path = dropped.into_iter().next().unwrap();
            self.open_path(ctx, path);
        } else if !dropped.is_empty() {
            if matches!(self.view, View::Reader) {
                self.close_reader_view();
            }
            self.add_pdfs(ctx, dropped);
        }
        // While files hover over the window, show a drop hint.
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());

        // top bar
        let mut pick_theme: Option<&str> = None;
        let mut want_open = false;
        let mut want_library = false;
        egui::TopBottomPanel::top("topbar")
            .exact_height(44.0)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(14, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(egui::RichText::new("Folio").color(pal.accent).size(18.0).strong());
                    ui.add_space(8.0);
                    match &self.view {
                        View::Library => {
                            ui.label(egui::RichText::new("· Library").color(pal.txt_dim).size(13.0));
                        }
                        View::Reader => {
                            if ui.button("‹  Library").clicked() {
                                want_library = true;
                            }
                            if let Some(r) = &self.reader {
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new(&r.name).color(pal.txt_dim).size(13.0));
                                if self.data.unsaved.contains(&r.pdf_id) {
                                    ui.label(egui::RichText::new("● unsaved highlights").color(pal.accent).size(11.0))
                                        .on_hover_text("Highlights are kept in Folio. Save (Ctrl+S) to write them into the PDF file too.");
                                }
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cur = self.data.theme.as_str();
                        let cur_label = match cur {
                            "light" => "Light",
                            "sepia" => "Sepia",
                            _ => "Dark",
                        };
                        ui.menu_button(egui::RichText::new(format!("Theme: {cur_label}")).size(12.0), |ui| {
                            for (name, label) in [("dark", "Dark"), ("light", "Light"), ("sepia", "Sepia")] {
                                if ui.selectable_label(cur == name, label).clicked() {
                                    pick_theme = Some(name);
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.add_space(4.0);
                        if icon::button(ui, Icon::Open, 26.0, pal.txt, pal.card_hov).on_hover_text("Open a PDF (Ctrl+O)").clicked() {
                            want_open = true;
                        }
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).color(pal.txt_dim).size(11.0));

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
                                Status::Connected(who) => format!("Google Drive · {who}\nClick to browse documents"),
                                Status::Connecting => "Connecting to Google Drive…\nClick to cancel".to_string(),
                                Status::Error(e) => format!("Google Drive not connected\n{e}\nClick to connect"),
                                Status::Disconnected => "Connect Google Drive".to_string(),
                            };
                            let resp = resp.on_hover_text(tip);
                            // Always accept a click: a stuck attempt (no redirect
                            // ever arrived) must never lock the control forever.
                            if resp.clicked() {
                                if matches!(self.drive.status, Status::Connecting) {
                                    self.drive.cancel();
                                } else if connected {
                                    self.drive.browse();
                                } else if self.drive.needs_credentials() {
                                    let hint = crate::drive::credentials_hint();
                                    self.toast(ctx, &format!("Google Drive not set up — add drive-credentials.json at {hint}"));
                                } else {
                                    self.drive.connect();
                                }
                            }
                        }
                    });
                });
            });
        if let Some(name) = pick_theme {
            self.set_theme(ctx, name);
        }
        if want_library {
            self.close_reader_view();
        }
        if want_open {
            self.open_dialog(ctx);
        }

        match self.view {
            View::Library => self.ui_library(ctx),
            View::Reader => self.ui_reader(ctx),
        }

        // modals
        self.ui_modals(ctx);

        // toast
        if let Some((msg, until)) = self.toast.clone() {
            if ctx.input(|i| i.time) < until {
                egui::Area::new(egui::Id::new("toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -20.0])
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(msg).color(pal.txt));
                            });
                    });
                ctx.request_repaint();
            } else {
                self.toast = None;
            }
        }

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
        if hovering_files {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-hint")));
            painter.rect_filled(screen, CornerRadius::ZERO, pal.accent.gamma_multiply(0.10));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "Drop a PDF to open it, or several to add them",
                egui::FontId::proportional(22.0),
                pal.accent,
            );
        }
    }
}

impl Folio {
    // ── Library ─────────────────────────────────────────────────────────────
    fn ui_library(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        // sidebar (resizable + collapsible)
        if self.show_sidebar {
            egui::SidePanel::left("sidebar")
                .default_width(238.0)
                .width_range(180.0..=420.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(0)))
                .show(ctx, |ui| self.ui_sidebar(ui));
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
                    if icon::button(ui, Icon::Sidebar, 26.0, pal.txt, pal.card_hov).on_hover_text("Show / hide sidebar").clicked() {
                        self.show_sidebar = !self.show_sidebar;
                    }
                    ui.add_space(2.0);
                    let (title, title_icon) = match &self.filter {
                        Filter::All => ("All PDFs".to_string(), Some(Icon::Library)),
                        Filter::Unsorted => ("Unsorted".to_string(), Some(Icon::Inbox)),
                        Filter::Topic(id) => (self.data.topic(id).map(|t| t.name.clone()).unwrap_or_default(), Some(Icon::Folder)),
                        Filter::Tag(id) => (self.data.tag(id).map(|t| t.name.clone()).unwrap_or_default(), Some(Icon::Tag)),
                    };
                    if let Some(ic) = title_icon {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        icon::draw(ui.painter(), ic, r, pal.txt);
                    }
                    ui.heading(egui::RichText::new(title).color(pal.txt));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(egui::RichText::new("+  Add PDFs").color(Color32::BLACK)).fill(pal.accent)).clicked() {
                            if let Some(files) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_files() {
                                self.add_pdfs(ctx, files);
                            }
                        }
                        ui.add_space(10.0);
                        // search with a magnifier
                        ui.add(egui::TextEdit::singleline(&mut self.search).desired_width(150.0).hint_text(egui::RichText::new("Search…").color(pal.txt_dim.gamma_multiply(0.55))));
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Search, sr, pal.txt_dim);
                        ui.add_space(10.0);
                        ui.separator();
                        // segmented cover-size control
                        ui.horizontal(|ui| {
                            for (lbl, wv) in [("S", 128.0f32), ("M", 168.0), ("L", 212.0)] {
                                let sel = (self.card_w - wv).abs() < 1.0;
                                if ui.selectable_label(sel, lbl).clicked() {
                                    self.card_w = wv;
                                }
                            }
                        });
                        // view mode toggle (only meaningful for All PDFs)
                        if matches!(self.filter, Filter::All) {
                            ui.separator();
                            if icon::button(ui, Icon::Groups, 26.0, if self.lib_layout == LibLayout::Grouped { pal.accent } else { pal.txt_dim }, pal.card_hov).on_hover_text("Grouped by topic").clicked() {
                                self.lib_layout = LibLayout::Grouped;
                            }
                            if icon::button(ui, Icon::Grid, 26.0, if self.lib_layout == LibLayout::Flat { pal.accent } else { pal.txt_dim }, pal.card_hov).on_hover_text("All in one grid").clicked() {
                                self.lib_layout = LibLayout::Flat;
                            }
                        }
                    });
                });
                ui.add_space(10.0);

                let pdfs = self.filtered_pdfs();
                if pdfs.is_empty() {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("No PDFs here yet").color(pal.txt_dim).size(15.0));
                        ui.label(egui::RichText::new("Click “Add PDFs” to get started").color(pal.txt_dim).size(12.0));
                    });
                    return;
                }

                let grouped = matches!(self.filter, Filter::All) && self.lib_layout == LibLayout::Grouped;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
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

    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.add_space(10.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
            // filter rows
            let all_n = self.data.pdfs.len();
            self.sidebar_row(ui, "All PDFs", Icon::Library, pal.txt_dim, all_n, matches!(self.filter, Filter::All), Filter::All, false);
            let uns = self.data.pdfs.iter().filter(|p| p.topic_ids.is_empty()).count();
            if uns > 0 {
                self.sidebar_row(ui, "Unsorted", Icon::Inbox, pal.txt_dim, uns, matches!(self.filter, Filter::Unsorted), Filter::Unsorted, false);
            }

            ui.add_space(10.0);
            let (toggle, add) = self.section_header(ui, "TOPICS", self.show_topics);
            if toggle { self.show_topics = !self.show_topics; }
            if add {
                self.show_new_topic = true;
                self.edit_name.clear();
                self.edit_color = PALETTE[0].to_string();
            }
            if self.show_topics {
                let topics = self.data.topics.clone();
                let pointer = ui.input(|i| i.pointer.hover_pos());
                let mut row_rects: Vec<(usize, Rect)> = Vec::new();
                for (i, t) in topics.iter().enumerate() {
                    let n = self.data.pdfs.iter().filter(|p| p.in_topic(&t.id)).count();
                    let active = matches!(&self.filter, Filter::Topic(id) if id == &t.id);
                    let resp = self.sidebar_row(ui, &t.name, Icon::Folder, parse_hex(&t.color), n, active, Filter::Topic(t.id.clone()), true);
                    row_rects.push((i, resp.rect));
                    if self.drag_topic == Some(i) {
                        // The row being dragged: lifted outline + grab cursor.
                        ui.painter().rect_stroke(resp.rect, CornerRadius::same(6), Stroke::new(1.5_f32, pal.accent), egui::StrokeKind::Middle);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if resp.drag_started() {
                        self.drag_topic = Some(i);
                    }
                    // Right-click: recolour or delete the topic.
                    resp.context_menu(|ui| {
                        ui.label(egui::RichText::new("Colour").color(pal.txt_dim).size(10.0).strong());
                        ui.horizontal(|ui| {
                            for c in PALETTE {
                                let (r, cr) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                                ui.painter().circle_filled(r.center(), 7.0, parse_hex(c));
                                if &t.color == c {
                                    ui.painter().circle_stroke(r.center(), 8.0, Stroke::new(2.0_f32, pal.txt));
                                }
                                if cr.clicked() {
                                    if let Some(topic) = self.data.topics.iter_mut().find(|x| x.id == t.id) {
                                        topic.color = c.to_string();
                                    }
                                    self.save();
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Delete topic").clicked() {
                            self.confirm_delete_topic = Some(t.id.clone());
                            ui.close_menu();
                        }
                    });
                }
                // Live reorder: while dragging, moving over another row shifts it.
                if let (Some(from), Some(p)) = (self.drag_topic, pointer) {
                    if let Some(&(to, _)) = row_rects.iter().find(|(_, r)| r.contains(p)) {
                        if to != from {
                            let item = self.data.topics.remove(from);
                            self.data.topics.insert(to, item);
                            self.drag_topic = Some(to);
                        }
                    }
                }
                // Drop: persist the new order.
                if self.drag_topic.is_some() && ui.input(|i| i.pointer.any_released()) {
                    self.drag_topic = None;
                    self.save();
                }
                if topics.is_empty() {
                    ui.label(egui::RichText::new("No topics yet").color(pal.txt_dim).size(11.0));
                }
            }

            ui.add_space(10.0);
            let (toggle, add) = self.section_header(ui, "TAGS", self.show_tags);
            if toggle { self.show_tags = !self.show_tags; }
            if add {
                self.show_new_tag = true;
                self.edit_name.clear();
                self.edit_color = PALETTE[1].to_string();
            }
            if self.show_tags {
                let tags = self.data.tags.clone();
                ui.horizontal_wrapped(|ui| {
                    for t in &tags {
                        let active = matches!(&self.filter, Filter::Tag(id) if id == &t.id);
                        let col = parse_hex(&t.color);
                        let txt = egui::RichText::new(format!("● {}", t.name)).color(if active { col } else { pal.txt_dim }).size(12.0);
                        let resp = ui.add(egui::Button::new(txt).fill(if active { pal.card_hov } else { pal.card }).stroke(Stroke::new(1.0_f32, if active { col } else { pal.border })));
                        if resp.clicked() {
                            self.filter = if active { Filter::All } else { Filter::Tag(t.id.clone()) };
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Delete tag").clicked() {
                                self.data.pdfs.iter_mut().for_each(|p| p.tag_ids.retain(|x| x != &t.id));
                                self.data.tags.retain(|x| x.id != t.id);
                                if matches!(&self.filter, Filter::Tag(id) if id == &t.id) { self.filter = Filter::All; }
                                self.save();
                                ui.close_menu();
                            }
                        });
                    }
                    if tags.is_empty() {
                        ui.label(egui::RichText::new("No tags yet").color(pal.txt_dim).size(11.0));
                    }
                });
            }
        });

        // footer with export/import
        egui::TopBottomPanel::bottom("sb-foot")
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(10)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Export").clicked() {
                        if let Some(path) = rfd::FileDialog::new().set_file_name("folio-library.json").add_filter("JSON", &["json"]).save_file() {
                            if let Ok(js) = serde_json::to_string_pretty(&self.data) {
                                let _ = std::fs::write(&path, js);
                            }
                        }
                    }
                    if ui.button("Import").clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
                            if let Ok(txt) = std::fs::read_to_string(&path) {
                                if let Ok(incoming) = serde_json::from_str::<AppData>(&txt) {
                                    merge_into(&mut self.data, incoming);
                                    self.save();
                                }
                            }
                        }
                    }
                });
                ui.label(egui::RichText::new(format!("{} PDFs · {} topics · {} tags", self.data.pdfs.len(), self.data.topics.len(), self.data.tags.len())).color(pal.txt_dim).size(11.0));
            });
    }

    fn sidebar_row(&mut self, ui: &mut egui::Ui, label: &str, icon: Icon, tint: Color32, count: usize, active: bool, target: Filter, draggable: bool) -> egui::Response {
        let pal = self.pal;
        let sense = if draggable { Sense::click_and_drag() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), sense);
        let p = ui.painter();
        if active {
            p.rect_filled(rect, CornerRadius::same(6), pal.card_hov);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(6), pal.card);
        }
        let cy = rect.center().y;
        let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 15.0, cy), Vec2::splat(16.0));
        icon::draw(p, icon, icon_rect, if active { tint } else { tint.gamma_multiply(0.9) });
        p.text(Pos2::new(rect.left() + 30.0, cy), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), if active { pal.txt } else { pal.txt_dim });
        p.text(Pos2::new(rect.right() - 8.0, cy), egui::Align2::RIGHT_CENTER, count.to_string(), egui::FontId::proportional(11.0), pal.txt_dim);
        if resp.clicked() {
            self.filter = target;
        }
        resp
    }

    /// A collapsible sidebar section header (chevron + label + "add"). Returns
    /// `(toggle_clicked, add_clicked)`.
    fn section_header(&self, ui: &mut egui::Ui, label: &str, open: bool) -> (bool, bool) {
        let pal = self.pal;
        let mut toggle = false;
        let mut add = false;
        ui.horizontal(|ui| {
            let chev = if open { Icon::Chevron } else { Icon::ChevronRight };
            if icon::button(ui, chev, 18.0, pal.txt_dim, pal.card).clicked() {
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
            });
        });
        (toggle, add)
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
                let resp = self.ui_card(ui, ctx, pdf, card_w, cover_h);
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

    /// "All PDFs", grouped into topic sections (a PDF may appear under several).
    fn ui_grouped(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pdfs: &[PdfEntry]) {
        let topics = self.data.topics.clone();
        for t in &topics {
            let group: Vec<PdfEntry> = pdfs.iter().filter(|p| p.in_topic(&t.id)).cloned().collect();
            if group.is_empty() {
                continue;
            }
            self.ui_group_header(ui, Icon::Folder, &t.name, parse_hex(&t.color), group.len());
            self.ui_grid(ui, ctx, &group, &t.id);
            ui.add_space(16.0);
        }
        let unsorted: Vec<PdfEntry> = pdfs.iter().filter(|p| p.topic_ids.is_empty()).cloned().collect();
        if !unsorted.is_empty() {
            self.ui_group_header(ui, Icon::Inbox, "Unsorted", self.pal.txt_dim, unsorted.len());
            self.ui_grid(ui, ctx, &unsorted, "unsorted");
        }
    }

    fn ui_group_header(&self, ui: &mut egui::Ui, ic: Icon, name: &str, accent: Color32, count: usize) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icon::draw(ui.painter(), ic, r, accent);
            ui.label(egui::RichText::new(name).color(pal.txt).size(14.0).strong());
            ui.label(egui::RichText::new(count.to_string()).color(pal.txt_dim).size(12.0));
        });
        let sep_y = ui.cursor().top() + 2.0;
        ui.painter().hline(ui.max_rect().x_range(), sep_y, Stroke::new(1.0_f32, pal.border));
        ui.add_space(8.0);
    }

    fn ui_card(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, pdf: &PdfEntry, w: f32, cover_h: f32) -> egui::Response {
        let pal = self.pal;
        let total_h = cover_h + 46.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, total_h), Sense::click_and_drag());
        let dragging = self.drag_pdf.as_deref() == Some(pdf.id.as_str());
        if resp.drag_started() {
            self.drag_pdf = Some(pdf.id.clone());
        }
        let popup_id = egui::Id::new(("card-menu", pdf.id.as_str()));
        let popup_open = ui.memory(|m| m.is_popup_open(popup_id));
        let p = ui.painter().clone();
        let active = resp.hovered() || popup_open || dragging;
        p.rect_filled(rect, CornerRadius::same(10), if active { pal.card_hov } else { pal.card });
        let border = if dragging { Stroke::new(1.6_f32, pal.accent) } else { Stroke::new(1.0_f32, if active { pal.accent.gamma_multiply(0.6) } else { pal.border }) };
        p.rect_stroke(rect, CornerRadius::same(10), border, egui::StrokeKind::Inside);

        let cover_rect = Rect::from_min_size(rect.min, Vec2::new(w, cover_h));

        // ensure cover
        self.ensure_cover(pdf);
        match self.covers.get(&pdf.id) {
            Some(Cover::Ready(tex)) => {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                p.image(tex.id(), cover_rect.shrink(1.0), uv, Color32::WHITE);
            }
            Some(Cover::Failed) => {
                p.text(cover_rect.center(), egui::Align2::CENTER_CENTER, "PDF", egui::FontId::proportional(20.0), pal.txt_dim);
            }
            _ => {
                p.text(cover_rect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(20.0), pal.txt_dim);
            }
        }

        // topic chips overlaid on the cover, tinted with the topic colour
        let topic_chips: Vec<(String, Color32)> = pdf
            .topic_ids
            .iter()
            .filter_map(|id| self.data.topic(id))
            .map(|t| (t.name.clone(), parse_hex(&t.color)))
            .collect();
        if let Some((name, col)) = topic_chips.first() {
            let label = elide(name, 16);
            let font = egui::FontId::proportional(10.0);
            let galley = p.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE);
            let extra = if topic_chips.len() > 1 { format!("  +{}", topic_chips.len() - 1) } else { String::new() };
            let cw = (galley.size().x + 14.0 + extra.len() as f32 * 6.0).min(w - 12.0);
            let chip = Rect::from_min_size(Pos2::new(cover_rect.left() + 6.0, cover_rect.bottom() - 22.0), Vec2::new(cw, 16.0));
            p.rect_filled(chip, CornerRadius::same(8), col.gamma_multiply(0.9));
            p.text(chip.left_center() + Vec2::new(7.0, 0.0), egui::Align2::LEFT_CENTER, format!("{label}{extra}"), font, Color32::from_rgb(0x1a, 0x18, 0x14));
        }

        // name + meta
        let name_pos = Pos2::new(rect.left() + 9.0, cover_rect.bottom() + 8.0);
        p.text(name_pos, egui::Align2::LEFT_TOP, elide(&pdf.name, 22), egui::FontId::proportional(12.0), pal.txt);
        let meta = match topic_chips.len() {
            0 => fmt_size(pdf.size),
            1 => format!("{} · {}", fmt_size(pdf.size), topic_chips[0].0),
            n => format!("{} · {n} topics", fmt_size(pdf.size)),
        };
        p.text(Pos2::new(rect.left() + 9.0, cover_rect.bottom() + 26.0), egui::Align2::LEFT_TOP, elide(&meta, 26), egui::FontId::proportional(10.5), pal.txt_dim);

        if !pdf.exists {
            p.text(Pos2::new(rect.left() + 6.0, rect.top() + 6.0), egui::Align2::LEFT_TOP, "⚠ missing", egui::FontId::proportional(10.0), Color32::from_rgb(0xd9, 0x65, 0x65));
        }

        // hover overflow (three-dots) button → same menu as right-click
        let dots_rect = Rect::from_min_size(Pos2::new(cover_rect.right() - 26.0, cover_rect.top() + 6.0), Vec2::splat(20.0));
        let dots_resp = ui.interact(dots_rect, popup_id.with("dots"), Sense::click());
        if active {
            p.rect_filled(dots_rect, CornerRadius::same(6), pal.panel.gamma_multiply(0.92));
            p.rect_stroke(dots_rect, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            icon::draw(&p, Icon::DotsV, dots_rect, pal.txt);
        }
        if dots_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        egui::popup_below_widget(ui, popup_id, &dots_resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_min_width(190.0);
            self.card_menu(ui, pdf);
        });

        // open the reader on a plain card click (a drag reorders instead)
        if resp.clicked() && !dots_resp.hovered() && !popup_open {
            self.open_reader(pdf);
        }
        if dragging {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        resp.context_menu(|ui| self.card_menu(ui, pdf));
        resp
    }

    fn card_menu(&mut self, ui: &mut egui::Ui, pdf: &PdfEntry) {
        let pal = self.pal;
        if ui.button("Open").clicked() {
            self.open_reader(pdf);
            ui.close_menu();
        }
        ui.separator();
        ui.label(egui::RichText::new("Topics").color(pal.txt_dim).size(10.0));
        let topics = self.data.topics.clone();
        // Multi-select: a PDF can belong to several topics at once.
        for t in &topics {
            let has = pdf.in_topic(&t.id);
            if ui.selectable_label(has, &t.name).clicked() {
                if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == pdf.id) {
                    if has { p.topic_ids.retain(|x| x != &t.id); } else { p.topic_ids.push(t.id.clone()); }
                }
                self.save();
            }
        }
        if ui.button(egui::RichText::new("+ New topic…").color(pal.accent)).clicked() {
            self.show_new_topic = true;
            self.edit_name.clear();
            self.edit_color = PALETTE[0].to_string();
            self.pending_topic_pdf = Some(pdf.id.clone());
            ui.close_menu();
        }
        ui.separator();
        ui.label(egui::RichText::new("Tags").color(pal.txt_dim).size(10.0));
        let tags = self.data.tags.clone();
        for t in &tags {
            let has = pdf.tag_ids.contains(&t.id);
            if ui.selectable_label(has, &t.name).clicked() {
                if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == pdf.id) {
                    if has { p.tag_ids.retain(|x| x != &t.id); } else { p.tag_ids.push(t.id.clone()); }
                }
                self.save();
            }
        }
        ui.separator();
        if ui.button("Remove from library").clicked() {
            let path = pdf.path.clone();
            self.data.pdfs.retain(|p| p.id != pdf.id);
            self.data.highlights.remove(&pdf.id);
            self.data.positions.remove(&pdf.id);
            self.data.unsaved.remove(&pdf.id);
            self.covers.remove(&pdf.id);
            engine::forget_cover(&path);
            self.save();
            ui.close_menu();
        }
    }

    fn ensure_cover(&mut self, pdf: &PdfEntry) {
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
            let mut open = true;
            let (mut confirm, mut cancel) = (false, false);
            egui::Window::new("Delete topic")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new(format!("Delete the topic “{name}”?")).color(pal.txt).size(13.0));
                    ui.label(egui::RichText::new("The PDFs stay in your library; only the topic is removed.").color(pal.txt_dim).size(11.0));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(egui::RichText::new("Delete").color(Color32::WHITE)).fill(Color32::from_rgb(0xc0, 0x4a, 0x4a))).clicked() {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                self.data.pdfs.iter_mut().for_each(|p| p.topic_ids.retain(|x| x != &id));
                self.data.topics.retain(|x| x.id != id);
                if matches!(&self.filter, Filter::Topic(f) if f == &id) {
                    self.filter = Filter::All;
                }
                self.drag_topic = None;
                self.save();
                self.confirm_delete_topic = None;
            } else if cancel || !open {
                self.confirm_delete_topic = None;
            }
        }

        if self.show_new_topic {
            let mut open = true;
            let mut create = false;
            egui::Window::new("New Topic").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.edit_name).hint_text(egui::RichText::new("Topic name").color(pal.txt_dim.gamma_multiply(0.55))));
                ui.add_space(6.0);
                color_picker(ui, &pal, &mut self.edit_color);
                ui.add_space(10.0);
                if ui.add(egui::Button::new(egui::RichText::new("Create").color(Color32::BLACK)).fill(pal.accent)).clicked() {
                    create = true;
                }
            });
            if create && !self.edit_name.trim().is_empty() {
                let id = uuid::Uuid::new_v4().to_string();
                self.data.topics.push(Topic { id: id.clone(), name: self.edit_name.trim().to_string(), color: self.edit_color.clone() });
                // If launched from a PDF's menu, assign the new topic to it.
                if let Some(pdf_id) = self.pending_topic_pdf.take() {
                    if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == pdf_id) {
                        if !p.topic_ids.contains(&id) { p.topic_ids.push(id); }
                    }
                }
                self.save();
                self.show_new_topic = false;
            }
            if !open { self.show_new_topic = false; self.pending_topic_pdf = None; }
        }

        if self.show_new_tag {
            let mut open = true;
            let mut create = false;
            egui::Window::new("New Tag").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.edit_name).hint_text(egui::RichText::new("Tag name").color(pal.txt_dim.gamma_multiply(0.55))));
                ui.add_space(6.0);
                color_picker(ui, &pal, &mut self.edit_color);
                ui.add_space(10.0);
                if ui.add(egui::Button::new(egui::RichText::new("Create").color(Color32::BLACK)).fill(pal.accent)).clicked() {
                    create = true;
                }
            });
            if create && !self.edit_name.trim().is_empty() {
                self.data.tags.push(Tag { id: uuid::Uuid::new_v4().to_string(), name: self.edit_name.trim().to_string(), color: self.edit_color.clone() });
                self.save();
                self.show_new_tag = false;
            }
            if !open { self.show_new_tag = false; }
        }
    }

    // ── Reader ──────────────────────────────────────────────────────────────
    fn ui_reader(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let now = ctx.input(|i| i.time);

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
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        // ── Toolbar ──────────────────────────────────────────────────────────
        let unsaved = self.reader_unsaved();
        let mut zoom_step = 0i32;
        let mut zoom_set: Option<f32> = None;
        let mut fit_set: Option<Fit> = None;
        let mut do_copy = false;
        let mut toggle_outline = false;
        egui::TopBottomPanel::top("reader-tb")
            .exact_height(40.0)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if icon::button(ui, Icon::Contents, 26.0, pal.txt, pal.card_hov).on_hover_text("Show / hide contents").clicked() {
                        toggle_outline = true;
                    }
                    ui.separator();
                    let Some(r) = &mut self.reader else { return };

                    // File: save into the PDF, or to a new file.
                    let save_tint = if unsaved { pal.accent } else { pal.txt };
                    let save_tip = if r.saving {
                        "Saving…"
                    } else if unsaved {
                        "Save highlights into the PDF (Ctrl+S)"
                    } else {
                        "Save (Ctrl+S) — no unsaved changes"
                    };
                    let save_resp = icon::button(ui, Icon::Save, 26.0, save_tint, pal.card_hov).on_hover_text(save_tip);
                    if unsaved {
                        let c = save_resp.rect.right_top() + Vec2::new(-5.0, 5.0);
                        ui.painter().circle_filled(c, 3.0, pal.accent);
                    }
                    if save_resp.clicked() {
                        want_save = true;
                    }
                    let more = icon::button(ui, Icon::DotsV, 22.0, pal.txt_dim, pal.card_hov).on_hover_text("More");
                    let more_id = ui.make_persistent_id("reader-more");
                    if more.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(more_id));
                    }
                    egui::popup_below_widget(ui, more_id, &more, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                        ui.set_min_width(210.0);
                        if ui.add(egui::Button::new("Save").shortcut_text("Ctrl+S")).clicked() {
                            want_save = true;
                        }
                        if ui.add(egui::Button::new("Save a copy…").shortcut_text("Ctrl+Shift+S")).clicked() {
                            want_save_copy = true;
                        }
                        ui.separator();
                        if ui.add(egui::Button::new("Find…").shortcut_text("Ctrl+F")).clicked() {
                            want_find = true;
                        }
                        ui.separator();
                        if ui.add(egui::Button::new("Close document").shortcut_text("Ctrl+W")).clicked() {
                            want_close = true;
                        }
                    });
                    ui.separator();

                    // Edit: undo / redo highlight changes.
                    let dim = pal.txt_dim.gamma_multiply(0.5);
                    let undo_c = if r.undo.is_empty() { dim } else { pal.txt };
                    if icon::button(ui, Icon::Undo, 26.0, undo_c, pal.card_hov).on_hover_text("Undo (Ctrl+Z)").clicked() {
                        want_undo = true;
                    }
                    let redo_c = if r.redo.is_empty() { dim } else { pal.txt };
                    if icon::button(ui, Icon::Redo, 26.0, redo_c, pal.card_hov).on_hover_text("Redo (Ctrl+Shift+Z)").clicked() {
                        want_redo = true;
                    }
                    ui.separator();

                    let total = if r.page_count == 0 { "…".to_string() } else { r.page_count.to_string() };
                    ui.label(egui::RichText::new(format!("Page {} / {}", r.current_page, total)).color(pal.txt_dim).size(12.0));
                    ui.separator();

                    // View: zoom out / level (with presets) / in, and fit modes.
                    if ui.button(" −  ").on_hover_text("Zoom out (Ctrl+−)").clicked() {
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
                        if ui.selectable_label(r.fit == Some(Fit::Width), "Fit width").clicked() {
                            fit_set = Some(Fit::Width);
                            ui.close_menu();
                        }
                        if ui.selectable_label(r.fit == Some(Fit::Page), "Fit page").clicked() {
                            fit_set = Some(Fit::Page);
                            ui.close_menu();
                        }
                    });
                    if ui.button(" +  ").on_hover_text("Zoom in (Ctrl++)").clicked() {
                        zoom_step = 1;
                    }
                    let active_bg = pal.accent.gamma_multiply(0.32);
                    if icon::toggle(ui, Icon::FitWidth, 26.0, pal.txt, active_bg, pal.card_hov, r.fit == Some(Fit::Width))
                        .on_hover_text("Fit width (Ctrl+0)")
                        .clicked()
                    {
                        fit_set = Some(Fit::Width);
                    }
                    if icon::toggle(ui, Icon::FitPage, 26.0, pal.txt, active_bg, pal.card_hov, r.fit == Some(Fit::Page))
                        .on_hover_text("Fit page")
                        .clicked()
                    {
                        fit_set = Some(Fit::Page);
                    }
                    ui.separator();

                    // ISOTYPE tool selector: one pictogram per pointer mode.
                    for (t, ic, tip) in [
                        (ReaderTool::Pan, Icon::Hand, "Pan, drag to move the page (1)"),
                        (ReaderTool::Select, Icon::Cursor, "Select text (2)"),
                        (ReaderTool::Highlight, Icon::Marker, "Select & highlight (3)"),
                    ] {
                        if icon::toggle(ui, ic, 26.0, pal.txt, active_bg, pal.card_hov, r.tool == t)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            r.tool = t;
                        }
                    }
                    // The highlight palette appears only once the marker is
                    // chosen, rather than always occupying the toolbar.
                    if r.tool == ReaderTool::Highlight {
                        ui.separator();
                        for c in HL_COLORS {
                            let sel = &r.hl_color == c;
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 8.0, parse_hex(c));
                            if sel {
                                ui.painter().circle_stroke(rect.center(), 9.0, Stroke::new(2.0_f32, pal.txt));
                            }
                            if resp.clicked() {
                                r.hl_color = c.to_string();
                            }
                        }
                    }
                    if r.selection.as_ref().map(|s| !s.text.is_empty()).unwrap_or(false) {
                        ui.separator();
                        if ui.button("Copy").clicked() {
                            do_copy = true;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon::toggle(ui, Icon::Search, 26.0, pal.txt, active_bg, pal.card_hov, r.find.open)
                            .on_hover_text("Find in document (Ctrl+F)")
                            .clicked()
                        {
                            if r.find.open {
                                close_find(&self.worker, r);
                            } else {
                                want_find = true;
                            }
                        }
                    });
                });
            });

        // ── Apply toolbar / keyboard actions ─────────────────────────────────
        if toggle_outline {
            self.show_outline = !self.show_outline;
        }
        if want_close {
            self.close_reader_view();
            return;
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
                self.toast(ctx, "Copied");
            }
        }
        if let Some(r) = &mut self.reader {
            if zoom_in_key {
                zoom_step = 1;
            }
            if zoom_out_key {
                zoom_step = -1;
            }
            if fit_key {
                fit_set = Some(Fit::Width);
            }
            if zoom_step != 0 {
                zoom_set = Some(step_zoom(r.zoom, zoom_step));
            }
            if let Some(z) = zoom_set {
                r.fit = None;
                r.pending_zoom = Some(z);
            }
            if let Some(f) = fit_set {
                r.fit = Some(f);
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
            let (t1, t2, t3) = ctx.input(|i| (
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::Num2),
                i.key_pressed(egui::Key::Num3),
            ));
            if let Some(r) = &mut self.reader {
                if t1 { r.tool = ReaderTool::Pan; }
                if t2 { r.tool = ReaderTool::Select; }
                if t3 { r.tool = ReaderTool::Highlight; }
            }
        }

        // ── Find bar ─────────────────────────────────────────────────────────
        if self.reader.as_ref().is_some_and(|r| r.find.open) {
            egui::TopBottomPanel::top("find-bar")
                .exact_height(36.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)).stroke(Stroke::new(1.0_f32, pal.border)))
                .show(ctx, |ui| {
                    let Some(r) = &mut self.reader else { return };
                    ui.horizontal_centered(|ui| {
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Search, sr, pal.txt_dim);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut r.find.query)
                                .id(egui::Id::new("find-input"))
                                .desired_width(260.0)
                                .hint_text(egui::RichText::new("Find in document").color(pal.txt_dim.gamma_multiply(0.55))),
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
                            if r.find.done { "No matches".to_string() } else { "Searching…".to_string() }
                        } else {
                            let more = if r.find.done { "" } else { "+" };
                            match r.find.current {
                                Some(c) => format!("{} of {}{more}", c + 1, r.find.hits.len()),
                                None => format!("{}{more} matches", r.find.hits.len()),
                            }
                        };
                        ui.label(egui::RichText::new(status).color(pal.txt_dim).size(12.0));
                        let nav_c = if r.find.hits.is_empty() { pal.txt_dim.gamma_multiply(0.5) } else { pal.txt };
                        if icon::button(ui, Icon::ChevronUp, 24.0, nav_c, pal.card_hov).on_hover_text("Previous match (Shift+Enter)").clicked()
                            && !r.find.hits.is_empty()
                        {
                            find_step(r, -1);
                        }
                        if icon::button(ui, Icon::Chevron, 24.0, nav_c, pal.card_hov).on_hover_text("Next match (Enter)").clicked()
                            && !r.find.hits.is_empty()
                        {
                            find_step(r, 1);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon::button(ui, Icon::Close, 22.0, pal.txt_dim, pal.card_hov).on_hover_text("Close (Esc)").clicked() {
                                close_find(&self.worker, r);
                            }
                        });
                    });
                });
        }

        // Okular-style contents panel: jump-to-page + table of contents.
        if self.show_outline {
            egui::SidePanel::left("outline")
                .default_width(240.0)
                .width_range(170.0..=440.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(10)))
                .show(ctx, |ui| self.ui_outline(ui));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.page_bg))
            .show(ctx, |ui| {
                self.ui_pages(ui, ctx);
            });
    }

    fn ui_outline(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(r) = self.reader.as_mut() else { return };

        // Jump-to-page box.
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Page").color(pal.txt_dim).size(12.0));
            let resp = ui.add(egui::TextEdit::singleline(&mut r.jump_input).desired_width(48.0).hint_text(egui::RichText::new("#").color(pal.txt_dim.gamma_multiply(0.55))));
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let go = ui.small_button("Go").clicked();
            if (enter || go) && r.page_count > 0 {
                if let Ok(n) = r.jump_input.trim().parse::<u32>() {
                    r.scroll_to = Some((n.clamp(1, r.page_count), 0.0));
                }
            }
            ui.label(egui::RichText::new(format!("/ {}", if r.page_count == 0 { "…".into() } else { r.page_count.to_string() })).color(pal.txt_dim).size(11.0));
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);

        if r.outline.is_empty() {
            ui.label(egui::RichText::new("No table of contents").color(pal.txt_dim).size(11.0));
            return;
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icon::draw(ui.painter(), Icon::Contents, r, pal.txt_dim);
            ui.label(egui::RichText::new("CONTENTS").color(pal.txt_dim).size(10.0).strong());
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
                let is_active = active == Some(idx);
                let clickable = it.page.is_some();
                let sense = if clickable || has_children { Sense::click() } else { Sense::hover() };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail, 22.0), sense);
                let hovered = resp.hovered();
                if is_active {
                    // Highlight the section we're currently reading.
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.accent.gamma_multiply(0.16));
                    ui.painter().rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(2.5, rect.height())), CornerRadius::same(1), pal.accent);
                } else if hovered && (clickable || has_children) {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.card_hov.gamma_multiply(0.7));
                }
                if clickable || has_children {
                    ui.ctx().set_cursor_icon(if hovered { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
                }
                let base = if is_active { pal.accent } else if clickable { pal.txt } else { pal.txt_dim };
                let color = if is_active || hovered { base } else { base.gamma_multiply(0.82) };
                let indent = 8.0 + it.level as f32 * 12.0;
                // Collapse triangle for entries that have sub-entries.
                let mut text_x = rect.left() + indent;
                let chev_rect = Rect::from_center_size(Pos2::new(rect.left() + indent + 6.0, rect.center().y), Vec2::splat(14.0));
                if has_children {
                    let chev = if collapsed { Icon::ChevronRight } else { Icon::Chevron };
                    icon::draw(&ui.painter().with_clip_rect(rect), chev, chev_rect, color.gamma_multiply(0.9));
                    text_x = chev_rect.right() + 3.0;
                }
                ui.painter().with_clip_rect(rect).text(
                    Pos2::new(text_x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &it.title,
                    egui::FontId::proportional(12.0),
                    color,
                );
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

    /// Ctrl/⌘ + scroll (or trackpad pinch) zoom, anchored under the cursor.
    /// Returns a forced vertical scroll offset for this frame that keeps the
    /// point under the pointer visually fixed, or `None` if nothing zoomed.
    fn apply_scroll_zoom(&mut self, ctx: &egui::Context, viewport_top: f32, now: f64) -> Option<f32> {
        let (zoom_delta, hover) = ctx.input(|i| (i.zoom_delta(), i.pointer.hover_pos()));
        // On Linux, egui's zoom_delta is always 1.0 for a trackpad pinch (winit
        // never delivers the gesture), so fold in the factor our libinput reader
        // captured. On other platforms this is a no-op (field absent).
        #[cfg(target_os = "linux")]
        let zoom_delta = zoom_delta * self.pinch_factor;
        // Small threshold — a single libinput pinch step is only ~1e-4, and each
        // is applied once (the factor is reset every frame), so anything the
        // reader forwards must clear this or the zoom stalls.
        if (zoom_delta - 1.0).abs() < 5e-5 {
            return None;
        }
        let hover = hover?;
        let r = self.reader.as_mut()?;
        if r.page_count == 0 {
            return None;
        }
        r.fit = None; // a manual zoom ends fit-to-window
        let anchor = (hover.y - viewport_top).max(0.0);
        zoom_to(r, r.zoom * zoom_delta, anchor, now)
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
        let mut forced_offset = self.apply_scroll_zoom(ctx, viewport_top, now);

        let Some(reader) = self.reader.as_mut() else { return };
        reader.viewport = viewport.size();

        if let Some(err) = &reader.open_failed {
            ui.centered_and_justified(|ui| {
                ui.colored_label(Color32::from_rgb(0xd9, 0x65, 0x65), format!("Could not open document:\n{err}"));
            });
            return;
        }
        if reader.page_count == 0 {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("Opening…").color(pal.txt_dim).size(14.0));
            });
            ctx.request_repaint();
            return;
        }

        // Explicit zoom (toolbar / keyboard), anchored at the viewport centre.
        if let Some(z) = reader.pending_zoom.take() {
            if let Some(off) = zoom_to(reader, z, viewport.height() * 0.5, now) {
                forced_offset = Some(off);
            }
        }
        // Fit modes follow the window: re-fit whenever the viewport changes.
        if let Some(fit) = reader.fit {
            if let Some(z) = fit_zoom(reader, fit, viewport.size()) {
                if (z - reader.zoom).abs() > 0.002 {
                    if let Some(off) = zoom_to(reader, z, 0.0, now) {
                        forced_offset = Some(off);
                    }
                }
            }
        }
        // Keyboard page navigation becomes a jump target.
        if let Some(g) = nav.goto {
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
        let default_size = reader.default_size;
        let page_count = reader.page_count;
        let highlights = self.data.highlights.get(&pdf_id).cloned().unwrap_or_default();
        // Hold re-renders until the zoom has stopped changing.
        let since_zoom = now - reader.zoom_changed_at;
        let zoom_settled = since_zoom >= RERENDER_DELAY;
        let mut wake_in: Option<f64> = None;

        let mut new_selection: Option<Selection> = None;
        let mut edits: Vec<Edit> = Vec::new();
        let mut start_confirm: Option<(String, Pos2)> = None; // clicked a highlight → ask
        let mut deselect = false; // a plain click on empty text clears the selection
        let mut requests: Vec<Req> = Vec::new();
        let mut top_visible_page = reader.current_page;
        let mut first_visible_set = false;

        // A pending jump (contents, page box, keyboard, find) wins over zoom
        // anchoring: sum the heights of the pages above the target.
        if let Some((target, y_pts)) = reader.scroll_to.take() {
            let n = (target.saturating_sub(1) as usize).min(reader.pages.len());
            let mut y = TOP_PAD; // matches the top padding added before the first page
            for slot in &reader.pages[..n] {
                let (_, h) = slot.size_pts.unwrap_or(default_size);
                y += h * zoom + PAGE_GAP;
            }
            // A spot inside the page lands a third of the way down the view.
            let off = if y_pts > 0.0 { y + y_pts * zoom - viewport.height() * 0.3 } else { y };
            forced_offset = Some(off.max(0.0));
            reader.current_page = target;
        }

        let mut area = egui::ScrollArea::both()
            .auto_shrink([false, false])
            // In Pan mode a drag moves the page; otherwise drags select text.
            .drag_to_scroll(tool == ReaderTool::Pan);
        if let Some(off) = forced_offset {
            area = area.vertical_scroll_offset(off);
        }
        let area_out = area.show(ui, |ui| {
            if nav.delta != 0.0 {
                // Animated, like a wheel scroll (positive delta moves content down).
                ui.scroll_with_delta(Vec2::new(0.0, -nav.delta));
            }
            let clip = ui.clip_rect();
            // Pages within one screen of the viewport are rendered ahead of
            // time, so scrolling reveals finished pages instead of blanks.
            // Bitmaps further than three screens away are released.
            let prefetch_zone = clip.expand2(Vec2::new(0.0, clip.height()));
            let keep_zone = clip.expand2(Vec2::new(0.0, clip.height() * 3.0));
            ui.vertical_centered(|ui| {
                // Zero egui's automatic item-spacing so the page column's
                // layout advance is exactly `height*zoom + PAGE_GAP` per page —
                // matching the jump-to-page and zoom-anchor math.
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(TOP_PAD);
                for idx in 0..page_count {
                    let slot = &mut reader.pages[idx as usize];
                    let (w_pts, h_pts) = slot.size_pts.unwrap_or(default_size);
                    let disp = Vec2::new(w_pts * zoom, h_pts * zoom);
                    // Build the line index once glyphs are available.
                    if slot.lines.is_none() && slot.chars.is_some() {
                        slot.lines = Some(build_lines(slot.chars.as_ref().unwrap()));
                    }

                    // In Pan mode the page only senses hover, so drags fall
                    // through to the scroll area and move the page.
                    let sense = if tool == ReaderTool::Pan { Sense::hover() } else { Sense::click_and_drag() };
                    let (rect, resp) = ui.allocate_exact_size(disp, sense);
                    let visible = clip.intersects(rect);
                    // Current page = the first one reaching past the reading line.
                    if !first_visible_set && rect.bottom() > ref_line {
                        top_visible_page = idx + 1;
                        first_visible_set = true;
                    }

                    // Render at the screen's real pixel density (zoom × HiDPI
                    // scale) so one bitmap pixel maps to one screen pixel.
                    let ideal_scale = zoom * ppp;
                    let target = page_scale(w_pts, h_pts, ideal_scale, max_side);
                    if visible || prefetch_zone.intersects(rect) {
                        let stale = (slot.rendered_scale - target).abs() > 1e-3;
                        let unrequested = (slot.requested_scale - target).abs() > 1e-3;
                        if slot.texture.is_none() || stale {
                            if !unrequested {
                                // already on its way
                            } else if slot.texture.is_none() || zoom_settled {
                                requests.push(Req::Render { path: path.clone(), page: idx, scale: target, prefetch: !visible });
                                slot.requested_scale = target;
                            } else {
                                // Showing a stretched bitmap: re-render once the zoom settles.
                                let wait = RERENDER_DELAY - since_zoom;
                                wake_in = Some(wake_in.map_or(wait, |w: f64| w.min(wait)));
                            }
                        }
                    } else if !keep_zone.intersects(rect) && slot.texture.is_some() {
                        slot.texture = None;
                        slot.rendered_scale = -1.0;
                        slot.requested_scale = -1.0;
                    }

                    if !visible {
                        ui.add_space(PAGE_GAP);
                        continue;
                    }
                    if slot.chars.is_none() && !slot.chars_requested {
                        requests.push(Req::Chars { path: path.clone(), page: idx });
                        slot.chars_requested = true;
                    }

                    // Snap the page to the physical pixel grid: a bitmap drawn
                    // at a fractional position is resampled by the GPU, which
                    // smears thin text strokes — the main source of blur at
                    // ordinary zoom levels (smooth scrolling ends on fractions).
                    let min = Pos2::new((rect.min.x * ppp).round() / ppp, (rect.min.y * ppp).round() / ppp);
                    let exact = slot.texture.as_ref().filter(|_| {
                        (slot.rendered_scale - target).abs() <= 1e-3 && (target - ideal_scale).abs() <= 1e-3
                    });
                    let page_rect = match exact {
                        Some(tex) => {
                            let [tw, th] = tex.size();
                            Rect::from_min_size(min, Vec2::new(tw as f32 / ppp, th as f32 / ppp))
                        }
                        None => Rect::from_min_size(min, disp),
                    };

                    let p = ui.painter().clone();
                    // Soft drop shadow lifts the sheet off the background.
                    p.rect_filled(page_rect.translate(Vec2::new(0.0, 1.5)).expand(1.0), CornerRadius::same(3), Color32::from_black_alpha(46));
                    p.rect_filled(page_rect, CornerRadius::ZERO, Color32::WHITE);
                    if let Some(tex) = &slot.texture {
                        p.image(tex.id(), page_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    } else {
                        p.text(page_rect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(18.0), pal.txt_dim);
                    }

                    // draw stored highlights for this page
                    for hl in highlights.iter().filter(|h| h.page == idx + 1) {
                        let col = parse_hex(&hl.color).gamma_multiply(0.42);
                        for r in &hl.rects {
                            let hr = Rect::from_min_size(
                                Pos2::new(rect.left() + r.x * disp.x, rect.top() + r.y * disp.y),
                                Vec2::new(r.w * disp.x, r.h * disp.y),
                            );
                            p.rect_filled(hr, CornerRadius::same(2), col);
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
                                    p.rect_filled(sr, CornerRadius::same(2), pal.select_fill);
                                }
                            }
                        }
                    }

                    // Pan mode: no text interaction, just a grab cursor;
                    // the drag is consumed by the scroll area.
                    if tool == ReaderTool::Pan {
                        if resp.hovered() {
                            let down = ui.input(|i| i.pointer.primary_down());
                            ui.ctx().set_cursor_icon(if down { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                        }
                    }
                    // text interaction: I-beam cursor, drag-select, word-select, hit-testing
                    else if let (Some(chars), Some(lines)) = (&slot.chars, &slot.lines) {
                        // Which stored highlight (if any) is under a page-point position?
                        let over_highlight = |pos: Pos2| -> Option<String> {
                            let fx = (pos.x - rect.left()) / disp.x;
                            let fy = (pos.y - rect.top()) / disp.y;
                            highlights
                                .iter()
                                .filter(|h| h.page == idx + 1)
                                .find(|h| h.rects.iter().any(|r| fx >= r.x && fx <= r.x + r.w && fy >= r.y && fy <= r.y + r.h))
                                .map(|h| h.id.clone())
                        };
                        // Pointer position → caret index (0..=len) in page points.
                        let caret = |pos: Pos2| caret_at(chars, lines, (pos.x - rect.left()) / zoom, (pos.y - rect.top()) / zoom);
                        // A selection range → a highlight in normalised page coordinates.
                        let make_highlight = |page: u32, a: usize, b: usize, color: &str| PdfHighlight {
                            id: uuid::Uuid::new_v4().to_string(),
                            page,
                            rects: selection_rects(chars, lines, a, b)
                                .into_iter()
                                .map(|(x0, y0, x1, y1)| HighlightRect { x: x0 / w_pts, y: y0 / h_pts, w: (x1 - x0) / w_pts, h: (y1 - y0) / h_pts })
                                .collect(),
                            color: color.to_string(),
                        };

                        // Desktop-style cursor: I-beam over text, hand over a highlight.
                        if resp.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                        } else if resp.hovered() {
                            let on_hl = resp.hover_pos().and_then(&over_highlight).is_some();
                            ui.ctx().set_cursor_icon(if on_hl { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text });
                        }

                        if resp.triple_clicked() {
                            // Triple-click selects the whole line under the pointer.
                            if let Some(pos) = resp.interact_pointer_pos() {
                                let px = (pos.x - rect.left()) / zoom;
                                let py = (pos.y - rect.top()) / zoom;
                                if let Some(ci) = char_at(chars, lines, px, py) {
                                    let (lo, hi) = line_range(lines, ci);
                                    let text = selection_text(chars, lo, hi);
                                    new_selection = Some(Selection { page: idx + 1, start: lo, end: hi, text });
                                }
                            }
                        } else if resp.double_clicked() {
                            // Double-click selects the whole word under the pointer.
                            if let Some(pos) = resp.interact_pointer_pos() {
                                let px = (pos.x - rect.left()) / zoom;
                                let py = (pos.y - rect.top()) / zoom;
                                if let Some(ci) = char_at(chars, lines, px, py) {
                                    let (lo, hi) = word_range(chars, ci);
                                    let text = selection_text(chars, lo, hi);
                                    new_selection = Some(Selection { page: idx + 1, start: lo, end: hi, text });
                                }
                            }
                        } else if resp.drag_started() {
                            if let Some(pos) = resp.interact_pointer_pos() {
                                let c = caret(pos);
                                new_selection = Some(Selection { page: idx + 1, start: c, end: c, text: String::new() });
                            }
                        } else if resp.dragged() {
                            if let (Some(pos), Some(cur)) = (resp.interact_pointer_pos(), &reader.selection) {
                                if cur.page == idx + 1 {
                                    new_selection = Some(Selection { page: idx + 1, start: cur.start, end: caret(pos), text: String::new() });
                                }
                            }
                        } else if resp.clicked() {
                            // Click a highlight → ask for confirmation near the
                            // cursor; click empty text → clear the selection.
                            if let Some(pos) = resp.interact_pointer_pos() {
                                match over_highlight(pos) {
                                    Some(id) => start_confirm = Some((id, pos)),
                                    None => deselect = true,
                                }
                            }
                        }

                        // finished a drag → materialise selection text, and
                        // in Highlight mode apply the highlight immediately.
                        if resp.drag_stopped() {
                            if let Some(cur) = &reader.selection {
                                if cur.page == idx + 1 {
                                    let text = selection_text(chars, cur.start, cur.end);
                                    if tool == ReaderTool::Highlight && !text.is_empty() {
                                        edits.push(Edit::Add(make_highlight(cur.page, cur.start, cur.end, &hl_color)));
                                    }
                                    new_selection = Some(Selection { page: cur.page, start: cur.start, end: cur.end, text });
                                }
                            }
                        }

                        // Right-click on a live selection to highlight or copy it.
                        let sel_here = reader
                            .selection
                            .as_ref()
                            .filter(|s| s.page == idx + 1 && s.start != s.end)
                            .is_some();
                        resp.context_menu(|ui| {
                            if let Some(sel) = reader.selection.as_ref().filter(|_| sel_here) {
                                ui.label(egui::RichText::new("Highlight").color(pal.txt_dim).size(10.0).strong());
                                ui.horizontal(|ui| {
                                    for c in HL_COLORS {
                                        let (r, cr) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                        ui.painter().circle_filled(r.center(), 8.0, parse_hex(c));
                                        if cr.clicked() {
                                            edits.push(Edit::Add(make_highlight(sel.page, sel.start, sel.end, c)));
                                            ui.close_menu();
                                        }
                                    }
                                });
                                ui.separator();
                                if ui.button("Copy").clicked() {
                                    ui.ctx().copy_text(selection_text(chars, sel.start, sel.end));
                                    ui.close_menu();
                                }
                            } else {
                                ui.label(egui::RichText::new("Select text to highlight").color(pal.txt_dim).size(11.0));
                            }
                        });
                    }

                    ui.add_space(PAGE_GAP);
                }
            });
        });

        reader.scroll_offset = area_out.state.offset.y;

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
                                ui.label(egui::RichText::new("Delete this highlight?").color(pal.txt).size(13.0));
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if ui.add(egui::Button::new(egui::RichText::new("Delete").color(Color32::WHITE)).fill(Color32::from_rgb(0xc0, 0x4a, 0x4a))).clicked() {
                                        confirm = true;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        cancel = true;
                                    }
                                });
                            });
                        });
                });
            if confirm {
                if let Some(hl) = highlights.iter().find(|h| h.id == id) {
                    edits.push(Edit::Remove(hl.clone()));
                }
                reader.pending_delete = None;
            } else if cancel {
                reader.pending_delete = None;
            }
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
    }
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
    let target = r.scroll_offset + anchor;
    let (mut y_old, mut y_new) = (TOP_PAD, TOP_PAD);
    let mut mapped = None;
    for slot in &r.pages {
        let (_, h) = slot.size_pts.unwrap_or(r.default_size);
        let (po, pn) = (h * old, h * new);
        if target < y_old + po {
            let frac = if po > 0.0 { (target - y_old).max(0.0) / po } else { 0.0 };
            mapped = Some(y_new + frac * pn);
            break;
        }
        if target < y_old + po + PAGE_GAP {
            mapped = Some(y_new + pn + (target - y_old - po)); // inside a fixed gap
            break;
        }
        y_old += po + PAGE_GAP;
        y_new += pn + PAGE_GAP;
    }
    let content_new = mapped.unwrap_or_else(|| target * (new / old));
    (content_new - anchor).max(0.0)
}

/// Change the zoom keeping the content at `anchor` (px below the viewport
/// top) fixed on screen. Returns the scroll offset to force this frame.
fn zoom_to(r: &mut Reader, new: f32, anchor: f32, now: f64) -> Option<f32> {
    let new = new.clamp(ZOOM_MIN, ZOOM_MAX);
    let old = r.zoom;
    if (new - old).abs() < 1e-4 {
        return None;
    }
    let off = remap_offset(r, old, new, anchor);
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
    let (mut w, mut h) = (0.0f32, 0.0f32);
    for slot in &r.pages {
        let (pw, ph) = slot.size_pts.unwrap_or(r.default_size);
        w = w.max(pw);
        h = h.max(ph);
    }
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    // Leave a margin either side and room for the scrollbar.
    let zw = (view.x - 40.0).max(80.0) / w;
    let z = match fit {
        Fit::Width => zw,
        Fit::Page => zw.min((view.y - 2.0 * TOP_PAD).max(80.0) / h),
    };
    Some(z.clamp(ZOOM_MIN, ZOOM_MAX))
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

fn upload(ctx: &egui::Context, name: &str, img: ColorImage) -> TextureHandle {
    ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
}

fn color_picker(ui: &mut egui::Ui, pal: &Pal, current: &mut String) {
    ui.horizontal_wrapped(|ui| {
        for c in PALETTE {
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
    let g = Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.center().y - 9.0), Vec2::new(14.0, 18.0));
    ui.painter().rect_filled(g, CornerRadius::same(2), pal.card);
    ui.painter().rect_stroke(g, CornerRadius::same(2), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Middle);
    ui.painter().text(g.center(), egui::Align2::CENTER_CENTER, "P", egui::FontId::proportional(9.0), pal.accent);
    ui.painter().text(
        Pos2::new(g.right() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        elide(&f.name, 50),
        egui::FontId::proportional(13.0),
        pal.txt,
    );
    if f.size > 0 {
        ui.painter().text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            fmt_size(f.size),
            egui::FontId::proportional(11.0),
            pal.txt_dim,
        );
    }
    let mut act = if resp.clicked() { RowAct::Open } else { RowAct::None };
    resp.context_menu(|ui| {
        if ui.button("Open").clicked() {
            act = RowAct::Open;
            ui.close_menu();
        }
        if ui.button("Save to device…").clicked() {
            act = RowAct::Save;
            ui.close_menu();
        }
    });
    act
}

fn elide(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{t}…")
    } else {
        s.to_string()
    }
}
