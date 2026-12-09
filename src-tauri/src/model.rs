//! Folio data model + persistence. Compatible with the existing
//! `folio-data.json` written by earlier versions.

use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Topic {
    pub id: String,
    pub name: String,
    pub color: String,
}

/// A cross-cutting label. A PDF may carry many tags (unlike a single Topic).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfEntry {
    pub id: String,
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub added: u64,
    /// Topics this PDF belongs to (a PDF may live in several topics at once).
    #[serde(rename = "topicIds", default)]
    pub topic_ids: Vec<String>,
    /// Legacy single-topic field, migrated into `topic_ids` on load.
    #[serde(rename = "topicId", default, skip_serializing)]
    pub legacy_topic_id: Option<String>,
    #[serde(rename = "tagIds", default)]
    pub tag_ids: Vec<String>,
    #[serde(default = "yes")]
    pub exists: bool,
}

impl PdfEntry {
    pub fn in_topic(&self, id: &str) -> bool {
        self.topic_ids.iter().any(|t| t == id)
    }
}

fn yes() -> bool {
    true
}

/// Highlight rect in normalised page coordinates (0..1 of page width/height),
/// so it stays aligned at any zoom.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HighlightRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What a mark on a page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    /// Highlighted text.
    #[default]
    Highlight,
    /// A sticky note pinned to a spot.
    Note,
    /// Text written on the page itself.
    Text,
}

impl MarkKind {
    pub fn is_highlight(&self) -> bool {
        *self == MarkKind::Highlight
    }
}

/// Text box layout, in multiples of its font size: the space around the
/// text, and from one line to the next. Shared by the reader and the PDF
/// writer so a box is the same size in both.
pub const TEXT_PAD: f32 = 0.3;
pub const TEXT_LEAD: f32 = 1.25;

/// Height in points of a text box of `lines` lines at `size` points.
pub fn text_box_height(lines: usize, size: f32) -> f32 {
    (lines.max(1) as f32 * TEXT_LEAD + 2.0 * TEXT_PAD) * size
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// A highlight of text, a note pinned to a spot, or a text box.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PdfHighlight {
    pub id: String,
    pub page: u32,
    pub rects: Vec<HighlightRect>,
    pub color: String,
    /// The highlighted text, shown in the reader's Highlights list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// A note written on it; for a pinned note or text box, its text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// A highlight, a note or a text box. For the last two `rects` holds
    /// the one box it sits in.
    #[serde(default, skip_serializing_if = "MarkKind::is_highlight")]
    pub kind: MarkKind,
    /// A text box's font size, in points.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size: f32,
}

/// Where the reader left a document, restored the next time it is opened.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ReadPos {
    pub page: u32,
    pub zoom: f32,
    /// Page count when last read (for progress bars without opening the file).
    #[serde(default)]
    pub pages: u32,
    /// When it was last read, in ms since the Unix epoch.
    #[serde(default)]
    pub opened: u64,
}

