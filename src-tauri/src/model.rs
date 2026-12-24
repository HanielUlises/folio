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
    /// The topic this one sits inside, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Its subtopics are folded away in the sidebar.
    #[serde(default, skip_serializing_if = "is_false")]
    pub folded: bool,
    /// Other topics it also shows inside, besides its parent: the same
    /// topic, not a copy ("Planning" in both "AI" and "Robotics").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

impl Topic {
    pub fn new(id: String, name: String, color: String, parent: Option<String>) -> Self {
        Self { id, name, color, parent, folded: false, also: Vec::new() }
    }
}

/// One topic in tree order: how deep it sits, and whether it has subtopics.
#[derive(Debug, Clone)]
pub struct TreeRow {
    pub id: String,
    pub depth: usize,
    pub has_children: bool,
    /// Shown here as well as at home: the topic it is shown inside.
    pub link_in: Option<String>,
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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

fn is_false(v: &bool) -> bool {
    !*v
}

/// A text box's typeface. Folio draws them in fonts with the same letter
/// widths as the PDF standard fonts it saves them in (Helvetica, Times,
/// Courier), so a box measures and wraps the same in any viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFont {
    #[default]
    Sans,
    Serif,
    Mono,
}

impl TextFont {
    pub const ALL: [TextFont; 3] = [TextFont::Sans, TextFont::Serif, TextFont::Mono];
    fn is_sans(&self) -> bool {
        *self == TextFont::Sans
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    fn is_left(&self) -> bool {
        *self == TextAlign::Left
    }
}

/// How a text box's text looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextStyle {
    #[serde(default, skip_serializing_if = "TextFont::is_sans")]
    pub font: TextFont,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "TextAlign::is_left")]
    pub align: TextAlign,
    /// The box has a width of its own (dragged to size) and the text wraps
    /// in it. Otherwise the box is as wide as its longest line.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wrap: bool,
}