impl ReadPos {
    /// Fraction of the document read, 0..1 (0 if unknown).
    pub fn progress(&self) -> f32 {
        if self.pages == 0 {
            0.0
        } else {
            (self.page as f32 / self.pages as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppData {
    #[serde(default)]
    pub topics: Vec<Topic>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub pdfs: Vec<PdfEntry>,
    #[serde(default)]
    pub highlights: HashMap<String, Vec<PdfHighlight>>,
    /// UI theme: "dark" (default) or "light".
    #[serde(default)]
    pub theme: String,
    /// Last reading position per document id.
    #[serde(default)]
    pub positions: HashMap<String, ReadPos>,
    /// Documents whose highlights have changed since they were last saved
    /// into the PDF file itself.
    #[serde(default)]
    pub unsaved: HashSet<String>,
    /// How pages are coloured: "normal" (default), "sepia" or "night".
    #[serde(default)]
    pub page_tone: String,
    /// Interface language: "en", "es", or "" to follow the system.
    #[serde(default)]
    pub lang: String,
    /// The first-run language question has been answered.
    #[serde(default)]
    pub lang_asked: bool,
    /// Renaming a document also renames its file.
    #[serde(default)]
    pub rename_file: bool,
    /// Interface size (1.0 = normal; 0 means not set).
    #[serde(default)]
    pub ui_scale: f32,
    /// Wheel scroll speed: "slow", "fast", or "" for normal.
    #[serde(default)]
    pub scroll_speed: String,
    /// Turn off the glide after scrolling.
    #[serde(default)]
    pub no_inertia: bool,
    /// "Continue reading" folded away in the library.
    #[serde(default)]
    pub hide_recent: bool,
    /// Delete without asking first.
    #[serde(default)]
    pub no_confirm: bool,
    /// Phone reader: the scroll handle is turned off.
    #[serde(default)]
    pub no_lever: bool,
    /// Phone reader: no "Page N of M" bubble while dragging the handle.
    #[serde(default)]
    pub no_lever_page: bool,
    /// Reader: turn pages sideways like a book instead of scrolling down.
    #[serde(default)]
    pub book: bool,
    /// The user's handwritten signature, drawn once and reused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signature>,
    /// Don't look for a newer Folio at startup.
    #[serde(default)]
    pub no_update_check: bool,
    /// Install a newer Folio as soon as it's found, without asking.
    #[serde(default)]
    pub auto_update: bool,
    /// "Organize by topic" was offered and answered (either way).
    #[serde(default)]
    pub organize_asked: bool,
}

/// A handwritten signature: the pen strokes, trimmed to the ink.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signature {
    /// Each stroke is a run of points normalised to the signature's own box
    /// (0..1 across, 0..1 down).
    pub strokes: Vec<Vec<[f32; 2]>>,
    /// The box's width divided by its height.
    pub aspect: f32,
    /// Pen width as a fraction of the box's height.
    pub pen: f32,
    /// Ink colour, `#rrggbb`.
    pub color: String,
}

/// Ink colours offered for signatures: black and a dark pen blue.
pub const INK_COLORS: &[&str] = &["#1b1b1f", "#1d3c9b"];

impl Signature {
    /// Build a signature from strokes drawn in any units (y down) with a pen
    /// `pen` units wide. The box hugs the ink, with half a pen width spare
    /// around it. None when nothing was drawn.
    pub fn from_strokes(strokes: &[Vec<[f32; 2]>], pen: f32, color: &str) -> Option<Self> {
        let pts = strokes.iter().flatten();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut any = false;
        for p in pts {
            any = true;
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        if !any {
            return None;
        }
        let m = pen * 0.5;
        let (x0, y0, x1, y1) = (x0 - m, y0 - m, x1 + m, y1 + m);
        let (w, h) = ((x1 - x0).max(pen), (y1 - y0).max(pen));
        let strokes = strokes
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.iter().map(|p| [(p[0] - x0) / w, (p[1] - y0) / h]).collect())
            .collect();
        Some(Self { strokes, aspect: w / h, pen: pen / h, color: color.to_string() })
    }

    /// The largest rectangle with the signature's proportions that fits in
    /// `[x, y, w, h]` (in units where both axes are the same scale), centred.
    pub fn fit(&self, r: [f32; 4]) -> [f32; 4] {
        let [x, y, w, h] = r;
        let a = self.aspect.max(0.01);
        let (fw, fh) = if w / h.max(1e-6) > a { (h * a, h) } else { (w, w / a) };
        [x + (w - fw) / 2.0, y + (h - fh) / 2.0, fw, fh]
    }
}

impl AppData {
    pub fn data_file() -> PathBuf {
        crate::paths::data_dir().join("folio-data.json")
    }

    pub fn load() -> Self {
        let path = Self::data_file();
        let mut data: AppData = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Migrate old single-topic entries into the multi-topic list, and
        // keep display names on one line.
        for p in &mut data.pdfs {
            if p.name.contains(char::is_whitespace) {
                p.name = one_line(&p.name);
            }
            if let Some(id) = p.legacy_topic_id.take() {
                if !p.topic_ids.contains(&id) {
                    p.topic_ids.push(id);
                }
            }
        }
        data
    }

    pub fn save(&self) {
        let path = Self::data_file();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            // Write-then-rename so a crash mid-save never truncates the library.
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn topic(&self, id: &str) -> Option<&Topic> {
        self.topics.iter().find(|t| t.id == id)
    }

    pub fn tag(&self, id: &str) -> Option<&Tag> {
        self.tags.iter().find(|t| t.id == id)
    }
}

/// `s` on a single line: newlines, tabs and runs of spaces become one space.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Parse a `#rrggbb` string into an egui colour.
pub fn parse_hex(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return egui::Color32::from_rgb(r, g, b);
        }
    }
    egui::Color32::from_rgb(0xd4, 0xa8, 0x43)
}

/// A curated palette for topics/tags.
pub const PALETTE: &[&str] = &[
    "#d4a843", "#6eb5d4", "#7dcf8c", "#d46e6e", "#b57dcf", "#cf9c7d", "#7db8cf",
    "#cfcf7d", "#cf7da8", "#7dcfcf",
];

/// Highlight colours offered in the reader.
pub const HL_COLORS: &[&str] = &["#f9e04b", "#7de87d", "#7dc3f9", "#f97d7d", "#d4a843"];