/// The lines a text box shows: its own lines, each wrapped at `width` when
/// it has one. `measure` gives the width of a piece of text, in the same
/// units as `width`. The reader and the PDF writer both use this, with
/// fonts of the same widths, so the lines break in the same places.
pub fn text_box_lines(text: &str, width: Option<f32>, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let Some(width) = width.filter(|w| measure(line) > *w) else {
            out.push(line.to_string());
            continue;
        };
        let mut cur = String::new();
        for word in line.split(' ') {
            let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if measure(&candidate) <= width {
                cur = candidate;
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            // A word wider than the box is broken where it has to be.
            let mut piece = String::new();
            for c in word.chars() {
                let next = format!("{piece}{c}");
                if !piece.is_empty() && measure(&next) > width {
                    out.push(std::mem::replace(&mut piece, c.to_string()));
                } else {
                    piece = next;
                }
            }
            cur = piece;
        }
        out.push(cur);
    }
    out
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
    /// A text box's typeface, alignment and wrapping.
    #[serde(flatten)]
    pub style: TextStyle,
    /// In an EPUB, the first and last word it covers (a note or a text box:
    /// the word it sits by). Pages change when the book flows anew; the
    /// words don't, so the mark is drawn on whichever page they land.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<[u32; 2]>,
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
    /// An EPUB's place in its text (the number of the first word on the
    /// page), which outlives page numbers when the book flows anew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<u32>,
    /// How the pages are turned, in quarter turns clockwise (0–3).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub rot: u8,
    /// This document's layout: pages turned like a book, or scrolled down.
    /// None: as set in Settings for new documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<bool>,
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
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
    /// UI theme: "dark" (default), "graphite", "fog", "light" or "sepia".
    #[serde(default)]
    pub theme: String,
    /// Accent colour: "" for gold (the default), "teal", "slate", "lavender" or
    /// "terracotta".
    #[serde(default)]
    pub accent: String,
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
    /// Interface language: "en", "es", "pt", or "" to follow the system.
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
    /// Performance mode: no interface animations (fades, transitions).
    #[serde(default)]
    pub perf_mode: bool,
    /// EPUB type size (1 is normal; 0 means not set).
    #[serde(default)]
    pub epub_size: f32,
    /// EPUB margins: 0 normal, 1 narrow, 2 wide.
    #[serde(default)]
    pub epub_margins: u8,
    /// EPUB pages in the app's own background and text colours, instead of
    /// paper.
    #[serde(default)]
    pub epub_app_paper: bool,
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
    /// Phone book layout: show pages whole, white margins and all (normally
    /// they are trimmed so the text fills the screen).
    #[serde(default)]
    pub no_trim: bool,
    /// Phone library: 0 two columns of covers, 1 three smaller ones, 2 a
    /// list.
    #[serde(default)]
    pub m_layout: u8,
    /// Phone reader: the volume buttons change the volume instead of
    /// turning pages.
    #[serde(default)]
    pub no_volume_pages: bool,
    /// Phone reader: a drag may move the page in any direction. Off (the
    /// default), a drag scrolls only along the axis it started on, so a
    /// zoomed-in page stays where it is sideways while reading down.
    #[serde(default)]
    pub free_pan: bool,
    /// Reader: documents open turning pages sideways like a book instead of
    /// scrolling down (each document then keeps its own choice).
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
    /// The getting-started walk-through was finished or skipped.
    #[serde(default)]
    pub intro_done: bool,
    /// Topics are listed by name instead of in the order they were arranged.
    #[serde(default)]
    pub topics_az: bool,
    /// Documents open as tabs, in order (by id), to bring back next time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_tabs: Vec<String>,
    /// A document's contents open with only the top level showing.
    #[serde(default)]
    pub contents_folded: bool,
    /// The last answers to "how should Folio organize?".
    #[serde(default)]
    pub organize_opts: crate::organize::Options,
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
        data.mend_topic_tree();
        data
    }

    /// Clear parent links that point nowhere or loop back on themselves
    /// (an edited or imported file could hold either).
    pub fn mend_topic_tree(&mut self) {
        let ids: HashSet<String> = self.topics.iter().map(|t| t.id.clone()).collect();
        // Documents filed in topics that no longer exist are unsorted.
        for p in &mut self.pdfs {
            p.topic_ids.retain(|t| ids.contains(t));
        }
        for t in &mut self.topics {
            if t.parent.as_ref().is_some_and(|p| !ids.contains(p) || p == &t.id) {
                t.parent = None;
            }
        }
        loop {
            let looped = self.topics.iter().position(|t| {
                let mut seen = HashSet::new();
                let mut cur = t.parent.clone();
                while let Some(p) = cur {
                    if p == t.id || !seen.insert(p.clone()) {
                        return true;
                    }
                    cur = self.topic(&p).and_then(|x| x.parent.clone());
                }
                false
            });
            match looped {
                Some(i) => self.topics[i].parent = None,
                None => break,
            }
        }
        // Cross references: only to topics that exist, not to its own
        // parent or itself, nor to anything inside it, each once.
        for i in 0..self.topics.len() {
            if self.topics[i].also.is_empty() {
                continue;
            }
            let id = self.topics[i].id.clone();
            let inside = self.topic_home_subtree(&id);
            let parent = self.topics[i].parent.clone();
            let mut seen = HashSet::new();
            self.topics[i].also.retain(|a| ids.contains(a) && Some(a) != parent.as_ref() && !inside.contains(a) && seen.insert(a.clone()));
        }
    }

    /// Show `id` inside `other` too (or stop). Refused (false) when that
    /// is its own parent, itself or inside it.
    pub fn set_also(&mut self, id: &str, other: &str, on: bool) -> bool {
        if on && (self.topic(id).is_none_or(|t| t.parent.as_deref() == Some(other)) || self.topic_home_subtree(id).contains(other)) {
            return false;
        }
        let Some(t) = self.topics.iter_mut().find(|t| t.id == id) else { return false };
        t.also.retain(|a| a != other);
        if on {
            t.also.push(other.to_string());
        }
        true
    }


    /// Every topic in tree order: each followed by its subtopics, siblings
    /// either as arranged or by name. With `skip_folded`, the subtopics of a
    /// folded topic are left out.
    pub fn topic_tree(&self, skip_folded: bool) -> Vec<TreeRow> {
        let mut out = Vec::with_capacity(self.topics.len());
        self.tree_level(None, 0, skip_folded, &mut out);
        out
    }

    /// Like `topic_tree`, with each cross reference as a row of its own
    /// (`link_in` set) after the topic's own subtopics. A reference row has
    /// no rows inside: its subtopics show at its home.
    pub fn topic_tree_links(&self, skip_folded: bool) -> Vec<TreeRow> {
        let mut out = Vec::with_capacity(self.topics.len());
        self.tree_level_with(None, 0, skip_folded, true, &mut out);
        out
    }

    fn tree_level(&self, parent: Option<&str>, depth: usize, skip_folded: bool, out: &mut Vec<TreeRow>) {
        self.tree_level_with(parent, depth, skip_folded, false, out);
    }

    fn tree_level_with(&self, parent: Option<&str>, depth: usize, skip_folded: bool, links: bool, out: &mut Vec<TreeRow>) {
        let mut kids: Vec<&Topic> = self.topics.iter().filter(|t| t.parent.as_deref() == parent).collect();
        if self.topics_az {
            kids.sort_by_cached_key(|t| t.name.to_lowercase());
        }
        for t in kids {
            let has_children = self.topics.iter().any(|c| c.parent.as_deref() == Some(&t.id) || (links && c.also.contains(&t.id)));
            out.push(TreeRow { id: t.id.clone(), depth, has_children, link_in: None });
            // Depth is capped as a guard; `mend_topic_tree` keeps loops out.
            if has_children && depth < 32 && !(skip_folded && t.folded) {
                self.tree_level_with(Some(&t.id), depth + 1, skip_folded, links, out);
                if links {
                    let mut refs: Vec<&Topic> = self.topics.iter().filter(|c| c.also.contains(&t.id)).collect();
                    refs.sort_by_cached_key(|c| c.name.to_lowercase());
                    for c in refs {
                        out.push(TreeRow { id: c.id.clone(), depth: depth + 1, has_children: false, link_in: Some(t.id.clone()) });
                    }
                }
            }
        }
    }

    /// The topic and everything inside it, cross references included
    /// (what showing the topic shows).
    pub fn topic_subtree(&self, id: &str) -> HashSet<String> {
        self.subtree(id, true)
    }

    /// The topic and what sits inside it at home (no cross references):
    /// where it can't be moved or linked into.
    pub fn topic_home_subtree(&self, id: &str) -> HashSet<String> {
        self.subtree(id, false)
    }

    fn subtree(&self, id: &str, links: bool) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut todo = vec![id.to_string()];
        while let Some(cur) = todo.pop() {
            if out.insert(cur.clone()) {
                todo.extend(self.topics.iter().filter(|t| t.parent.as_deref() == Some(&cur) || (links && t.also.contains(&cur))).map(|t| t.id.clone()));
            }
        }
        out
    }

    /// "Parent / Child" for a topic, from the top down.
    pub fn topic_path(&self, id: &str) -> String {
        let mut names = Vec::new();
        let mut cur = Some(id.to_string());
        while let Some(c) = cur {
            let Some(t) = self.topic(&c) else { break };
            names.push(t.name.clone());
            if names.len() > 32 {
                break;
            }
            cur = t.parent.clone();
        }
        names.reverse();
        names.join(" / ")
    }

    /// Hand the library to the writer thread; the disk is never touched on
    /// the caller's thread. Only the newest copy waiting is written, so a
    /// burst of saves costs one write. `flush` waits for it.
    pub fn save(&self) {
        if let Ok(json) = serde_json::to_vec(self) {
            writer::queue(Self::data_file(), json);
        }
    }

    /// Wait until every save so far is on disk (before Folio closes).
    pub fn flush() {
        writer::flush();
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

/// The name a document is shown under: its file name, tidied, or the title
/// stored in the file when the name says nothing (a number, words run
/// together with dashes). The stored name itself never changes.
///
/// Download sites leave a lot in names: a series in brackets, an id in
/// front, "Title -- Author -- 2010 -- Publisher -- isbn…", "Title (2013,
/// Publisher) - libgen.li", underscores for colons. Only that is taken off.
pub fn display_title(name: &str, stored_title: Option<&str>) -> String {
    display_title_by(name, stored_title, None)
}

/// [`display_title`], knowing the author stored in the file: a name of the
/// form "Author - Title" whose first part is that author shows the title.
pub fn display_title_by(name: &str, stored_title: Option<&str>, stored_author: Option<&str>) -> String {
    let raw = one_line(name);
    let mut s = raw.as_str().trim_start_matches(['•', '·', ' ']).to_string();
    // A series in brackets in front: "[Blackwell philosophy anthologies 33] …".
    if s.starts_with('[') {
        if let Some(end) = s.find(']') {
            let rest = s[end + 1..].trim_start();
            if rest.chars().count() >= 4 {
                s = rest.to_string();
            }
        }
    }
    // An id in front: "414799091-Balaguer-…", "04194-Aguilera".
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    let had_id = digits >= 4 && s[digits..].starts_with(['-', '_', ' ']);
    if had_id && s.len() > digits + 3 {
        s = s[digits + 1..].trim_start().to_string();
    }
    // "Title -- Author -- year -- …": the title.
    if let Some(i) = s.find(" -- ") {
        s.truncate(i);
    }
    // Trailing site marks, ids and publication notes.
    for site in ["libgen.li", "libgen.lc", "libgen.rs", "Anna’s Archive", "Z-Library", "z-lib.org"] {
        if let Some(stripped) = s.strip_suffix(site) {
            s = stripped.trim_end_matches([' ', '-']).to_string();
        }
    }
    loop {
        let t = s.trim_end().to_string();
        let cut = match t.chars().last() {
            // "(2013, Lehmanns Media)", "(2022)", "[10.4324_978…]", "{Thomas H. Cormen}"
            Some(close @ (')' | ']' | '}')) => {
                let open = match close {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                t.rfind(open).filter(|&i| {
                    let inner = &t[i + 1..t.len() - 1];
                    let year = inner.split(|c: char| !c.is_ascii_digit()).any(|w| w.len() == 4 && (w.starts_with("19") || w.starts_with("20")));
                    i > 0 && (close == '}' || (close == ']' && inner.chars().filter(char::is_ascii_digit).count() >= 6) || (close == ')' && year))
                })
            }
            _ => None,
        };
        match cut {
            Some(i) if t[..i].trim().chars().count() >= 4 => s = t[..i].to_string(),
            _ => {
                s = t;
                break;
            }
        }
    }
    // "Applied-Combinatorics-pdf": the extension again, as a word.
    for tail in ["-pdf", "_pdf", " pdf", "-epub", "_epub"] {
        if s.len() > tail.len() + 3 && s.to_lowercase().ends_with(tail) {
            s.truncate(s.len() - tail.len());
        }
    }
    // A file extension left inside a name ("Apéndice.pdf (annotated)").
    for ext in [".pdf", ".epub", ".djvu"] {
        if let Some(i) = s.to_lowercase().find(ext) {
            if s[i + ext.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric()) {
                s.replace_range(i..i + ext.len(), "");
            }
        }
    }
    // "Chains of Being_ Infinite Regress": the underscore stood for a colon.
    s = s.replace(" _ ", ": ").replace("__", ": ").replace("_ ", ": ");
    let spaces = s.matches(' ').count();
    // Words run together: "critica-de-la-razon", "Scott_Meyers_Effective", "Alphabets+and+Words".
    s = s.replace('_', " ");
    if spaces <= 1 {
        // Only a "+" between two words: "C++" keeps its pluses.
        let cs: Vec<char> = s.chars().collect();
        s = cs
            .iter()
            .enumerate()
            .map(|(i, &c)| if c == '+' && i > 0 && cs[i - 1].is_alphanumeric() && cs.get(i + 1).is_some_and(|n| n.is_alphanumeric()) { ' ' } else { c })
            .collect();
    }
    let dashes = s.matches('-').count();
    if (spaces == 0 && dashes >= 1 && !s.chars().any(|c| c.is_ascii_digit())) || (spaces <= 1 && dashes >= 2) {
        s = s.replace('-', " ");
    }
    let mut s = one_line(s.trim_matches([' ', '-', ',', ';', ':']));
    // "Uwe Schöning, Jacobo Torán - The Satisfiability Problem": the title,
    // when the file says who wrote it and that's who comes first.
    if let (Some(author), Some(i)) = (stored_author, s.find(" - ")) {
        let words = |t: &str| t.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() >= 3).map(str::to_lowercase).collect::<Vec<_>>();
        let by = words(author);
        let (left, right) = (&s[..i], s[i + 3..].trim());
        if !by.is_empty() && words(left).iter().any(|w| by.contains(w)) && right.chars().count() >= 4 {
            s = right.to_string();
        }
    }
    // All lower case: start with a capital.
    if !s.is_empty() && !s.chars().any(char::is_uppercase) {
        let mut c = s.chars();
        if let Some(f) = c.next() {
            s = f.to_uppercase().chain(c).collect();
        }
    }
    // Nothing worth reading left (an id, a code): the stored title, if it
    // reads like one.
    let says_little = had_id || !s.contains(' ') || s.chars().count() < 4;
    if says_little {
        if let Some(t) = stored_title.map(one_line).filter(|t| good_stored_title(t)) {
            return t;
        }
    }
    if s.chars().count() < 2 {
        raw
    } else {
        s
    }
}

/// A title stored in a file that reads like one: words, not "Microsoft Word
/// - draft3.doc", a file name, or a placeholder.
fn good_stored_title(t: &str) -> bool {
    let low = t.to_lowercase();
    let n = t.chars().count();
    (4..=160).contains(&n)
        && t.contains(' ')
        && t.chars().any(char::is_alphabetic)
        && !["microsoft word", "untitled", "title", "slide 1", "powerpoint presentation", "document"].iter().any(|b| low.starts_with(b))
        && ![".doc", ".pdf", ".tex", ".dvi", ".indd", ".qxd", ".ps", "\\", "/"].iter().any(|b| low.contains(b))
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

/// The library's writer thread. Writing a large library (and on a phone, a
/// slow flash chip) took long enough to stall a frame; now the UI only
/// leaves the bytes here and goes on.
mod writer {
    use std::path::PathBuf;
    use std::sync::{Condvar, Mutex, OnceLock};

    #[derive(Default)]
    struct State {
        /// The newest copy not yet written; a newer one replaces it.
        next: Option<(PathBuf, Vec<u8>)>,
        /// Copies handed over, and copies written (or given up on).
        queued: u64,
        done: u64,
    }

    struct Shared {
        state: Mutex<State>,
        /// Rung when a copy arrives, and again when one is written.
        bell: Condvar,
    }

    fn shared() -> &'static Shared {
        static SHARED: OnceLock<Shared> = OnceLock::new();
        SHARED.get_or_init(|| {
            let s = Shared { state: Mutex::new(State::default()), bell: Condvar::new() };
            let spawned = std::thread::Builder::new().name("folio-save".into()).spawn(run);
            if let Err(e) = spawned {
                log::error!("library writer: {e}");
            }
            s
        })
    }

    pub fn queue(path: PathBuf, bytes: Vec<u8>) {
        let s = shared();
        let mut st = s.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.next.is_some() {
            // The older copy is dropped unwritten: count it as done.
            st.done += 1;
        }
        st.next = Some((path, bytes));
        st.queued += 1;
        s.bell.notify_all();
    }

    pub fn flush() {
        let s = shared();
        let mut st = s.state.lock().unwrap_or_else(|e| e.into_inner());
        let want = st.queued;
        while st.done < want {
            // A writer that died would leave this waiting forever; a few
            // seconds is more than any real write takes.
            let (g, t) = s.bell.wait_timeout(st, std::time::Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner());
            st = g;
            if t.timed_out() {
                if let Some((path, bytes)) = st.next.take() {
                    write(&path, &bytes);
                    st.done += 1;
                }
                break;
            }
        }
    }

    fn run() {
        let s = shared();
        loop {
            let (path, bytes) = {
                let mut st = s.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(job) = st.next.take() {
                        break job;
                    }
                    st = s.bell.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            };
            write(&path, &bytes);
            let mut st = s.state.lock().unwrap_or_else(|e| e.into_inner());
            st.done += 1;
            s.bell.notify_all();
        }
    }

    /// Write-then-rename, so a crash mid-save never truncates the library.
    pub(super) fn write(path: &std::path::Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        match std::fs::write(&tmp, bytes) {
            Ok(()) => {
                if let Err(e) = std::fs::rename(&tmp, path) {
                    log::error!("saving the library: {e}");
                }
            }
            Err(e) => log::error!("saving the library: {e}"),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_newest_copy_is_written_and_flush_waits_for_it() {
            let dir = std::env::temp_dir().join(format!("folio-writer-{}", uuid::Uuid::new_v4()));
            let path = dir.join("lib.json");
            for i in 0..50 {
                super::queue(path.clone(), format!("{{\"n\":{i}}}").into_bytes());
            }
            super::flush();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"n\":49}");
            assert!(!path.with_extension("json.tmp").exists());
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_lose_what_download_sites_add() {
        let t = |n: &str| display_title(n, None);
        assert_eq!(t("[Mathematik fur Anwendungen_ 3] Uwe Schöning, Jacobo Torán - The Satisfiability Problem_ Algorithms and Analyses (2013, Lehmanns Media)"), "Uwe Schöning, Jacobo Torán - The Satisfiability Problem: Algorithms and Analyses");
        assert_eq!(t("Geometry Revealed _ A Jacob's Ladder to Modern Higher -- Marcel Berger (auth_) -- 2010 Springer"), "Geometry Revealed: A Jacob's Ladder to Modern Higher");
        assert_eq!(t("Halpern, Joseph Y - Reasoning about uncertainty (2003, The MIT Press) - libgen.li"), "Halpern, Joseph Y - Reasoning about uncertainty");
        assert_eq!(t("Introduction to Algorithms, 4th Edition{Thomas H. Cormen}(2022)"), "Introduction to Algorithms, 4th Edition");
        assert_eq!(t("Peter van Inwagen - Metaphysics (2024, Routledge) [10.4324_9781003355304]"), "Peter van Inwagen - Metaphysics");
        assert_eq!(t("critica-de-la-razon-instrumental"), "Critica de la razon instrumental");
        assert_eq!(t("Scott_Meyers_Effective_Modern_C++"), "Scott Meyers Effective Modern C++");
        assert_eq!(t("Alphabets+and+Words"), "Alphabets and Words");
        assert_eq!(t("Apéndice de Karatani.pdf (annotated) (1)"), "Apéndice de Karatani (annotated) (1)");
        assert_eq!(t("• Digital Signal Processing by Paolo Prandoni"), "Digital Signal Processing by Paolo Prandoni");
        assert_eq!(t("414799091-Balaguer-Platonism-and-Anti-Platonism"), "Balaguer Platonism and Anti Platonism");
        // Names that need nothing keep their shape.
        assert_eq!(t("A First Course in Category Theory (Agore)"), "A First Course in Category Theory (Agore)");
        assert_eq!(t("Open Logic - Set Theory"), "Open Logic - Set Theory");
        assert_eq!(t("Agent-Based Distributed IDA* Search Algorithm"), "Agent-Based Distributed IDA* Search Algorithm");
        assert_eq!(t("C++23 The Complete Guide"), "C++23 The Complete Guide");
        assert_eq!(t("Mereology"), "Mereology");
    }

    #[test]
    fn the_author_in_front_gives_way_to_the_title() {
        let name = "[Mathematik fur Anwendungen_ 3] Uwe Schöning, Jacobo Torán - The Satisfiability Problem_ Algorithms and Analyses (2013, Lehmanns Media)";
        assert_eq!(display_title_by(name, None, Some("Schöning, Uwe; Torán, Jacobo")), "The Satisfiability Problem: Algorithms and Analyses");
        // Not the author: the name stays whole.
        assert_eq!(display_title_by("Open Logic - Modal Logic", None, Some("Richard Zach")), "Open Logic - Modal Logic");
        assert_eq!(display_title_by("Open Logic - Modal Logic", None, None), "Open Logic - Modal Logic");
    }

    #[test]
    fn a_name_that_says_nothing_takes_the_stored_title() {
        assert_eq!(display_title("04194-Aguilera-VenturaC", Some("Epistemic planning with knowledge bases")), "Epistemic planning with knowledge bases");
        assert_eq!(display_title("FixedPointTheory", Some("Fixed Point Theory and Applications")), "Fixed Point Theory and Applications");
        assert_eq!(display_title("FixedPointTheory", Some("Microsoft Word - fpt.doc")), "FixedPointTheory");
        assert_eq!(display_title("Planning Algorithms", Some("Something Else Entirely")), "Planning Algorithms");
    }

    fn topic(id: &str, name: &str, parent: Option<&str>) -> Topic {
        Topic::new(id.into(), name.into(), "#ffffff".into(), parent.map(Into::into))
    }

    #[test]
    fn topics_form_a_tree() {
        let mut d = AppData { topics: vec![topic("b", "Zoology", None), topic("a", "Algebra", None), topic("c", "Rings", Some("a")), topic("e", "Fields", Some("a")), topic("d", "Ideals", Some("c"))], ..Default::default() };
        let order = |d: &AppData, skip| d.topic_tree(skip).iter().map(|r| (r.id.clone(), r.depth)).collect::<Vec<_>>();
        let s = |v: &[(&str, usize)]| v.iter().map(|(a, b)| (a.to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(order(&d, false), s(&[("b", 0), ("a", 0), ("c", 1), ("d", 2), ("e", 1)]));
        d.topics_az = true;
        assert_eq!(order(&d, false), s(&[("a", 0), ("e", 1), ("c", 1), ("d", 2), ("b", 0)]));
        d.topics.iter_mut().find(|t| t.id == "c").unwrap().folded = true;
        assert_eq!(order(&d, true), s(&[("a", 0), ("e", 1), ("c", 1), ("b", 0)]));
        assert_eq!(d.topic_subtree("a"), ["a", "c", "d", "e"].iter().map(|x| x.to_string()).collect());
        assert_eq!(d.topic_path("d"), "Algebra / Rings / Ideals");
    }

    #[test]
    fn a_topic_can_show_in_two_places() {
        // AI > Planning; Robotics. Planning shows in Robotics too.
        let mut d = AppData { topics: vec![topic("ai", "AI", None), topic("pl", "Planning", Some("ai")), topic("sub", "Search", Some("pl")), topic("ro", "Robotics", None)], ..Default::default() };
        assert!(d.set_also("pl", "ro", true));
        // Not into its own parent, itself or what is inside it.
        assert!(!d.set_also("pl", "ai", true));
        assert!(!d.set_also("pl", "pl", true));
        assert!(!d.set_also("pl", "sub", true));
        // Robotics shows Planning and what is inside it; no copy is made.
        assert_eq!(d.topics.len(), 4);
        assert!(d.topic_subtree("ro").contains("pl") && d.topic_subtree("ro").contains("sub"));
        assert!(!d.topic_home_subtree("ro").contains("pl"));
        let rows = d.topic_tree_links(false);
        let refs: Vec<_> = rows.iter().filter(|r| r.link_in.is_some()).map(|r| (r.id.as_str(), r.link_in.as_deref().unwrap(), r.depth)).collect();
        assert_eq!(refs, vec![("pl", "ro", 1)]);
        assert_eq!(d.topic_tree(false).len(), 4);
        // Deleting the host drops the reference.
        d.topics.retain(|t| t.id != "ro");
        d.mend_topic_tree();
        assert!(d.topic("pl").unwrap().also.is_empty());
    }

    #[test]
    fn broken_topic_links_are_mended() {
        let mut d = AppData { topics: vec![topic("a", "A", Some("b")), topic("b", "B", Some("a")), topic("c", "C", Some("gone")), topic("x", "X", Some("x"))], ..Default::default() };
        d.mend_topic_tree();
        assert!(d.topics.iter().find(|t| t.id == "c").unwrap().parent.is_none());
        assert!(d.topics.iter().find(|t| t.id == "x").unwrap().parent.is_none());
        // The loop is broken somewhere, and every topic shows once.
        assert_eq!(d.topic_tree(false).len(), 4);
    }

    #[test]
    fn text_boxes_wrap() {
        // One unit per character.
        let m = |s: &str| s.chars().count() as f32;
        assert_eq!(text_box_lines("one two\nthree", None, m), ["one two", "three"]);
        assert_eq!(text_box_lines("the quick brown fox", Some(9.0), m), ["the quick", "brown fox"]);
        assert_eq!(text_box_lines("abcdefghij xy", Some(4.0), m), ["abcd", "efgh", "ij", "xy"]);
        assert_eq!(text_box_lines("", Some(4.0), m), [""]);
    }

    #[test]
    fn text_style_is_left_out_when_plain() {
        let h = PdfHighlight { id: "a".into(), kind: MarkKind::Text, size: 14.0, ..Default::default() };
        let json = serde_json::to_string(&h).unwrap();
        assert!(!json.contains("font") && !json.contains("wrap"), "{json}");
        let h2 = PdfHighlight { style: TextStyle { font: TextFont::Serif, bold: true, wrap: true, ..Default::default() }, ..h };
        let back: PdfHighlight = serde_json::from_str(&serde_json::to_string(&h2).unwrap()).unwrap();
        assert_eq!(back.style, h2.style);
    }
}
