//! EPUB books.
//!
//! An EPUB is a zip of XHTML chapters with a manifest (the OPF), a reading
//! order (the spine) and a table of contents (nav document or NCX). Folio
//! reads the chapters with a small CSS engine and lays them out into fixed
//! pages itself — headings, paragraphs, emphasis, lists, pictures, links —
//! so the reader treats a book like any paged document: scrolling, zoom,
//! page previews, contents, search, selection, highlights and the reading
//! position all work the same as for a PDF.
//!
//! Text is drawn with ab_glyph (the rasteriser egui uses) in the bundled
//! Liberation-based serif and mono faces, falling back to egui's own fonts
//! for scripts those lack (Greek, Cyrillic, symbols).
//!
//! The layout is deterministic: the same file always gives the same pages,
//! so page numbers, highlights and reading positions stay put.

use crate::markup::{self, attr, Token};
use crate::pdf::{CharBox, LinkBox, LinkTarget, OutlineItem, PageImage};
use ab_glyph::{point, Font, FontArc, Glyph, PxScale};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::{Arc, OnceLock};

// ── Page geometry (points) ───────────────────────────────────────────────────

/// The page and its text column. Laid out once per run: a computer gets a
/// 6 × 9 inch trade-book page; a phone a narrower, taller one with slightly
/// larger type, so a page fills the screen's width at a comfortable size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub page_w: f32,
    pub page_h: f32,
    pub margin_x: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    /// Body text size.
    pub base: f32,
}

impl Geom {
    /// The fixed page Folio used before books flowed to the screen: still
    /// what covers and quick previews are made from.
    pub fn classic() -> Self {
        if crate::platform::is_phone() && !cfg!(test) {
            Geom { page_w: 340.0, page_h: 600.0, margin_x: 22.0, margin_top: 34.0, margin_bottom: 44.0, base: 12.0 }
        } else {
            Geom { page_w: 432.0, page_h: 648.0, margin_x: 46.0, margin_top: 50.0, margin_bottom: 58.0, base: 11.5 }
        }
    }

    /// Pages the size of the reader's view (`view`, points), so text flows
    /// to fill the screen like an e-reader. `size` scales the type (1 is
    /// normal); `two` lays out for two pages side by side. Lines are kept to
    /// a readable length: on a wide screen the page is narrower than the
    /// view. `margins` scales the space around the text (1 is normal).
    pub fn flowing(view: (f32, f32), size: f32, two: bool, phone: bool, margins: f32) -> Self {
        let base = (if phone { 15.0 } else { 17.0 }) * size.clamp(0.5, 3.0);
        let k = margins.clamp(0.4, 2.0);
        let (vw, vh) = (view.0.max(200.0), view.1.max(200.0));
        let room = if two { (vw - BOOK_SIDES) / 2.0 } else { vw - BOOK_SIDES };
        let margin_x = (base * 2.2 * k).max(room * 0.08 * k).min(room * 0.25);
        let measure = base * 34.0;
        let page_w = room.min(measure + 2.0 * margin_x).max(base * 8.0).round();
        let page_h = (vh - 2.0 * BOOK_TOP_PAD).max(base * 10.0).round();
        Geom { page_w, page_h, margin_x, margin_top: (base * 2.6 * k).round(), margin_bottom: (base * 3.2 * k).round(), base }
    }
}

/// The reader's own margins around a page (see `fit_size` and `TOP_PAD` in
/// app.rs), so a flowing page fills the view at zoom 1.
const BOOK_SIDES: f32 = 40.0;
const BOOK_TOP_PAD: f32 = 12.0;

thread_local! {
    /// The geometry of the book being laid out or drawn on this thread.
    static GEOM_NOW: std::cell::Cell<Option<Geom>> = const { std::cell::Cell::new(None) };
}

fn geom() -> Geom {
    GEOM_NOW.with(|g| g.get()).unwrap_or_else(Geom::classic)
}

/// The page geometry books opened on this thread are laid out for (None:
/// the classic fixed page). The reader's engine thread follows the reader's
/// view with it.
pub fn set_flow(g: Option<Geom>) {
    GEOM_NOW.with(|c| c.set(g));
}

/// Run `f` with `g` as this thread's geometry, then put the old one back.
fn with_geom<R>(g: Geom, f: impl FnOnce() -> R) -> R {
    let old = GEOM_NOW.with(|c| c.replace(Some(g)));
    let out = f();
    GEOM_NOW.with(|c| c.set(old));
    out
}

fn page_w() -> f32 {
    geom().page_w
}
fn page_h() -> f32 {
    geom().page_h
}
fn margin_x() -> f32 {
    geom().margin_x
}
fn margin_top() -> f32 {
    geom().margin_top
}
fn margin_bottom() -> f32 {
    geom().margin_bottom
}
fn content_w() -> f32 {
    let g = geom();
    g.page_w - 2.0 * g.margin_x
}
fn content_h() -> f32 {
    let g = geom();
    g.page_h - g.margin_top - g.margin_bottom
}
fn base_size() -> f32 {
    geom().base
}
/// A glyph that is no word's (see `Gl::pos`).
const NO_WORD: u32 = u32::MAX;
/// Line spacing.
const LEADING: f32 = 1.38;
/// Ink for text, links and the page number.
const INK: [u8; 3] = [0x1b, 0x1b, 0x1b];
const LINK_INK: [u8; 3] = [0x1d, 0x4f, 0x91];
const FOLIO_INK: [u8; 3] = [0x80, 0x80, 0x80];

// ── Fonts ────────────────────────────────────────────────────────────────────

macro_rules! font_file {
    ($name:literal) => {
        include_bytes!(concat!("../assets/fonts/", $name, ".ttf")) as &'static [u8]
    };
}

/// The faces text is drawn in: serif regular, bold, italic, bold italic,
/// then the same in mono, then fallbacks for characters those lack.
struct Faces {
    faces: Vec<FontArc>,
    /// Units per em of each face.
    upem: Vec<f32>,
    /// Serif ascent and descent per point of size.
    asc: f32,
    desc: f32,
}

const MONO: usize = 4;
const FALLBACK: usize = 8;

fn faces() -> &'static Faces {
    static F: OnceLock<Faces> = OnceLock::new();
    F.get_or_init(|| {
        let own = [
            font_file!("text-serif"),
            font_file!("text-serif-bold"),
            font_file!("text-serif-italic"),
            font_file!("text-serif-bolditalic"),
            font_file!("text-mono"),
            font_file!("text-mono-bold"),
            font_file!("text-mono-italic"),
            font_file!("text-mono-bolditalic"),
        ];
        let mut faces: Vec<FontArc> = own.iter().map(|b| FontArc::try_from_slice(b).expect("bundled font")).collect();
        // egui's fonts cover Greek, Cyrillic and many symbols.
        let defs = eframe::egui::FontDefinitions::default();
        for name in ["Ubuntu-Light", "Hack", "NotoEmoji-Regular", "emoji-icon-font"] {
            if let Some(d) = defs.font_data.get(name) {
                let f = match &d.font {
                    std::borrow::Cow::Borrowed(b) => FontArc::try_from_slice(b),
                    std::borrow::Cow::Owned(v) => FontArc::try_from_vec(v.clone()),
                };
                if let Ok(f) = f {
                    faces.push(f);
                }
            }
        }
        let upem: Vec<f32> = faces.iter().map(|f| f.units_per_em().unwrap_or(1000.0)).collect();
        let asc = faces[0].ascent_unscaled() / upem[0];
        let desc = -faces[0].descent_unscaled() / upem[0];
        Faces { faces, upem, asc, desc }
    })
}

impl Faces {
    /// The face to draw `c` in: `primary` when it has the character.
    fn pick(&self, primary: usize, c: char) -> usize {
        if self.faces[primary].glyph_id(c).0 != 0 {
            return primary;
        }
        (FALLBACK..self.faces.len()).find(|&i| self.faces[i].glyph_id(c).0 != 0).unwrap_or(primary)
    }

    fn advance(&self, face: usize, c: char, size: f32) -> f32 {
        let f = &self.faces[face];
        f.h_advance_unscaled(f.glyph_id(c)) * size / self.upem[face]
    }
}

// ── Public API ───────────────────────────────────────────────────────────────

/// What the book says about itself.
#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub title: String,
    pub authors: Vec<String>,
    pub subjects: Vec<String>,
    pub description: String,
    pub language: String,
    pub publisher: String,
}

/// An open book, laid out into pages.
pub struct Book {
    zip: RefCell<zip::ZipArchive<Cursor<Vec<u8>>>>,
    geom: Geom,
    pages: Vec<Page>,
    outline: Vec<OutlineItem>,
    links: Vec<Dest>,
    /// Where each anchor (`file#id`, or a file) landed: page and y.
    anchors: HashMap<String, (u32, f32)>,
    images: Vec<String>,
    /// Decoded pictures, most recently used last.
    image_cache: RefCell<Vec<(u32, Arc<image::RgbaImage>)>>,
}

impl Book {
    /// Open the book laid out for this thread's page geometry (see
    /// `set_flow`; else the classic page).
    pub fn open(path: &str) -> Result<Self, String> {
        Self::open_with(path, geom())
    }

    /// Open the book laid out on pages of `geom`.
    pub fn open_with(path: &str, geom: Geom) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        with_geom(geom, || Self::from_bytes(bytes))
    }

    pub fn geom(&self) -> Geom {
        self.geom
    }

    /// Where each page starts in the text: the number of the first word on
    /// it, counted from the start of the book. It doesn't depend on the page
    /// size, so a place in the book survives laying it out again.
    pub fn page_anchors(&self) -> Vec<u32> {
        self.pages.iter().map(|p| p.pos).collect()
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let mut pkg = Package::read(bytes)?;
        let mut lay = Layout::new();
        let fonts = faces();
        let mut css_cache: HashMap<String, Vec<Rule>> = HashMap::new();
        // A cover page first, unless the book opens with its cover anyway.
        if let Some(cover) = pkg.cover.clone() {
            let first = pkg.spine.first().cloned().and_then(|p| pkg.text(&p));
            if !first.is_some_and(|t| t.contains(cover.rsplit('/').next().unwrap_or(&cover))) {
                let img = lay.image_index(&cover);
                if let Some((w, h)) = pkg.image_size(&cover) {
                    lay.chapter_start("");
                    lay.flow.push(Flow::Figure(Figure { img, x: 0.0, w: w as f32, h: h as f32, full: true, link: None }));
                }
            }
        }
        let spine = pkg.spine.clone();
        for file in &spine {
            let Some(src) = pkg.text(file) else { continue };
            let toks = markup::tokenize(&src);
            // The chapter's style sheets, in order: linked, then inline.
            let mut rules: Vec<Rule> = Vec::new();
            let mut order = 0u32;
            let mut in_style = false;
            for t in &toks {
                match t {
                    Token::Open { name, attrs, .. } if name == "link" => {
                        let is_css = attr(attrs, "rel").is_some_and(|r| r.to_ascii_lowercase().contains("stylesheet"));
                        if let (true, Some(href)) = (is_css, attr(attrs, "href")) {
                            let (p, _) = markup::resolve(file, href);
                            if !css_cache.contains_key(&p) {
                                let parsed = pkg.text(&p).map(|s| parse_css(&s)).unwrap_or_default();
                                css_cache.insert(p.clone(), parsed);
                            }
                            for r in &css_cache[&p] {
                                rules.push(Rule { order, ..r.clone() });
                                order += 1;
                            }
                        }
                    }
                    Token::Open { name, .. } if name == "style" => in_style = true,
                    Token::Close(name) if name == "style" => in_style = false,
                    Token::Text(s) if in_style => {
                        for r in parse_css(s) {
                            rules.push(Rule { order, ..r });
                            order += 1;
                        }
                    }
                    Token::Close(name) if name == "head" => break,
                    _ => {}
                }
            }
            rules.sort_by_key(|r| (r.spec, r.order));
            lay.chapter_start(file);
            let mut b = Builder::new(&mut lay, &mut pkg, file, &rules, fonts);
            b.run(&toks);
        }
        let (pages, anchors) = lay.paginate();
        if pages.is_empty() {
            return Err(crate::i18n::tr("This book has no pages Folio can show.").to_string());
        }
        let mut book = Book {
            zip: RefCell::new(pkg.zip),
            geom: geom(),
            pages,
            outline: Vec::new(),
            links: lay.links,
            anchors,
            images: lay.images,
            image_cache: RefCell::new(Vec::new()),
        };
        let outline: Vec<OutlineItem> = pkg
            .toc
            .iter()
            .filter_map(|(level, title, href)| {
                let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                (!title.is_empty()).then(|| OutlineItem { level: *level, title, page: href.as_deref().and_then(|h| book.anchor(h)).map(|(p, _)| p) })
            })
            .collect();
        book.outline = outline;
        Ok(book)
    }

    pub fn page_count(&self) -> u32 {
        self.pages.len() as u32
    }

    pub fn page_size(&self, _page: u32) -> (f32, f32) {
        (self.geom.page_w, self.geom.page_h)
    }

    /// The page and spot an address inside the book (`file#id`) leads to.
    fn anchor(&self, key: &str) -> Option<(u32, f32)> {
        self.anchors.get(key).copied().or_else(|| self.anchors.get(key.split('#').next().unwrap_or(key)).copied())
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        self.outline.clone()
    }

    /// The page's text as glyph boxes, in points.
    pub fn char_boxes(&self, page: u32) -> Vec<CharBox> {
        let Some(p) = self.pages.get(page as usize) else { return Vec::new() };
        let mut out = Vec::new();
        for r in p.runs.iter().filter(|r| !r.decor) {
            for g in &r.glyphs {
                if g.ch == '\u{ad}' {
                    continue;
                }
                out.push(CharBox { ch: g.ch, x: g.x, y: r.top, w: g.w, h: r.h });
            }
        }
        out
    }

    /// The number of the word each of `char_boxes(page)` belongs to. A
    /// space or a hyphen counts with the word before it.
    pub fn char_words(&self, page: u32) -> Vec<u32> {
        let Some(p) = self.pages.get(page as usize) else { return Vec::new() };
        let mut out: Vec<u32> = Vec::new();
        for r in p.runs.iter().filter(|r| !r.decor) {
            for g in r.glyphs.iter().filter(|g| g.ch != '\u{ad}') {
                out.push(g.pos);
            }
        }
        // Fill the gaps from the word before (or, at the top, the one after).
        let mut last = out.iter().copied().find(|&w| w != NO_WORD).unwrap_or(p.pos);
        for w in &mut out {
            if *w == NO_WORD {
                *w = last;
            } else {
                last = *w;
            }
        }
        out
    }

    pub fn links(&self, page: u32) -> Vec<LinkBox> {
        let Some(p) = self.pages.get(page as usize) else { return Vec::new() };
        p.links
            .iter()
            .filter_map(|(r, l)| {
                let target = match self.links.get(*l as usize)? {
                    Dest::Url(u) => LinkTarget::Url(u.clone()),
                    Dest::Inside(key) => {
                        let (pg, y) = self.anchor(key)?;
                        LinkTarget::Page(pg, Some(y))
                    }
                };
                Some(LinkBox { x: r[0], y: r[1], w: r[2], h: r[3], target })
            })
            .collect()
    }

    /// Render a page at `scale` pixels per point.
    pub fn render(&self, page: u32, scale: f32) -> Result<PageImage, String> {
        with_geom(self.geom, || self.render_now(page, scale))
    }

    /// Render a page with its text and paper recoloured by `tone`, leaving
    /// its photographs as they are (a picture with see-through parts, often
    /// a formula or a drawing in black ink, is recoloured with the text so
    /// it shows on a dark page).
    pub fn render_toned(&self, page: u32, scale: f32, tone: crate::engine::Tone) -> Result<PageImage, String> {
        let mut img = self.render(page, scale)?;
        let p = self.pages.get(page as usize).ok_or("no such page")?;
        // Copy the photographs out, recolour the page, put them back.
        let (w, h) = (img.width, img.height);
        let mut keep: Vec<(usize, usize, usize, usize, Vec<u8>)> = Vec::new();
        for im in &p.images {
            if !self.picture(im.img).is_some_and(|src| opaque(&src)) {
                continue;
            }
            let x0 = ((im.rect[0] * scale).floor().max(0.0) as usize).min(w);
            let y0 = ((im.rect[1] * scale).floor().max(0.0) as usize).min(h);
            let x1 = (((im.rect[0] + im.rect[2]) * scale).ceil() as usize).min(w);
            let y1 = (((im.rect[1] + im.rect[3]) * scale).ceil() as usize).min(h);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let mut px = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
            for y in y0..y1 {
                px.extend_from_slice(&img.rgba[(y * w + x0) * 4..(y * w + x1) * 4]);
            }
            keep.push((x0, y0, x1, y1, px));
        }
        tone.apply(&mut img.rgba);
        for (x0, y0, x1, y1, px) in keep {
            let row = (x1 - x0) * 4;
            for (k, y) in (y0..y1).enumerate() {
                img.rgba[(y * w + x0) * 4..(y * w + x1) * 4].copy_from_slice(&px[k * row..(k + 1) * row]);
            }
        }
        Ok(img)
    }

    fn render_now(&self, page: u32, scale: f32) -> Result<PageImage, String> {
        let p = self.pages.get(page as usize).ok_or("no such page")?;
        let width = ((page_w() * scale).round() as usize).max(1);
        let height = ((page_h() * scale).round() as usize).max(1);
        let mut canvas = Canvas { w: width, h: height, rgba: vec![255u8; width * height * 4] };
        for im in &p.images {
            if let Some(src) = self.picture(im.img) {
                // A picture that fills the page (a cover) runs on into the
                // bands its shape leaves, in the colour of its edges.
                if p.runs.iter().all(|r| r.decor) && p.images.len() == 1 && (im.rect[2] >= page_w() - 1.0 || im.rect[3] >= page_h() - 1.0) {
                    let c = edge_colour(&src);
                    for px in canvas.rgba.chunks_exact_mut(4) {
                        px[..3].copy_from_slice(&c);
                    }
                }
                canvas.picture(&src, im.rect, scale);
            }
        }
        for r in &p.rules {
            canvas.fill(*r, scale, [0x9a, 0x9a, 0x9a]);
        }
        let fonts = faces();
        let mut cache: HashMap<(u8, u16, u32, u8), Option<Bitmap>> = HashMap::new();
        for r in &p.runs {
            let base = (r.base * scale).round() as i32;
            for g in &r.glyphs {
                if g.ch.is_whitespace() || g.ch == '\u{ad}' {
                    continue;
                }
                let x = g.x * scale;
                let frac = ((x - x.floor()) * 4.0).round() as u8 % 4;
                let ix = x.floor() as i32 + if ((x - x.floor()) * 4.0).round() as u8 == 4 { 1 } else { 0 };
                let key = (g.face, fonts.faces[g.face as usize].glyph_id(g.ch).0, (g.size * scale * 16.0).round() as u32, frac);
                let bm = cache.entry(key).or_insert_with(|| raster(fonts, g.face as usize, g.ch, g.size * scale, frac as f32 / 4.0));
                if let Some(bm) = bm {
                    canvas.glyph(bm, ix, base, r.color);
                }
            }
            if r.under {
                let (x0, x1) = (r.glyphs.first().map_or(0.0, |g| g.x), r.glyphs.last().map_or(0.0, |g| g.x + g.w));
                let y = r.base + r.size * 0.12;
                canvas.fill([x0, y, x1 - x0, (r.size * 0.06).max(0.5)], scale, r.color);
            }
        }
        Ok(PageImage { width, height, rgba: canvas.rgba })
    }

    /// The book's cover, `target_w` pixels wide: its cover picture, or else
    /// its first page.
    pub fn cover(&self, target_w: u32) -> Option<PageImage> {
        let first = self.pages.first()?;
        // A first page that is just a picture is the cover.
        if first.runs.iter().all(|r| r.decor) && first.images.len() == 1 {
            if let Some(src) = self.picture(first.images[0].img) {
                let h = (src.height() as f32 * target_w as f32 / src.width().max(1) as f32).round().max(1.0) as u32;
                let img = image::imageops::resize(&*src, target_w.max(1), h, image::imageops::FilterType::CatmullRom);
                let mut rgba = img.into_raw();
                flatten(&mut rgba);
                return Some(PageImage { width: target_w.max(1) as usize, height: h as usize, rgba });
            }
        }
        self.render(0, target_w as f32 / self.geom.page_w).ok()
    }

    /// A picture of the book, decoded (kept for a while: pages share them).
    fn picture(&self, img: u32) -> Option<Arc<image::RgbaImage>> {
        let mut cache = self.image_cache.borrow_mut();
        if let Some(i) = cache.iter().position(|(k, _)| *k == img) {
            let hit = cache.remove(i);
            let out = hit.1.clone();
            cache.push(hit);
            return Some(out);
        }
        let path = self.images.get(img as usize)?;
        let bytes = read_entry(&mut self.zip.borrow_mut(), path)?;
        let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let decoded = Arc::new(decoded);
        cache.push((img, decoded.clone()));
        if cache.len() > 6 {
            cache.remove(0);
        }
        Some(decoded)
    }
}

impl Meta {
    fn profile(&self, text: String) -> crate::organize::DocProfile {
        let mut description = String::new();
        // Descriptions are often HTML.
        for t in markup::tokenize(&self.description) {
            match t {
                Token::Text(s) => description.push_str(&s),
                Token::Open { name, .. } | Token::Close(name) if block_tag(&name) || name == "br" => description.push(' '),
                _ => {}
            }
        }
        let description: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
        crate::organize::DocProfile {
            title: self.title.clone(),
            author: self.authors.join(", "),
            subject: description.chars().take(600).collect(),
            keywords: self.subjects.join("; "),
            language: self.language.clone(),
            // A copyright line naming the publisher helps tell what it is.
            text: if self.publisher.is_empty() { text } else { format!("{}\n{text}", self.publisher) },
            ..Default::default()
        }
    }
}

/// What a book says about itself and the start of its text, without laying
/// it out (for the library: search and topics).
pub fn quick_profile(path: &str) -> Result<crate::organize::DocProfile, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut pkg = Package::read(bytes)?;
    let mut text = String::new();
    for file in pkg.spine.clone() {
        let Some(src) = pkg.text(&file) else { continue };
        let mut skip: Vec<String> = Vec::new();
        let mut in_body = false;
        for t in markup::tokenize(&src) {
            match t {
                Token::Open { name, attrs, selfclosing } => {
                    if name == "body" {
                        in_body = true;
                    }
                    let id = attr(&attrs, "id").unwrap_or("").to_ascii_lowercase();
                    let class = attr(&attrs, "class").unwrap_or("").to_ascii_lowercase();
                    // Leave out boilerplate (Project Gutenberg's licence) and
                    // what isn't text.
                    let boiler = ["pg-header", "pg-footer", "pg-boilerplate"].iter().any(|b| id.starts_with(b) || class.contains(b));
                    if !selfclosing && (boiler || !skip.is_empty() || matches!(name.as_str(), "script" | "style" | "head")) {
                        skip.push(name);
                    } else if !selfclosing && block_tag(&name) {
                        text.push('\n');
                    }
                }
                Token::Close(name) => {
                    if skip.last() == Some(&name) {
                        skip.pop();
                    }
                }
                Token::Text(s) if in_body && skip.is_empty() => {
                    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !one.is_empty() {
                        if !text.ends_with(['\n', ' ']) && s.starts_with(char::is_whitespace) {
                            text.push(' ');
                        }
                        text.push_str(&one);
                        if s.ends_with(char::is_whitespace) {
                            text.push(' ');
                        }
                    }
                }
                _ => {}
            }
        }
        if text.len() > 12_000 {
            break;
        }
    }
    let mut end = text.len().min(12_000);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    Ok(pkg.meta.profile(text.trim().to_string()))
}

/// Just the cover picture of a book, `target_w` wide, without laying it out.
pub fn quick_cover(path: &str, target_w: u32) -> Option<PageImage> {
    let bytes = std::fs::read(path).ok()?;
    let mut pkg = Package::read(bytes).ok()?;
    let cover = pkg.cover.clone()?;
    let bytes = read_entry(&mut pkg.zip, &cover)?;
    let src = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let h = (src.height() as f32 * target_w as f32 / src.width().max(1) as f32).round().max(1.0) as u32;
    let img = image::imageops::resize(&src, target_w.max(1), h, image::imageops::FilterType::CatmullRom);
    let mut rgba = img.into_raw();
    flatten(&mut rgba);
    Some(PageImage { width: target_w.max(1) as usize, height: h as usize, rgba })
}

/// The average colour along a picture's edges (on white).
fn edge_colour(img: &image::RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return [255; 3];
    }
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    let mut add = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        let a = p[3] as u64;
        for k in 0..3 {
            sum[k] += (p[k] as u64 * a + 255 * (255 - a)) / 255;
        }
        n += 1;
    };
    let step = (w.max(h) / 200).max(1);
    for x in (0..w).step_by(step as usize) {
        add(x, 0);
        add(x, h - 1);
    }
    for y in (0..h).step_by(step as usize) {
        add(0, y);
        add(w - 1, y);
    }
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

/// Put transparent pixels on white paper.
fn flatten(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * a + 255 * (255 - a)) / 255) as u8;
            }
            px[3] = 255;
        }
    }
}

// ── The package: container, OPF, contents ────────────────────────────────────

struct Package {
    zip: zip::ZipArchive<Cursor<Vec<u8>>>,
    meta: Meta,
    /// Chapter files in reading order.
    spine: Vec<String>,
    /// Contents: level, title, address (`file#id`).
    toc: Vec<(u32, String, Option<String>)>,
    cover: Option<String>,
}

fn read_entry(zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<Vec<u8>> {
    read_entry_head(zip, name, u64::MAX)
}

/// The first `limit` bytes of a file in the book.
fn read_entry_head(zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str, limit: u64) -> Option<Vec<u8>> {
    let idx = entry_index(zip, name)?;
    let f = zip.by_index(idx).ok()?;
    let mut out = Vec::with_capacity(f.size().min(limit).min(64 << 20) as usize);
    f.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Whether a picture has no see-through parts (checked on a sample).
fn opaque(img: &image::RgbaImage) -> bool {
    let px = img.as_raw();
    let n = px.len() / 4;
    let step = (n / 4096).max(1);
    (0..n).step_by(step).all(|i| px[i * 4 + 3] >= 250)
}

/// Where a file is in the book.
fn entry_index(zip: &zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<usize> {
    zip.index_for_name(name).or_else(|| {
        // Some books get the case of their own file names wrong.
        let lower = name.to_ascii_lowercase();
        zip.file_names().position(|n| n.is_ok_and(|n| n.to_ascii_lowercase() == lower))
    })
}

/// Text from bytes: UTF-8 (with or without a BOM), UTF-16, or Latin-1.
fn decode_text(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if b.len() >= 2 && (b[..2] == [0xff, 0xfe] || b[..2] == [0xfe, 0xff]) {
        let le = b[0] == 0xff;
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let head = String::from_utf8_lossy(&b[..b.len().min(200)]).to_ascii_lowercase();
            if head.contains("iso-8859-1") || head.contains("windows-1252") || head.contains("latin") {
                b.iter().map(|&c| c as char).collect()
            } else {
                String::from_utf8_lossy(b).into_owned()
            }
        }
    }
}

impl Package {
    fn read(bytes: Vec<u8>) -> Result<Self, String> {
        let not_epub = || crate::i18n::tr("This isn't an EPUB book Folio can read.").to_string();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| not_epub())?;
        let container = read_entry(&mut zip, "META-INF/container.xml").map(|b| decode_text(&b));
        let opf_path = container
            .as_deref()
            .and_then(|c| {
                markup::tokenize(c).into_iter().find_map(|t| match t {
                    Token::Open { name, attrs, .. } if name == "rootfile" => attr(&attrs, "full-path").map(str::to_string),
                    _ => None,
                })
            })
            .or_else(|| zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).find(|n| n.to_ascii_lowercase().ends_with(".opf")))
            .ok_or_else(not_epub)?;
        let opf = read_entry(&mut zip, &opf_path).map(|b| decode_text(&b)).ok_or_else(not_epub)?;
        let toks = markup::tokenize(&opf);

        let mut meta = Meta::default();
        // id → (path, media type, properties)
        let mut manifest: HashMap<String, (String, String, String)> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut spine_ids: Vec<String> = Vec::new();
        let mut ncx_id: Option<String> = None;
        let mut cover_id: Option<String> = None;
        let mut field: Option<String> = None;
        let mut buf = String::new();
        let mut in_meta = false;
        for t in &toks {
            match t {
                Token::Open { name, attrs, selfclosing } => match name.as_str() {
                    "metadata" => in_meta = true,
                    "title" | "creator" | "subject" | "description" | "language" | "publisher" if in_meta && !selfclosing => {
                        field = Some(name.clone());
                        buf.clear();
                    }
                    "meta" if attr(attrs, "name") == Some("cover") => cover_id = attr(attrs, "content").map(str::to_string),
                    "item" => {
                        if let (Some(id), Some(href)) = (attr(attrs, "id"), attr(attrs, "href")) {
                            let (p, _) = markup::resolve(&opf_path, href);
                            manifest.insert(id.to_string(), (p, attr(attrs, "media-type").unwrap_or("").to_string(), attr(attrs, "properties").unwrap_or("").to_string()));
                            order.push(id.to_string());
                        }
                    }
                    "spine" => ncx_id = attr(attrs, "toc").map(str::to_string),
                    "itemref" => {
                        if attr(attrs, "linear") != Some("no") {
                            if let Some(id) = attr(attrs, "idref") {
                                spine_ids.push(id.to_string());
                            }
                        }
                    }
                    _ => {}
                },
                Token::Text(s) if field.is_some() => buf.push_str(s),
                Token::Close(name) => {
                    if name == "metadata" {
                        in_meta = false;
                    }
                    if field.as_deref() == Some(name.as_str()) {
                        let v = buf.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !v.is_empty() {
                            match name.as_str() {
                                "title" if meta.title.is_empty() => meta.title = v,
                                "creator" => meta.authors.push(v),
                                "subject" => meta.subjects.push(v),
                                "description" if meta.description.is_empty() => meta.description = buf.trim().to_string(),
                                "language" if meta.language.is_empty() => meta.language = v,
                                "publisher" if meta.publisher.is_empty() => meta.publisher = v,
                                _ => {}
                            }
                        }
                        field = None;
                    }
                }
                _ => {}
            }
        }
        let spine: Vec<String> = spine_ids.iter().filter_map(|id| manifest.get(id)).filter(|(_, mt, _)| !mt.starts_with("image/")).map(|(p, ..)| p.clone()).collect();
        if spine.is_empty() {
            return Err(not_epub());
        }
        let is_image = |mt: &str, p: &str| mt.starts_with("image/") && !mt.contains("svg") || [".jpg", ".jpeg", ".png", ".gif", ".webp"].iter().any(|e| p.to_ascii_lowercase().ends_with(e));
        let cover = order
            .iter()
            .filter_map(|id| manifest.get(id))
            .find(|(p, mt, props)| props.split_whitespace().any(|x| x == "cover-image") && is_image(mt, p))
            .or_else(|| cover_id.as_ref().and_then(|id| manifest.get(id)).filter(|(p, mt, _)| is_image(mt, p)))
            .or_else(|| order.iter().find(|id| id.to_ascii_lowercase().contains("cover")).and_then(|id| manifest.get(id)).filter(|(p, mt, _)| is_image(mt, p)))
            .map(|(p, ..)| p.clone());

        let mut pkg = Package { zip, meta, spine, toc: Vec::new(), cover };
        // Contents: the EPUB 3 nav document, else the EPUB 2 NCX.
        let nav = order.iter().filter_map(|id| manifest.get(id)).find(|(_, _, props)| props.split_whitespace().any(|x| x == "nav")).map(|(p, ..)| p.clone());
        if let Some(nav) = nav {
            if let Some(src) = pkg.text(&nav) {
                pkg.toc = parse_nav(&src, &nav);
            }
        }
        if pkg.toc.is_empty() {
            let ncx = ncx_id
                .and_then(|id| manifest.get(&id).map(|(p, ..)| p.clone()))
                .or_else(|| manifest.values().find(|(_, mt, _)| mt.contains("dtbncx")).map(|(p, ..)| p.clone()));
            if let Some(ncx) = ncx {
                if let Some(src) = pkg.text(&ncx) {
                    pkg.toc = parse_ncx(&src, &ncx);
                }
            }
        }
        Ok(pkg)
    }

    fn text(&mut self, path: &str) -> Option<String> {
        read_entry(&mut self.zip, path).map(|b| decode_text(&b))
    }

    /// A picture's size in pixels, read from its header.
    fn image_size(&mut self, path: &str) -> Option<(u32, u32)> {
        // A book is laid out again at every type size: the sizes found are
        // kept, by the picture's checksum and length.
        static SEEN: OnceLock<std::sync::Mutex<HashMap<(u32, u64), Option<(u32, u32)>>>> = OnceLock::new();
        let key = {
            let idx = entry_index(&self.zip, path)?;
            let f = self.zip.by_index_raw(idx).ok()?;
            (f.crc32(), f.size())
        };
        let seen = SEEN.get_or_init(Default::default);
        if let Some(&got) = seen.lock().ok()?.get(&key) {
            return got;
        }
        let size = |b: &[u8]| image::ImageReader::new(Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok();
        // The size is in the file's first bytes: no need to unpack the whole
        // picture.
        const HEAD: u64 = 64 << 10;
        let head = read_entry_head(&mut self.zip, path, HEAD)?;
        let got = size(&head).or_else(|| if head.len() as u64 >= HEAD { size(&read_entry(&mut self.zip, path)?) } else { None });
        if let Ok(mut m) = seen.lock() {
            if m.len() > 100_000 {
                m.clear();
            }
            m.insert(key, got);
        }
        got
    }
}

/// The EPUB 3 table of contents: the `toc` nav's nested lists.
fn parse_nav(src: &str, base: &str) -> Vec<(u32, String, Option<String>)> {
    let toks = markup::tokenize(src);
    // The nav marked as the table of contents, else the first.
    let navs: Vec<usize> = toks.iter().enumerate().filter(|(_, t)| matches!(t, Token::Open { name, .. } if name == "nav")).map(|(i, _)| i).collect();
    let start = navs
        .iter()
        .copied()
        .find(|&i| matches!(&toks[i], Token::Open { attrs, .. } if attr(attrs, "type").is_some_and(|t| t.contains("toc"))))
        .or(navs.first().copied());
    let Some(start) = start else { return Vec::new() };
    let mut out = Vec::new();
    let mut depth = 0u32;
    let mut cur: Option<(String, Option<String>)> = None;
    let mut nav_depth = 0;
    for t in &toks[start..] {
        match t {
            Token::Open { name, attrs, selfclosing } => match name.as_str() {
                "nav" => nav_depth += 1,
                "ol" | "ul" if !selfclosing => depth += 1,
                "a" | "span" if cur.is_none() && depth > 0 => {
                    let href = attr(attrs, "href").map(|h| {
                        let (p, f) = markup::resolve(base, h);
                        f.map_or(p.clone(), |f| format!("{p}#{f}"))
                    });
                    cur = Some((String::new(), href));
                }
                _ => {}
            },
            Token::Text(s) => {
                if let Some((title, _)) = &mut cur {
                    title.push_str(s);
                }
            }
            Token::Close(name) => match name.as_str() {
                "a" | "span" => {
                    if let Some((title, href)) = cur.take() {
                        out.push((depth.saturating_sub(1), title, href));
                    }
                }
                "ol" | "ul" => depth = depth.saturating_sub(1),
                "nav" => {
                    nav_depth -= 1;
                    if nav_depth <= 0 {
                        break;
                    }
                }
                _ => {}
            },
        }
    }
    out
}

/// The EPUB 2 table of contents (NCX): nested navPoints.
fn parse_ncx(src: &str, base: &str) -> Vec<(u32, String, Option<String>)> {
    let mut out: Vec<(u32, String, Option<String>)> = Vec::new();
    let mut depth = 0u32;
    let mut in_map = false;
    let mut in_text = false;
    let mut title = String::new();
    for t in markup::tokenize(src) {
        match t {
            Token::Open { name, attrs, selfclosing } => match name.as_str() {
                "navmap" => in_map = true,
                "navpoint" if in_map => {
                    depth += 1;
                    title.clear();
                }
                "text" if in_map => in_text = !selfclosing,
                "content" if in_map => {
                    let href = attr(&attrs, "src").map(|h| {
                        let (p, f) = markup::resolve(base, h);
                        f.map_or(p.clone(), |f| format!("{p}#{f}"))
                    });
                    out.push((depth.saturating_sub(1), std::mem::take(&mut title), href));
                }
                _ => {}
            },
            Token::Text(s) if in_text => title.push_str(&s),
            Token::Close(name) => match name.as_str() {
                "text" => in_text = false,
                "navpoint" => depth = depth.saturating_sub(1),
                "navmap" => in_map = false,
                _ => {}
            },
            _ => {}
        }
    }
    out
}

// ── CSS ──────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, PartialEq)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Clone, Debug)]
struct Rule {
    /// Compounds from the outermost ancestor to the element itself.
    sel: Vec<Compound>,
    spec: u32,
    order: u32,
    decls: Vec<(String, String)>,
}

/// Parse a style sheet. Selectors Folio can't evaluate (pseudo-classes,
/// attribute tests, sibling combinators) are skipped, rule by rule.
fn parse_css(src: &str) -> Vec<Rule> {
    let mut clean = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find("/*") {
        clean.push_str(&rest[..i]);
        rest = rest[i + 2..].find("*/").map_or("", |j| &rest[i + 2 + j + 2..]);
    }
    clean.push_str(rest);
    let mut out = Vec::new();
    css_block(&clean, &mut out);
    out
}

fn css_block(src: &str, out: &mut Vec<Rule>) {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // Prelude up to `{` (or `;` for a statement like @import).
        let start = i;
        while i < b.len() && b[i] != b'{' && b[i] != b';' && b[i] != b'}' {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i] != b'{' {
            i += 1;
            continue;
        }
        let prelude = src[start..i].trim();
        // The block, balancing braces.
        let body_start = i + 1;
        let mut depth = 1;
        i += 1;
        while i < b.len() && depth > 0 {
            match b[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body = &src[body_start..i.saturating_sub(1).max(body_start)];
        if let Some(at) = prelude.strip_prefix('@') {
            let at = at.to_ascii_lowercase();
            if at.starts_with("media") && (!at.contains("print") || at.contains("screen") || at.contains("all")) && !at.contains("amzn") {
                css_block(body, out);
            }
            continue;
        }
        let decls: Vec<(String, String)> = body
            .split(';')
            .filter_map(|d| {
                let (k, v) = d.split_once(':')?;
                let v = v.trim().trim_end_matches("!important").trim();
                Some((k.trim().to_ascii_lowercase(), v.to_string()))
            })
            .filter(|(k, v)| !k.is_empty() && !v.is_empty())
            .collect();
        if decls.is_empty() {
            continue;
        }
        for sel in prelude.split(',') {
            if let Some((sel, spec)) = parse_selector(sel) {
                out.push(Rule { sel, spec, order: 0, decls: decls.clone() });
            }
        }
    }
}

fn parse_selector(s: &str) -> Option<(Vec<Compound>, u32)> {
    let s = s.trim();
    if s.is_empty() || s.contains([':', '[', '+', '~', '(']) {
        return None;
    }
    let mut parts = Vec::new();
    let mut spec = 0;
    for word in s.replace('>', " ").split_whitespace() {
        let mut c = Compound::default();
        let mut cur = String::new();
        let mut kind = 't';
        let push = |kind: char, cur: &mut String, c: &mut Compound, spec: &mut u32| {
            if !cur.is_empty() {
                match kind {
                    '#' => {
                        c.id = Some(std::mem::take(cur));
                        *spec += 100;
                    }
                    '.' => {
                        c.classes.push(std::mem::take(cur));
                        *spec += 10;
                    }
                    _ => {
                        let t = std::mem::take(cur).to_ascii_lowercase();
                        if t != "*" {
                            c.tag = Some(t.rsplit('|').next().unwrap_or(&t).to_string());
                            *spec += 1;
                        }
                    }
                }
            }
        };
        for ch in word.chars() {
            if ch == '.' || ch == '#' {
                push(kind, &mut cur, &mut c, &mut spec);
                kind = ch;
            } else {
                cur.push(ch);
            }
        }
        push(kind, &mut cur, &mut c, &mut spec);
        parts.push(c);
    }
    (!parts.is_empty()).then_some((parts, spec))
}

/// An element as selectors see it.
#[derive(Clone, Debug, Default)]
struct El {
    tag: String,
    id: String,
    classes: Vec<String>,
}

impl Compound {
    fn matches(&self, e: &El) -> bool {
        self.tag.as_ref().is_none_or(|t| *t == e.tag) && self.id.as_ref().is_none_or(|i| *i == e.id) && self.classes.iter().all(|c| e.classes.iter().any(|x| x == c))
    }
}

/// A chapter's rules sorted by what their last compound needs of the element
/// (an id, else a class, else a tag), as browsers do: an element is checked
/// only against the rules that could apply to it, not every rule in a book's
/// style sheets (over a thousand in some), and books are laid out again at
/// every type size.
struct RuleIndex<'a> {
    by_id: HashMap<&'a str, Vec<u32>>,
    by_class: HashMap<&'a str, Vec<u32>>,
    by_tag: HashMap<&'a str, Vec<u32>>,
    any: Vec<u32>,
}

impl<'a> RuleIndex<'a> {
    fn new(rules: &'a [Rule]) -> Self {
        let mut ix = RuleIndex { by_id: HashMap::new(), by_class: HashMap::new(), by_tag: HashMap::new(), any: Vec::new() };
        for (i, r) in rules.iter().enumerate() {
            let i = i as u32;
            let Some(last) = r.sel.last() else { continue };
            if let Some(id) = &last.id {
                ix.by_id.entry(id.as_str()).or_default().push(i);
            } else if let Some(c) = last.classes.first() {
                ix.by_class.entry(c.as_str()).or_default().push(i);
            } else if let Some(t) = &last.tag {
                ix.by_tag.entry(t.as_str()).or_default().push(i);
            } else {
                ix.any.push(i);
            }
        }
        ix
    }

    /// The rules that may apply to `e`, in the order given (by priority).
    fn candidates(&self, e: &El) -> Vec<u32> {
        let mut out = self.any.clone();
        out.extend(self.by_tag.get(e.tag.as_str()).into_iter().flatten());
        if !e.id.is_empty() {
            out.extend(self.by_id.get(e.id.as_str()).into_iter().flatten());
        }
        for c in &e.classes {
            out.extend(self.by_class.get(c.as_str()).into_iter().flatten());
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Does `rule` apply to the last element of `path` (outermost first)?
fn rule_matches(rule: &Rule, path: &[El]) -> bool {
    let Some((last, ancestors)) = rule.sel.split_last() else { return false };
    let Some((el, mut up)) = path.split_last() else { return false };
    if !last.matches(el) {
        return false;
    }
    'outer: for c in ancestors.iter().rev() {
        while let Some((a, rest)) = up.split_last() {
            up = rest;
            if c.matches(a) {
                continue 'outer;
            }
        }
        return false;
    }
    true
}

// ── Style ────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Display {
    Block,
    Inline,
    ListItem,
    None,
}

#[derive(Clone, Debug)]
struct Style {
    // Inherited.
    size: f32,
    bold: bool,
    italic: bool,
    mono: bool,
    align: Align,
    indent: f32,
    small_caps: bool,
    upper: bool,
    pre: bool,
    leading: f32,
    hidden: bool,
    under: bool,
    // The element's own.
    display: Display,
    margin: [f32; 4],
    break_before: bool,
    break_after: bool,
    /// 1 superscript, -1 subscript.
    valign: i8,
    width: Option<f32>,
    height: Option<f32>,
}

impl Style {
    fn root() -> Self {
        Style {
            size: base_size(),
            bold: false,
            italic: false,
            mono: false,
            align: Align::Justify,
            indent: 0.0,
            small_caps: false,
            upper: false,
            pre: false,
            leading: LEADING,
            hidden: false,
            under: false,
            display: Display::Block,
            margin: [0.0; 4],
            break_before: false,
            break_after: false,
            valign: 0,
            width: None,
            height: None,
        }
    }

    /// What a child inherits.
    fn inherit(&self) -> Self {
        Style { display: Display::Inline, margin: [0.0; 4], break_before: false, break_after: false, valign: 0, width: None, height: None, ..self.clone() }
    }

    fn face(&self) -> usize {
        (if self.mono { MONO } else { 0 }) + self.bold as usize + 2 * self.italic as usize
    }
}

/// The browser's own defaults, as declarations.
fn ua_decls(tag: &str) -> &'static [(&'static str, &'static str)] {
    match tag {
        "head" | "script" | "style" | "title" | "meta" | "link" | "noscript" | "template" | "button" | "input" | "select" | "textarea" => &[("display", "none")],
        "h1" => &[("display", "block"), ("font-size", "1.6em"), ("font-weight", "bold"), ("margin-top", "1.2em"), ("margin-bottom", "0.6em"), ("text-indent", "0"), ("text-align", "left")],
        "h2" => &[("display", "block"), ("font-size", "1.4em"), ("font-weight", "bold"), ("margin-top", "1.1em"), ("margin-bottom", "0.55em"), ("text-indent", "0"), ("text-align", "left")],
        "h3" => &[("display", "block"), ("font-size", "1.2em"), ("font-weight", "bold"), ("margin-top", "1em"), ("margin-bottom", "0.5em"), ("text-indent", "0"), ("text-align", "left")],
        "h4" | "h5" | "h6" => &[("display", "block"), ("font-size", "1.05em"), ("font-weight", "bold"), ("margin-top", "1em"), ("margin-bottom", "0.5em"), ("text-indent", "0"), ("text-align", "left")],
        "p" => &[("display", "block"), ("margin-top", "0.55em"), ("margin-bottom", "0.55em")],
        "blockquote" => &[("display", "block"), ("margin", "0.6em 1.6em")],
        "pre" => &[("display", "block"), ("font-family", "monospace"), ("white-space", "pre"), ("font-size", "0.88em"), ("margin", "0.6em 0"), ("text-align", "left")],
        "ul" | "ol" => &[("display", "block"), ("margin", "0.5em 0 0.5em 1.6em")],
        "li" => &[("display", "list-item")],
        "dd" => &[("display", "block"), ("margin-left", "1.6em")],
        "dl" | "figure" => &[("display", "block"), ("margin", "0.6em 0")],
        "hr" => &[("display", "block"), ("margin", "0.8em 0")],
        "center" => &[("display", "block"), ("text-align", "center")],
        "figcaption" | "caption" => &[("display", "block"), ("text-align", "center"), ("font-size", "0.9em")],
        "th" => &[("font-weight", "bold")],
        "em" | "i" | "cite" | "var" | "dfn" | "address" => &[("font-style", "italic")],
        "strong" | "b" => &[("font-weight", "bold")],
        "code" | "tt" | "kbd" | "samp" => &[("font-family", "monospace")],
        "small" => &[("font-size", "0.85em")],
        "big" => &[("font-size", "1.15em")],
        "sup" => &[("vertical-align", "super"), ("font-size", "0.7em")],
        "sub" => &[("vertical-align", "sub"), ("font-size", "0.7em")],
        "u" | "ins" => &[("text-decoration", "underline")],
        _ => &[],
    }
}

fn block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html" | "body" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "li" | "dl" | "dt" | "dd" | "pre" | "section" | "article" | "header" | "footer" | "nav" | "aside" | "figure" | "figcaption" | "table" | "tr" | "thead" | "tbody" | "tfoot" | "caption" | "hr" | "center" | "address" | "main" | "hgroup" | "details" | "summary" | "form" | "fieldset" | "legend"
    )
}

/// A length in points. `em` is the size lengths are relative to, `pct` what
/// a percentage is of.
fn length(v: &str, em: f32, pct: f32) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    if v == "0" || v == "auto" || v == "none" {
        return Some(0.0);
    }
    let num = |suffix: &str| v.strip_suffix(suffix).and_then(|n| n.trim().parse::<f32>().ok());
    if let Some(n) = num("rem") {
        return Some(n * base_size());
    }
    if let Some(n) = num("em") {
        return Some(n * em);
    }
    if let Some(n) = num("ex") {
        return Some(n * em * 0.5);
    }
    if let Some(n) = num("%") {
        return Some(n * pct / 100.0);
    }
    if let Some(n) = num("px") {
        return Some(n * 0.75);
    }
    if let Some(n) = num("pt") {
        return Some(n);
    }
    if let Some(n) = num("pc") {
        return Some(n * 12.0);
    }
    if let Some(n) = num("in") {
        return Some(n * 72.0);
    }
    if let Some(n) = num("cm") {
        return Some(n * 72.0 / 2.54);
    }
    if let Some(n) = num("mm") {
        return Some(n * 72.0 / 25.4);
    }
    v.parse::<f32>().ok().map(|n| n * 0.75)
}

/// Compute an element's style from its parent's and the declarations that
/// apply, lowest priority first.
fn compute(parent: &Style, tag: &str, decls: &[(&str, &str)]) -> Style {
    let mut s = parent.inherit();
    s.display = if block_tag(tag) { Display::Block } else { Display::Inline };
    let mut last: HashMap<&str, &str> = HashMap::new();
    for (k, v) in decls {
        // Shorthands expand into their parts.
        match *k {
            "margin" | "padding" => {
                let parts: Vec<&str> = v.split_whitespace().collect();
                let (t, r, b, l) = match parts.len() {
                    1 => (parts[0], parts[0], parts[0], parts[0]),
                    2 => (parts[0], parts[1], parts[0], parts[1]),
                    3 => (parts[0], parts[1], parts[2], parts[1]),
                    4 => (parts[0], parts[1], parts[2], parts[3]),
                    _ => continue,
                };
                let side = if *k == "margin" { ["margin-top", "margin-right", "margin-bottom", "margin-left"] } else { ["padding-top", "padding-right", "padding-bottom", "padding-left"] };
                for (name, val) in side.into_iter().zip([t, r, b, l]) {
                    last.insert(name, val);
                }
            }
            "font" => {
                for w in v.split_whitespace() {
                    match w {
                        "bold" | "bolder" => {
                            last.insert("font-weight", "bold");
                        }
                        "italic" | "oblique" => {
                            last.insert("font-style", "italic");
                        }
                        "monospace" => {
                            last.insert("font-family", "monospace");
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                last.insert(k, v);
            }
        }
    }
    // Size first: other lengths are relative to it.
    if let Some(v) = last.get("font-size") {
        let p = parent.size;
        let v = v.trim().to_ascii_lowercase();
        let size = match v.as_str() {
            "xx-small" => Some(base_size() * 0.6),
            "x-small" => Some(base_size() * 0.75),
            "small" => Some(base_size() * 0.89),
            "medium" => Some(base_size()),
            "large" => Some(base_size() * 1.2),
            "x-large" => Some(base_size() * 1.5),
            "xx-large" => Some(base_size() * 2.0),
            "smaller" => Some(p * 0.83),
            "larger" => Some(p * 1.2),
            _ => {
                // Absolute sizes are taken relative to a 12pt / 16px default,
                // so a book's own size choices scale with Folio's body text.
                if let Some(n) = v.strip_suffix("px").and_then(|n| n.trim().parse::<f32>().ok()) {
                    Some(n / 16.0 * base_size())
                } else if let Some(n) = v.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok()) {
                    Some(n / 12.0 * base_size())
                } else {
                    length(&v, p, p)
                }
            }
        };
        if let Some(sz) = size.filter(|s| *s > 0.0) {
            s.size = sz.clamp(5.0, 64.0);
        }
    }
    let em = s.size;
    for (k, v) in &last {
        let lv = v.trim().to_ascii_lowercase();
        match *k {
            "display" => {
                s.display = match lv.as_str() {
                    "none" => Display::None,
                    "list-item" => Display::ListItem,
                    "block" | "table" | "table-row" | "table-caption" | "flex" | "grid" | "table-row-group" | "table-header-group" | "table-footer-group" => Display::Block,
                    _ => Display::Inline,
                }
            }
            "visibility" if lv == "hidden" || lv == "collapse" => s.hidden = true,
            "visibility" if lv == "visible" => s.hidden = false,
            "font-weight" => s.bold = lv == "bold" || lv == "bolder" || lv.parse::<u32>().is_ok_and(|w| w >= 600),
            "font-style" => s.italic = lv == "italic" || lv == "oblique",
            "font-family" => s.mono = lv.contains("mono") || lv.contains("courier") || lv.contains("consolas"),
            "font-variant" | "font-variant-caps" => s.small_caps = lv.contains("small-caps"),
            "text-transform" => s.upper = lv == "uppercase",
            "text-decoration" | "text-decoration-line" => s.under = lv.contains("underline"),
            "text-align" => {
                s.align = match lv.as_str() {
                    "center" => Align::Center,
                    "right" | "end" => Align::Right,
                    "justify" => Align::Justify,
                    _ => Align::Left,
                }
            }
            "text-indent" => s.indent = length(&lv, em, content_w()).unwrap_or(0.0).clamp(-content_w() / 3.0, content_w() / 3.0),
            "white-space" => s.pre = lv.starts_with("pre") && lv != "pre-line",
            "line-height" => {
                let f = if let Ok(n) = lv.parse::<f32>() { Some(n) } else if lv == "normal" { Some(LEADING) } else { length(&lv, em, em).map(|l| l / em) };
                if let Some(f) = f {
                    s.leading = f.clamp(1.0, 2.6);
                }
            }
            "vertical-align" => {
                s.valign = match lv.as_str() {
                    "super" | "top" | "text-top" => 1,
                    "sub" | "bottom" | "text-bottom" => -1,
                    _ => 0,
                }
            }
            "page-break-before" | "break-before" => s.break_before = matches!(lv.as_str(), "always" | "page" | "left" | "right" | "recto" | "verso"),
            "page-break-after" | "break-after" => s.break_after = matches!(lv.as_str(), "always" | "page" | "left" | "right" | "recto" | "verso"),
            "width" => s.width = length(&lv, em, content_w()).filter(|w| *w > 0.0),
            "height" => s.height = if lv.ends_with('%') { None } else { length(&lv, em, content_h()).filter(|h| *h > 0.0) },
            _ => {}
        }
    }
    // Margins and padding (both just space here).
    let side = |m: &str, p: &str, pct: f32| -> f32 {
        let a = last.get(m).and_then(|v| length(v, em, pct)).unwrap_or(0.0);
        let b = last.get(p).and_then(|v| length(v, em, pct)).unwrap_or(0.0);
        a.max(-content_w() / 4.0) + b.max(0.0)
    };
    s.margin = [
        side("margin-top", "padding-top", content_w()).clamp(0.0, content_h() / 3.0),
        side("margin-right", "padding-right", content_w()).clamp(0.0, content_w() / 3.0),
        side("margin-bottom", "padding-bottom", content_w()).clamp(0.0, content_h() / 3.0),
        side("margin-left", "padding-left", content_w()).clamp(-content_w() / 8.0, content_w() / 3.0),
    ];
    s
}

// ── Layout ───────────────────────────────────────────────────────────────────

/// A glyph of a laid-out line.
#[derive(Clone, Copy, Debug)]
struct Gl {
    /// The number of the word it belongs to (`NO_WORD` for a space, a
    /// hyphen or a list marker).
    pos: u32,
    ch: char,
    face: u8,
    size: f32,
    /// x in points (relative while building, absolute once placed).
    x: f32,
    w: f32,
}

#[derive(Clone, Debug)]
enum Atom {
    Word { gl: Vec<Gl>, w: f32, color: [u8; 3], link: Option<u32>, shift: f32, size: f32, under: bool, brk: bool, shy: bool, pos: u32 },
    Space { w: f32, size: f32, link: Option<u32> },
    Break,
    Image { img: u32, w: f32, h: f32, link: Option<u32> },
    Anchor(String),
}

impl Atom {
    fn width(&self) -> f32 {
        match self {
            Atom::Word { w, .. } | Atom::Space { w, .. } | Atom::Image { w, .. } => *w,
            _ => 0.0,
        }
    }
}

/// A block of text being collected.
struct Para {
    atoms: Vec<Atom>,
    left: f32,
    right: f32,
    indent: f32,
    align: Align,
    leading: f32,
    size: f32,
    keep: bool,
    marker: Option<String>,
    marker_face: usize,
    /// Whitespace collapsing: the last thing added was a space (or nothing).
    space: bool,
    /// Preformatted: spaces at the start of a line stay.
    pre: bool,
}

#[derive(Clone, Debug)]
struct Figure {
    img: u32,
    /// Left edge within the content box; width and height.
    x: f32,
    w: f32,
    h: f32,
    /// A cover-like page: the picture fills the page.
    full: bool,
    link: Option<u32>,
}

/// A run of glyphs on a line, ready to place.
#[derive(Clone, Debug)]
struct LineRun {
    glyphs: Vec<Gl>,
    color: [u8; 3],
    shift: f32,
    size: f32,
    under: bool,
    link: Option<u32>,
}

#[derive(Clone, Debug)]
struct Line {
    h: f32,
    base: f32,
    runs: Vec<LineRun>,
    /// Inline pictures: x, width, height (bottom on the baseline).
    images: Vec<(u32, f32, f32, f32, Option<u32>)>,
    keep: bool,
    anchors: Vec<String>,
    /// The number of the first word on the line.
    pos: Option<u32>,
}

enum Flow {
    Gap(f32),
    Break,
    Line(Line),
    Figure(Figure),
    Rule(f32, f32),
    Anchor(String),
    /// A chapter starts: (its file).
    Chapter(String),
}

/// What is placed on a page (points, page-absolute).
#[derive(Clone, Debug)]
struct PageRun {
    top: f32,
    h: f32,
    base: f32,
    size: f32,
    color: [u8; 3],
    under: bool,
    glyphs: Vec<Gl>,
    /// The page number: drawn, but not part of the text.
    decor: bool,
}

#[derive(Clone, Debug)]
struct PageImg {
    img: u32,
    rect: [f32; 4],
}

#[derive(Default, Clone, Debug)]
struct Page {
    /// The number of the first word on the page (see `Book::page_anchors`).
    pos: u32,
    /// Whether a line of text set `pos` yet.
    has_pos: bool,
    runs: Vec<PageRun>,
    images: Vec<PageImg>,
    rules: Vec<[f32; 4]>,
    links: Vec<([f32; 4], u32)>,
}

enum Dest {
    Url(String),
    /// `file#id`, or a file.
    Inside(String),
}

struct Layout {
    /// Words numbered so far.
    words: u32,
    flow: Vec<Flow>,
    links: Vec<Dest>,
    images: Vec<String>,
    image_ids: HashMap<String, u32>,
}

impl Layout {
    fn new() -> Self {
        Layout { words: 0, flow: Vec::new(), links: Vec::new(), images: Vec::new(), image_ids: HashMap::new() }
    }

    fn image_index(&mut self, path: &str) -> u32 {
        if let Some(&i) = self.image_ids.get(path) {
            return i;
        }
        let i = self.images.len() as u32;
        self.images.push(path.to_string());
        self.image_ids.insert(path.to_string(), i);
        i
    }

    fn chapter_start(&mut self, file: &str) {
        self.flow.push(Flow::Chapter(file.to_string()));
    }

    /// Place the flow on pages.
    fn paginate(&self) -> (Vec<Page>, HashMap<String, (u32, f32)>) {
        let mut pages: Vec<Page> = vec![Page::default()];
        let mut anchors: HashMap<String, (u32, f32)> = HashMap::new();
        let mut y = 0.0f32;
        // Whether the page is still empty, and whether that's because of a
        // forced break (where a chapter's top margin is kept).
        let mut empty = true;
        let mut forced = true;
        let mut full_page = false;
        let mut i = 0;
        let new_page = |pages: &mut Vec<Page>, y: &mut f32, empty: &mut bool| {
            pages.push(Page::default());
            *y = 0.0;
            *empty = true;
        };
        while i < self.flow.len() {
            match &self.flow[i] {
                Flow::Chapter(file) => {
                    if !empty || full_page {
                        new_page(&mut pages, &mut y, &mut empty);
                    }
                    full_page = false;
                    forced = true;
                    anchors.entry(file.clone()).or_insert(((pages.len() - 1) as u32, margin_top()));
                }
                Flow::Break => {
                    if !empty || full_page {
                        new_page(&mut pages, &mut y, &mut empty);
                        full_page = false;
                    }
                    forced = true;
                }
                Flow::Gap(g) => {
                    if !empty {
                        y += g;
                    } else if forced {
                        y += g.min(content_h() / 4.0);
                    }
                }
                Flow::Anchor(a) => {
                    anchors.entry(a.clone()).or_insert(((pages.len() - 1) as u32, margin_top() + y));
                }
                Flow::Rule(x, w) => {
                    if y + 1.0 > content_h() {
                        new_page(&mut pages, &mut y, &mut empty);
                    }
                    let top = margin_top() + y;
                    pages.last_mut().unwrap().rules.push([margin_x() + x, top, *w, 0.6]);
                    y += 1.0;
                    empty = false;
                }
                Flow::Figure(f) => {
                    if f.full {
                        if !empty {
                            new_page(&mut pages, &mut y, &mut empty);
                        }
                        // Fit the page, centred.
                        let k = (page_w() / f.w).min(page_h() / f.h);
                        let (w, h) = (f.w * k, f.h * k);
                        let page = pages.last_mut().unwrap();
                        let rect = [(page_w() - w) / 2.0, (page_h() - h) / 2.0, w, h];
                        page.images.push(PageImg { img: f.img, rect });
                        if let Some(l) = f.link {
                            page.links.push((rect, l));
                        }
                        full_page = true;
                        empty = false;
                        y = content_h();
                    } else {
                        if y + f.h > content_h() && !empty {
                            new_page(&mut pages, &mut y, &mut empty);
                        }
                        let rect = [margin_x() + f.x, margin_top() + y, f.w, f.h];
                        let page = pages.last_mut().unwrap();
                        page.images.push(PageImg { img: f.img, rect });
                        if let Some(l) = f.link {
                            page.links.push((rect, l));
                        }
                        y += f.h;
                        empty = false;
                    }
                    forced = false;
                }
                Flow::Line(line) => {
                    // A heading stays with what follows it.
                    let starts_group = line.keep && !matches!(i.checked_sub(1).map(|p| &self.flow[p]), Some(Flow::Line(l)) if l.keep);
                    let need = if starts_group { self.keep_height(i) } else { line.h };
                    if (y + need > content_h() && !empty) || full_page {
                        new_page(&mut pages, &mut y, &mut empty);
                        full_page = false;
                    }
                    let page_no = (pages.len() - 1) as u32;
                    let top = margin_top() + y;
                    for a in &line.anchors {
                        anchors.entry(a.clone()).or_insert((page_no, top));
                    }
                    let page = pages.last_mut().unwrap();
                    if let (false, Some(p)) = (page.has_pos, line.pos) {
                        page.pos = p;
                        page.has_pos = true;
                    }
                    for r in &line.runs {
                        let mut glyphs = r.glyphs.clone();
                        for g in &mut glyphs {
                            g.x += margin_x();
                        }
                        if let Some(l) = r.link {
                            if let (Some(a), Some(b)) = (glyphs.first(), glyphs.last()) {
                                let rect = [a.x, top, b.x + b.w - a.x, line.h];
                                // One area per link and line.
                                match page.links.last_mut() {
                                    Some((rr, ll)) if *ll == l && (rr[1] - top).abs() < 0.1 => {
                                        let right = (rect[0] + rect[2]).max(rr[0] + rr[2]);
                                        rr[0] = rr[0].min(rect[0]);
                                        rr[2] = right - rr[0];
                                    }
                                    _ => page.links.push((rect, l)),
                                }
                            }
                        }
                        page.runs.push(PageRun { top, h: line.h, base: top + line.base + r.shift, size: r.size, color: r.color, under: r.under, glyphs, decor: false });
                    }
                    for &(img, x, w, h, link) in &line.images {
                        let rect = [margin_x() + x, top + line.base - h, w, h];
                        page.images.push(PageImg { img, rect });
                        if let Some(l) = link {
                            page.links.push((rect, l));
                        }
                    }
                    y += line.h;
                    empty = false;
                    forced = false;
                }
            }
            i += 1;
        }
        // A trailing blank page (a chapter that ended in a break).
        while pages.len() > 1 && pages.last().is_some_and(|p| p.runs.is_empty() && p.images.is_empty() && p.rules.is_empty()) {
            pages.pop();
        }
        // A page with no words (a picture) starts where the next text does.
        let mut next = self.words;
        for p in pages.iter_mut().rev() {
            if p.has_pos {
                next = p.pos;
            } else {
                p.pos = next;
            }
        }
        let n = pages.len() as u32;
        for v in anchors.values_mut() {
            v.0 = v.0.min(n.saturating_sub(1));
        }
        // Page numbers, at the foot of every page but a full-page picture.
        let fonts = faces();
        for (i, p) in pages.iter_mut().enumerate() {
            let full = p.runs.is_empty() && p.images.len() == 1 && p.images[0].rect[2] >= page_w() - 1.0;
            if full || (p.runs.is_empty() && p.images.is_empty()) {
                continue;
            }
            let label = (i + 1).to_string();
            // Small beside the text, at any type size.
            let size = (base_size() * 0.72).max(8.5);
            let mut x = 0.0;
            let mut glyphs = Vec::new();
            for ch in label.chars() {
                let w = fonts.advance(0, ch, size);
                glyphs.push(Gl { pos: NO_WORD, ch, face: 0, size, x, w });
                x += w;
            }
            let x0 = (page_w() - x) / 2.0;
            for g in &mut glyphs {
                g.x += x0;
            }
            let base = page_h() - margin_bottom() / 2.0 + 3.0;
            p.runs.push(PageRun { top: base - size, h: size * 1.2, base, size, color: FOLIO_INK, under: false, glyphs, decor: true });
        }
        (pages, anchors)
    }

    /// Height of the heading lines starting at `i`, plus the first line
    /// after them.
    fn keep_height(&self, i: usize) -> f32 {
        let mut h = 0.0;
        let mut j = i;
        while let Some(f) = self.flow.get(j) {
            match f {
                Flow::Line(l) if l.keep => h += l.h,
                Flow::Gap(g) => h += g,
                Flow::Anchor(_) => {}
                Flow::Line(l) => return h + l.h,
                Flow::Figure(f) if !f.full => return h + f.h.min(content_h() / 3.0),
                _ => return h,
            }
            j += 1;
        }
        h
    }
}

/// Walks a chapter's elements and turns them into flow.
struct Builder<'a> {
    lay: &'a mut Layout,
    pkg: &'a mut Package,
    file: &'a str,
    rules: &'a [Rule],
    index: RuleIndex<'a>,
    fonts: &'static Faces,
    /// Open elements: selector view, style, and what they set up.
    path: Vec<El>,
    stack: Vec<Frame>,
    para: Option<Para>,
    gap: f32,
    /// Anchors waiting for the next thing placed.
    anchors: Vec<String>,
    /// Whether the chapter has any text (a chapter that is one picture
    /// gets a page to itself).
    text_seen: bool,
    /// A list item's marker, for the first line of text it holds.
    marker: Option<String>,
}

struct Frame {
    tag: String,
    style: Style,
    block: bool,
    link: Option<u32>,
    left: f32,
    right: f32,
    /// List numbering (`None` for bullets).
    list: Option<Option<u32>>,
    /// Children of `svg` other than pictures aren't shown.
    svg: bool,
    cells: u32,
}

impl<'a> Builder<'a> {
    fn new(lay: &'a mut Layout, pkg: &'a mut Package, file: &'a str, rules: &'a [Rule], fonts: &'static Faces) -> Self {
        Builder { lay, pkg, file, rules, index: RuleIndex::new(rules), fonts, path: Vec::new(), stack: Vec::new(), para: None, gap: 0.0, anchors: Vec::new(), text_seen: false, marker: None }
    }

    fn style(&self) -> Style {
        self.stack.last().map(|f| f.style.clone()).unwrap_or_else(Style::root)
    }

    fn run(&mut self, toks: &[Token]) {
        let start = self.lay.flow.len();
        let mut in_body = !toks.iter().any(|t| matches!(t, Token::Open { name, .. } if name == "body"));
        for t in toks {
            match t {
                Token::Open { name, attrs, selfclosing } => {
                    if name == "body" {
                        in_body = true;
                    }
                    if !in_body && name != "html" {
                        continue;
                    }
                    self.open(name, attrs);
                    if *selfclosing || is_void(name) {
                        self.close(name);
                    }
                }
                Token::Close(name) => {
                    if !in_body && name != "html" && name != "body" {
                        continue;
                    }
                    // Close up to the matching open element (forgiving
                    // unclosed tags in between); ignore strays.
                    if let Some(pos) = self.stack.iter().rposition(|f| f.tag == *name) {
                        while self.stack.len() > pos {
                            let tag = self.stack.last().unwrap().tag.clone();
                            self.close(&tag);
                        }
                    }
                }
                Token::Text(s) => {
                    if in_body {
                        self.text(s);
                    }
                }
            }
        }
        while let Some(f) = self.stack.last() {
            let tag = f.tag.clone();
            self.close(&tag);
        }
        self.flush();
        for a in std::mem::take(&mut self.anchors) {
            self.lay.flow.push(Flow::Anchor(a));
        }
        // A chapter that is just one picture (a cover, a plate) gets the
        // whole page.
        if !self.text_seen {
            let figs: Vec<usize> = (start..self.lay.flow.len()).filter(|&i| matches!(self.lay.flow[i], Flow::Figure(_))).collect();
            if figs.len() == 1 && !(start..self.lay.flow.len()).any(|i| matches!(self.lay.flow[i], Flow::Line(_))) {
                if let Flow::Figure(f) = &mut self.lay.flow[figs[0]] {
                    f.full = true;
                }
            }
        }
    }

    fn open(&mut self, tag: &str, attrs: &[(String, String)]) {
        let el = El {
            tag: tag.to_string(),
            id: attr(attrs, "id").unwrap_or("").to_string(),
            classes: attr(attrs, "class").unwrap_or("").split_whitespace().map(str::to_string).collect(),
        };
        self.path.push(el);
        let parent = self.style();
        let parent_frame = self.stack.last();
        // Declarations by priority: the browser's, the book's, the element's own.
        let mut decls: Vec<(&str, &str)> = ua_decls(tag).to_vec();
        let rules = self.rules;
        for i in self.index.candidates(self.path.last().expect("just pushed")) {
            let r = &rules[i as usize];
            if rule_matches(r, &self.path) {
                decls.extend(r.decls.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
        }
        let inline_style: Vec<(String, String)> = attr(attrs, "style")
            .map(|s| s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().trim_end_matches("!important").trim().to_string())).collect())
            .unwrap_or_default();
        decls.extend(inline_style.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        if tag == "td" || tag == "th" {
            decls.retain(|(k, _)| *k != "display");
        }
        let mut style = compute(&parent, tag, &decls);
        let in_svg = parent_frame.is_some_and(|f| f.svg);
        if matches!(tag, "html" | "body") {
            style.margin = [0.0; 4];
        }
        let hidden = style.display == Display::None || parent.hidden;
        if hidden || (in_svg && tag != "image") {
            style.hidden = true;
            style.display = Display::Inline;
        }
        let block = !style.hidden && matches!(style.display, Display::Block | Display::ListItem);
        let mut link = parent_frame.and_then(|f| f.link);
        let (pl, pr) = parent_frame.map_or((0.0, 0.0), |f| (f.left, f.right));
        let (mut left, mut right) = (pl, pr);

        // Anchors: any element with an id (and old-style named links).
        let id = attr(attrs, "id").or(if tag == "a" { attr(attrs, "name") } else { None });
        let anchor = id.map(|id| format!("{}#{}", self.file, id));

        if block {
            self.flush();
            if style.break_before {
                self.lay.flow.push(Flow::Break);
                self.gap = 0.0;
            }
            self.gap = self.gap.max(style.margin[0]);
            left += style.margin[3];
            right += style.margin[1];
            if let Some(a) = anchor {
                self.anchors.push(a);
            }
        } else if let Some(a) = anchor {
            match &mut self.para {
                Some(p) => p.atoms.push(Atom::Anchor(a)),
                None => self.anchors.push(a),
            }
        }
        if tag == "a" && !style.hidden {
            if let Some(href) = attr(attrs, "href").map(str::trim).filter(|h| !h.is_empty()) {
                let lower = href.to_ascii_lowercase();
                let dest = if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
                    Some(Dest::Url(href.to_string()))
                } else if lower.contains(':') {
                    None
                } else {
                    let (p, f) = markup::resolve(self.file, href);
                    Some(Dest::Inside(f.map_or(p.clone(), |f| format!("{p}#{f}"))))
                };
                if let Some(d) = dest {
                    link = Some(self.lay.links.len() as u32);
                    self.lay.links.push(d);
                }
            }
        }
        let mut list = None;
        if tag == "ul" {
            list = Some(None);
        } else if tag == "ol" {
            list = Some(Some(attr(attrs, "start").and_then(|s| s.parse().ok()).unwrap_or(1)));
        }
        let frame = Frame { tag: tag.to_string(), style: style.clone(), block, link, left, right, list, svg: in_svg || tag == "svg", cells: 0 };
        // A list item's marker, from the nearest list.
        let mut marker = None;
        if block && style.display == Display::ListItem {
            let numbering = self.stack.iter_mut().rev().find_map(|f| f.list.as_mut());
            marker = Some(match numbering {
                Some(Some(n)) => {
                    let m = format!("{n}.");
                    *n += 1;
                    m
                }
                _ => "•".to_string(),
            });
        }
        if tag == "td" || tag == "th" {
            // Cells of a row sit side by side with a gap.
            if let Some(row) = self.stack.iter_mut().rev().find(|f| f.tag == "tr") {
                row.cells += 1;
                if row.cells > 1 {
                    let size = style.size;
                    let para = self.para_mut();
                    para.atoms.push(Atom::Space { w: size * 1.2, size, link: None });
                    para.space = true;
                }
            }
        }
        self.stack.push(frame);
        if marker.is_some() {
            self.marker = marker;
        }
        match tag {
            "br" if !style.hidden => {
                let p = self.para_mut();
                p.atoms.push(Atom::Break);
                p.space = true;
            }
            "hr" if !style.hidden => {
                self.flush();
                let g = std::mem::take(&mut self.gap);
                self.lay.flow.push(Flow::Gap(g.max(style.size * 0.6)));
                let w = (content_w() - left - right).max(10.0);
                let rw = style.width.unwrap_or(w * 0.4).min(w);
                self.lay.flow.push(Flow::Rule(left + (w - rw) / 2.0, rw));
                self.gap = style.margin[2].max(style.size * 0.6);
            }
            "img" | "image" if !(style.hidden && tag == "img") && !(parent.hidden && tag == "image") => {
                let src = attr(attrs, "src").or_else(|| attr(attrs, "href"));
                if let Some(src) = src {
                    let (p, _) = markup::resolve(self.file, src);
                    self.picture(&p, attrs, &style, link);
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, tag: &str) {
        let Some(frame) = self.stack.pop() else { return };
        self.path.pop();
        debug_assert_eq!(frame.tag, tag);
        if frame.block {
            self.flush();
            self.gap = self.gap.max(frame.style.margin[2]);
            if frame.style.break_after {
                self.lay.flow.push(Flow::Break);
                self.gap = 0.0;
            }
        }
    }

    /// The paragraph inline content goes into, started if needed with the
    /// enclosing block's settings.
    fn para_mut(&mut self) -> &mut Para {
        if self.para.is_none() {
            let block = self.stack.iter().rev().find(|f| f.block);
            let (left, right) = self.stack.last().map_or((0.0, 0.0), |f| (f.left, f.right));
            let st = block.map(|f| f.style.clone()).unwrap_or_else(Style::root);
            let keep = block.is_some_and(|f| matches!(f.tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6"));
            let mut atoms = Vec::new();
            for a in std::mem::take(&mut self.anchors) {
                atoms.push(Atom::Anchor(a));
            }
            self.para = Some(Para {
                atoms,
                left,
                right,
                indent: st.indent,
                align: st.align,
                leading: st.leading,
                size: st.size,
                keep,
                marker: self.marker.take(),
                marker_face: st.face(),
                pre: st.pre,
                space: true,
            });
        }
        self.para.as_mut().unwrap()
    }

    fn text(&mut self, s: &str) {
        let st = self.style();
        if st.hidden || self.stack.is_empty() {
            return;
        }
        // Text directly in a list container or table structure is just
        // indentation whitespace.
        let pre = st.pre;
        if !pre && s.trim().is_empty() && self.para.as_ref().is_none_or(|p| p.atoms.iter().all(|a| matches!(a, Atom::Anchor(_)))) {
            return;
        }
        let link = self.stack.last().and_then(|f| f.link);
        let color = if link.is_some() { LINK_INK } else { INK };
        let face = st.face();
        let size = st.size;
        let shift = match st.valign {
            1 => -size * 0.55,
            -1 => size * 0.25,
            _ => 0.0,
        };
        let fonts = self.fonts;
        let space_w = fonts.advance(face, ' ', size);
        let mut word = String::new();
        let mut words: Vec<Atom> = Vec::new();
        let mut space = self.para.as_ref().is_none_or(|p| p.space);
        let mk_word = |w: &str| -> Atom {
            let mut gl = Vec::new();
            let mut x = 0.0;
            for c in w.chars() {
                let (c, sz) = if st.small_caps && c.is_lowercase() {
                    (c.to_uppercase().next().unwrap_or(c), size * 0.78)
                } else if st.upper {
                    (c.to_uppercase().next().unwrap_or(c), size)
                } else {
                    (c, size)
                };
                let f = fonts.pick(face, c);
                let adv = if c == '\u{ad}' { 0.0 } else { fonts.advance(f, c, sz) };
                gl.push(Gl { pos: NO_WORD, ch: c, face: f as u8, size: sz, x, w: adv });
                x += adv;
            }
            let last = w.chars().last();
            let brk = matches!(last, Some('-' | '—' | '–' | '/')) && w.chars().count() > 1;
            Atom::Word { gl, w: x, color, link, shift, size, under: st.under, brk, shy: false, pos: 0 }
        };
        let push_word = |word: &mut String, words: &mut Vec<Atom>| {
            if word.is_empty() {
                return;
            }
            // Soft hyphens are places a word may break.
            let w = std::mem::take(word);
            let parts: Vec<&str> = w.split('\u{ad}').collect();
            let n = parts.len();
            for (i, part) in parts.into_iter().enumerate() {
                if part.is_empty() {
                    continue;
                }
                let mut a = mk_word(part);
                if let Atom::Word { shy, .. } = &mut a {
                    *shy = i + 1 < n;
                }
                words.push(a);
            }
        };
        for c in s.chars() {
            if pre && c == '\n' {
                push_word(&mut word, &mut words);
                words.push(Atom::Break);
                space = true;
                continue;
            }
            if c.is_whitespace() && c != '\u{a0}' && c != '\u{202f}' {
                push_word(&mut word, &mut words);
                if pre {
                    let n = if c == '\t' { 4 } else { 1 };
                    for _ in 0..n {
                        words.push(Atom::Space { w: space_w, size, link });
                    }
                } else if !space {
                    words.push(Atom::Space { w: space_w, size, link });
                    space = true;
                }
                continue;
            }
            if c == '\u{200b}' || c == '\u{feff}' {
                continue;
            }
            word.push(c);
            space = false;
        }
        push_word(&mut word, &mut words);
        if words.iter().any(|a| matches!(a, Atom::Word { .. })) {
            self.text_seen = true;
        }
        // Number the words: a place in the book that any page size keeps.
        for a in &mut words {
            if let Atom::Word { pos, gl, .. } = a {
                *pos = self.lay.words;
                for g in gl.iter_mut() {
                    g.pos = *pos;
                }
                self.lay.words += 1;
            }
        }
        let para = self.para_mut();
        para.atoms.extend(words);
        para.space = space;
    }

    /// A picture: big ones stand on their own, small ones sit in the text.
    fn picture(&mut self, path: &str, attrs: &[(String, String)], style: &Style, link: Option<u32>) {
        let Some((pw, ph)) = self.pkg.image_size(path) else { return };
        if pw == 0 || ph == 0 {
            return;
        }
        let img = self.lay.image_index(path);
        let ratio = ph as f32 / pw as f32;
        let (left, right) = self.stack.last().map_or((0.0, 0.0), |f| (f.left, f.right));
        let avail = (content_w() - left - right).max(20.0);
        let attr_len = |n: &str| attr(attrs, n).and_then(|v| if v.ends_with('%') { length(v, style.size, avail) } else { v.trim_end_matches("px").parse::<f32>().ok().map(|p| p * 0.75) });
        // Width from the style, the attributes, or the picture itself
        // (at 96 pixels per inch); a percentage of an enclosing block's
        // width counts too (`<div style="width: 60%"><img width=100%>`).
        let outer_w = self.stack.iter().rev().skip(1).find_map(|f| f.style.width);
        let (mut w, mut h) = match (style.width.or_else(|| attr_len("width")), style.height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ratio),
            (None, Some(h)) => (h / ratio, h),
            (None, None) => match attr_len("height") {
                Some(h) => (h / ratio, h),
                None => (pw as f32 * 0.75, ph as f32 * 0.75),
            },
        };
        if let Some(ow) = outer_w.filter(|ow| *ow < w) {
            h *= ow / w;
            w = ow;
        }
        // Never wider than the column or taller than a page.
        if w > avail {
            h *= avail / w;
            w = avail;
        }
        if h > content_h() {
            w *= content_h() / h;
            h = content_h();
        }
        let line = self.style().size * LEADING;
        let alone = self.para.as_ref().is_none_or(|p| p.atoms.iter().all(|a| matches!(a, Atom::Anchor(_) | Atom::Space { .. })));
        if h > line * 2.2 || (alone && w > avail * 0.3) {
            // A figure, centred in the column.
            let anchors: Vec<String> = self.para.take().map(|p| p.atoms.into_iter().filter_map(|a| if let Atom::Anchor(s) = a { Some(s) } else { None }).collect()).unwrap_or_default();
            self.flush();
            self.anchors.extend(anchors);
            for a in std::mem::take(&mut self.anchors) {
                self.lay.flow.push(Flow::Anchor(a));
            }
            let g = std::mem::take(&mut self.gap);
            self.lay.flow.push(Flow::Gap(g.max(line * 0.4)));
            self.lay.flow.push(Flow::Figure(Figure { img, x: left + (avail - w) / 2.0, w, h, full: false, link }));
            self.gap = line * 0.4;
        } else {
            let p = self.para_mut();
            p.atoms.push(Atom::Image { img, w, h, link });
            p.space = false;
        }
    }

    /// Lay out the paragraph collected so far into lines.
    fn flush(&mut self) {
        let Some(para) = self.para.take() else { return };
        let has_content = para.atoms.iter().any(|a| matches!(a, Atom::Word { .. } | Atom::Image { .. }));
        if !has_content {
            // Keep its anchors for what comes next; a paragraph of only
            // line breaks is a blank line.
            let breaks = para.atoms.iter().filter(|a| matches!(a, Atom::Break)).count();
            for a in para.atoms {
                if let Atom::Anchor(s) = a {
                    self.anchors.push(s);
                }
            }
            if breaks > 0 {
                self.gap += para.size * para.leading * (breaks as f32 - 1.0).max(0.0);
            }
            return;
        }
        let g = std::mem::take(&mut self.gap);
        self.lay.flow.push(Flow::Gap(g));
        for a in std::mem::take(&mut self.anchors) {
            self.lay.flow.push(Flow::Anchor(a));
        }
        for line in break_lines(&para, self.fonts) {
            self.lay.flow.push(Flow::Line(line));
        }
    }
}

fn is_void(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "meta" | "link" | "input" | "col" | "area" | "base" | "wbr" | "source" | "embed" | "param" | "track")
}

/// Break a paragraph into lines that fit its width, aligned as it asks.
fn break_lines(para: &Para, fonts: &Faces) -> Vec<Line> {
    let width = (content_w() - para.left - para.right).max(30.0);
    let mut atoms: Vec<Atom> = para.atoms.clone();
    // Drop a break that ends the paragraph: it adds nothing.
    while matches!(atoms.last(), Some(Atom::Break | Atom::Space { .. })) {
        atoms.pop();
    }
    // (start, end, hyphenated, last line of a run ended by a break)
    let mut spans: Vec<(usize, usize, bool, bool)> = Vec::new();
    let mut start = 0usize;
    let skip_spaces = |atoms: &[Atom], mut i: usize| {
        while i < atoms.len() && matches!(atoms[i], Atom::Space { .. }) {
            i += 1;
        }
        i
    };
    let avail_for = |spans: &Vec<(usize, usize, bool, bool)>| if spans.is_empty() { width - para.indent.max(0.0) } else { width };
    let mut i = 0usize;
    let mut w = 0.0f32;
    // Last place the line may break: (end, next start, hyphenated).
    let mut bp: Option<(usize, usize, bool)> = None;
    while i < atoms.len() {
        match &atoms[i] {
            Atom::Break => {
                spans.push((start, i, false, true));
                start = i + 1;
                i = start;
                w = 0.0;
                bp = None;
                continue;
            }
            Atom::Anchor(_) => {}
            Atom::Space { w: sw, .. } => {
                if (start..i).all(|k| matches!(atoms[k], Atom::Space { .. } | Atom::Anchor(_))) && !para.pre {
                    // A space at the start of a line goes.
                    start = i + 1;
                } else {
                    bp = Some((i, i + 1, false));
                    w += sw;
                }
            }
            a => {
                let aw = a.width();
                let avail = avail_for(&spans);
                if w + aw > avail + 0.01 && i > start && !(start..i).all(|k| matches!(atoms[k], Atom::Anchor(_) | Atom::Space { .. })) {
                    match bp {
                        Some((end, next, hy)) => {
                            spans.push((start, end, hy, false));
                            start = skip_spaces(&atoms, next);
                        }
                        None => {
                            spans.push((start, i, false, false));
                            start = i;
                        }
                    }
                    bp = None;
                    // Measure what carries over, and find break points in it.
                    w = 0.0;
                    for k in start..i {
                        w += atoms[k].width();
                        match &atoms[k] {
                            Atom::Space { .. } => bp = Some((k, k + 1, false)),
                            Atom::Word { brk, shy, .. } if *brk || *shy => bp = Some((k + 1, k + 1, *shy)),
                            _ => {}
                        }
                    }
                    continue;
                }
                // A word longer than a whole line: cut it where it fits.
                if aw > avail && i == start {
                    if let Atom::Word { gl, .. } = &atoms[i] {
                        let mut acc = 0.0;
                        let mut cut = 0;
                        for (k, g) in gl.iter().enumerate() {
                            if acc + g.w > avail && k > 0 {
                                break;
                            }
                            acc += g.w;
                            cut = k + 1;
                        }
                        if cut < gl.len() {
                            let (a, b) = split_word(&atoms[i], cut);
                            atoms[i] = a;
                            atoms.insert(i + 1, b);
                            spans.push((start, i + 1, false, false));
                            start = i + 1;
                            i = start;
                            w = 0.0;
                            bp = None;
                            continue;
                        }
                    }
                }
                w += aw;
                if let Atom::Word { brk, shy, .. } = a {
                    if *brk || *shy {
                        bp = Some((i + 1, i + 1, *shy));
                    }
                }
            }
        }
        i += 1;
    }
    if start < atoms.len() || spans.is_empty() {
        spans.push((start, atoms.len(), false, true));
    }

    // Build the lines.
    let mut lines = Vec::new();
    let n = spans.len();
    for (li, &(s, e, hy, last)) in spans.iter().enumerate() {
        let first = li == 0;
        let mut seg: Vec<Atom> = atoms[s..e.min(atoms.len())].to_vec();
        while matches!(seg.last(), Some(Atom::Space { .. })) {
            seg.pop();
        }
        let indent = if first { para.indent } else { 0.0 };
        let avail = width - indent.max(0.0);
        let natural: f32 = seg.iter().map(Atom::width).sum::<f32>() + if hy { fonts.advance(0, '-', para.size) } else { 0.0 };
        let spaces = seg.iter().filter(|a| matches!(a, Atom::Space { .. })).count();
        let justify = para.align == Align::Justify && !para.pre && !last && li + 1 < n && spaces > 0;
        let extra = if justify { ((avail - natural) / spaces as f32).max(0.0) } else { 0.0 };
        // Don't stretch a nearly empty line into a few far-apart words.
        let extra = if extra > para.size * 1.6 { 0.0 } else { extra };
        let mut x = para.left + indent.max(0.0)
            + match para.align {
                Align::Center => ((avail - natural) / 2.0).max(0.0),
                Align::Right => (avail - natural).max(0.0),
                _ => 0.0,
            };
        if first && indent < 0.0 {
            x += indent;
        }
        let mut runs: Vec<LineRun> = Vec::new();
        let mut images = Vec::new();
        let mut anchors = Vec::new();
        let mut max_size: f32 = 0.0;
        let mut img_h: f32 = 0.0;
        for a in &seg {
            match a {
                Atom::Word { gl, w, color, link, shift, size, under, .. } => {
                    let glyphs: Vec<Gl> = gl.iter().map(|g| Gl { x: g.x + x, ..*g }).collect();
                    runs.push(LineRun { glyphs, color: *color, shift: *shift, size: *size, under: *under, link: *link });
                    max_size = max_size.max(if *shift < 0.0 { size * 0.8 } else { *size });
                    x += w;
                }
                Atom::Space { w, size, link } => {
                    let sw = w + extra;
                    // A space is text too (selection, search), drawn as nothing.
                    let g = Gl { pos: NO_WORD, ch: ' ', face: 0, size: *size, x, w: sw };
                    match runs.last_mut() {
                        Some(r) if r.link == *link => r.glyphs.push(g),
                        _ => runs.push(LineRun { glyphs: vec![g], color: INK, shift: 0.0, size: *size, under: false, link: *link }),
                    }
                    x += sw;
                }
                Atom::Image { img, w, h, link } => {
                    images.push((*img, x, *w, *h, *link));
                    img_h = img_h.max(*h);
                    x += w;
                }
                Atom::Anchor(s) => anchors.push(s.clone()),
                Atom::Break => {}
            }
        }
        if hy {
            let g = Gl { pos: NO_WORD, ch: '-', face: 0, size: para.size, x, w: fonts.advance(0, '-', para.size) };
            if let Some(r) = runs.last_mut() {
                r.glyphs.push(g);
            }
        } else {
            // A space ends the line, so words on either side of the break
            // (or of two paragraphs) stay apart for search and copying.
            if let Some(r) = runs.last_mut() {
                let sz = r.size;
                r.glyphs.push(Gl { pos: NO_WORD, ch: ' ', face: 0, size: sz, x, w: 0.0 });
            }
        }
        if max_size == 0.0 {
            max_size = para.size;
        }
        let text_h = max_size * para.leading;
        let half = (text_h - max_size * (fonts.asc + fonts.desc)) / 2.0;
        let mut base = half + max_size * fonts.asc;
        let mut h = text_h;
        if img_h > 0.0 && img_h + 2.0 > base {
            base = img_h + 2.0;
            h = h.max(base + max_size * fonts.desc + half);
        }
        // List marker, hanging in the margin.
        if first {
            if let Some(m) = &para.marker {
                let face = if para.marker_face >= MONO { 0 } else { para.marker_face & !2 };
                let mw: f32 = m.chars().map(|c| fonts.advance(face, c, para.size)).sum();
                let mut mx = para.left - mw - para.size * 0.45;
                let mut glyphs = Vec::new();
                for c in m.chars() {
                    let w = fonts.advance(face, c, para.size);
                    glyphs.push(Gl { pos: NO_WORD, ch: c, face: face as u8, size: para.size, x: mx, w });
                    mx += w;
                }
                glyphs.push(Gl { pos: NO_WORD, ch: ' ', face: 0, size: para.size, x: mx, w: 0.0 });
                runs.insert(0, LineRun { glyphs, color: INK, shift: 0.0, size: para.size, under: false, link: None });
            }
        }
        let pos = seg.iter().find_map(|a| if let Atom::Word { pos, .. } = a { Some(*pos) } else { None });
        lines.push(Line { h, base, runs, images, keep: para.keep, anchors, pos });
    }
    lines
}

fn split_word(a: &Atom, cut: usize) -> (Atom, Atom) {
    let Atom::Word { gl, color, link, shift, size, under, brk, shy, pos, .. } = a else { return (a.clone(), a.clone()) };
    let first: Vec<Gl> = gl[..cut].to_vec();
    let off = gl.get(cut).map_or(0.0, |g| g.x);
    let second: Vec<Gl> = gl[cut..].iter().map(|g| Gl { x: g.x - off, ..*g }).collect();
    let w1: f32 = first.iter().map(|g| g.w).sum();
    let w2: f32 = second.iter().map(|g| g.w).sum();
    (
        Atom::Word { gl: first, w: w1, color: *color, link: *link, shift: *shift, size: *size, under: *under, brk: false, shy: false, pos: *pos },
        Atom::Word { gl: second, w: w2, color: *color, link: *link, shift: *shift, size: *size, under: *under, brk: *brk, shy: *shy, pos: *pos },
    )
}

// ── Drawing ──────────────────────────────────────────────────────────────────

struct Bitmap {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

fn raster(fonts: &Faces, face: usize, ch: char, px: f32, frac: f32) -> Option<Bitmap> {
    let f = &fonts.faces[face];
    let id = f.glyph_id(ch);
    let scale = PxScale::from(px * f.height_unscaled() / fonts.upem[face]);
    let o = f.outline_glyph(Glyph { id, scale, position: point(frac, 0.0) })?;
    let b = o.px_bounds();
    let (w, h) = (b.width().ceil() as usize, b.height().ceil() as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut cov = vec![0u8; w * h];
    o.draw(|x, y, c| {
        let (x, y) = (x as usize, y as usize);
        if x < w && y < h {
            // A touch of gamma: thin strokes stay dark enough to read.
            cov[y * w + x] = (c.clamp(0.0, 1.0).powf(0.8) * 255.0).round() as u8;
        }
    });
    Some(Bitmap { left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, w, h, cov })
}

struct Canvas {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn glyph(&mut self, bm: &Bitmap, x: i32, base: i32, color: [u8; 3]) {
        for gy in 0..bm.h {
            let y = base + bm.top + gy as i32;
            if y < 0 || y as usize >= self.h {
                continue;
            }
            for gx in 0..bm.w {
                let a = bm.cov[gy * bm.w + gx] as u32;
                if a == 0 {
                    continue;
                }
                let px = x + bm.left + gx as i32;
                if px < 0 || px as usize >= self.w {
                    continue;
                }
                let i = (y as usize * self.w + px as usize) * 4;
                for k in 0..3 {
                    let d = self.rgba[i + k] as u32;
                    self.rgba[i + k] = ((color[k] as u32 * a + d * (255 - a)) / 255) as u8;
                }
            }
        }
    }

    fn fill(&mut self, r: [f32; 4], scale: f32, color: [u8; 3]) {
        let x0 = (r[0] * scale).round().max(0.0) as usize;
        let y0 = (r[1] * scale).round().max(0.0) as usize;
        let x1 = ((r[0] + r[2]) * scale).round().min(self.w as f32) as usize;
        let y1 = (((r[1] + r[3]) * scale).round().max(r[1] * scale + 1.0)).min(self.h as f32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * self.w + x) * 4;
                self.rgba[i..i + 3].copy_from_slice(&color);
            }
        }
    }

    fn picture(&mut self, src: &image::RgbaImage, r: [f32; 4], scale: f32) {
        let x0 = (r[0] * scale).round() as i64;
        let y0 = (r[1] * scale).round() as i64;
        let dw = ((r[2] * scale).round() as u32).max(1);
        let dh = ((r[3] * scale).round() as u32).max(1);
        if dw > 8192 || dh > 8192 {
            return;
        }
        use image::imageops::{resize, thumbnail, FilterType};
        let scaled = if src.width() >= dw * 3 && src.height() >= dh * 3 {
            // Much smaller: a fast box filter first, then a good one.
            let t = thumbnail(src, dw * 2, dh * 2);
            resize(&t, dw, dh, FilterType::CatmullRom)
        } else if (src.width(), src.height()) == (dw, dh) {
            src.clone()
        } else {
            resize(src, dw, dh, FilterType::CatmullRom)
        };
        for sy in 0..dh as i64 {
            let y = y0 + sy;
            if y < 0 || y as usize >= self.h {
                continue;
            }
            for sx in 0..dw as i64 {
                let x = x0 + sx;
                if x < 0 || x as usize >= self.w {
                    continue;
                }
                let p = scaled.get_pixel(sx as u32, sy as u32).0;
                let a = p[3] as u32;
                let i = (y as usize * self.w + x as usize) * 4;
                for k in 0..3 {
                    let d = self.rgba[i + k] as u32;
                    self.rgba[i + k] = ((p[k] as u32 * a + d * (255 - a)) / 255) as u8;
                }
            }
        }
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A small EPUB built in memory.
    pub(crate) fn book(chapters: &[(&str, &str)], extra: &[(&str, &[u8])], nav: Option<&str>) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("mimetype", opts).unwrap();
            z.write_all(b"application/epub+zip").unwrap();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
            let mut manifest = String::new();
            let mut spine = String::new();
            for (i, (name, _)) in chapters.iter().enumerate() {
                manifest.push_str(&format!(r#"<item id="c{i}" href="{name}" media-type="application/xhtml+xml"/>"#));
                spine.push_str(&format!(r#"<itemref idref="c{i}"/>"#));
            }
            for (name, _) in extra {
                let mt = if name.ends_with(".png") { "image/png" } else { "text/css" };
                let props = if name.contains("cover") { r#" properties="cover-image""# } else { "" };
                manifest.push_str(&format!(r#"<item id="{name}" href="{name}" media-type="{mt}"{props}/>"#));
            }
            if nav.is_some() {
                manifest.push_str(r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#);
            }
            let opf = format!(
                r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>A Test &amp; Book</dc:title><dc:creator>Ada Lovelace</dc:creator><dc:creator>Charles Babbage</dc:creator><dc:subject>Engines</dc:subject><dc:language>en</dc:language><dc:description>&lt;p&gt;About &lt;b&gt;engines&lt;/b&gt;.&lt;/p&gt;</dc:description></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>"#
            );
            z.start_file("OEBPS/content.opf", opts).unwrap();
            z.write_all(opf.as_bytes()).unwrap();
            for (name, body) in chapters {
                z.start_file(format!("OEBPS/{name}"), opts).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            for (name, bytes) in extra {
                z.start_file(format!("OEBPS/{name}"), opts).unwrap();
                z.write_all(bytes).unwrap();
            }
            if let Some(nav) = nav {
                z.start_file("OEBPS/nav.xhtml", opts).unwrap();
                z.write_all(nav.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    pub(crate) fn xhtml(body: &str) -> String {
        format!(r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title><link rel="stylesheet" href="style.css"/></head><body>{body}</body></html>"#)
    }

    fn page_text(b: &Book, p: u32) -> String {
        b.char_boxes(p).iter().map(|c| c.ch).collect()
    }

    #[test]
    fn css_selectors_and_specificity() {
        let rules = parse_css("/* c */ p { text-indent: 1em } p.noindent, .x { text-indent: 0 } div.chapter p { color: red } a:hover { color: blue } @media print { p { display: none } } @media screen { h1 { text-align: center } }");
        // `a:hover` and the print rule are skipped.
        assert_eq!(rules.len(), 5, "{rules:?}");
        let p = El { tag: "p".into(), ..Default::default() };
        let div = El { tag: "div".into(), classes: vec!["chapter".into()], ..Default::default() };
        assert!(rule_matches(&rules[3], &[div.clone(), El { tag: "span".into(), ..Default::default() }, p.clone()]));
        assert!(!rule_matches(&rules[3], &[p.clone()]));
        assert_eq!(rules[1].spec, 11);
        let noindent = El { classes: vec!["noindent".into()], ..p.clone() };
        assert!(rule_matches(&rules[1], &[noindent]));
        assert!(!rule_matches(&rules[1], &[p]));
    }

    #[test]
    fn styles_compute() {
        let root = Style::root();
        let h = compute(&root, "h1", &[("display", "block"), ("font-size", "200%"), ("text-align", "center"), ("margin", "1em 0 2em")]);
        assert_eq!(h.display, Display::Block);
        assert!((h.size - base_size() * 2.0).abs() < 0.01);
        assert_eq!(h.align, Align::Center);
        assert!((h.margin[0] - base_size() * 2.0).abs() < 0.01, "em is the element's own size");
        assert!((h.margin[2] - base_size() * 4.0).abs() < 0.01);
        let em = compute(&h, "em", ua_decls("em"));
        assert!(em.italic && em.size == h.size && em.align == Align::Center, "inherits");
        assert_eq!(em.margin, [0.0; 4], "margins don't inherit");
        let hidden = compute(&root, "div", &[("display", "none")]);
        assert_eq!(hidden.display, Display::None);
    }

    #[test]
    fn lays_out_a_book() {
        let long: String = (0..400).map(|i| format!("word{i} ")).collect();
        let ch1 = xhtml(&format!(r#"<h1 id="start">Chapter One</h1><p>{long}</p><p>The <em>end</em> of <a href="ch2.xhtml#sec">one</a>.</p>"#));
        let ch2 = xhtml(r#"<h2>Two</h2><p>Before.</p><p id="sec">Section text with Lovelace in it.</p><ul><li>First</li><li>Second</li></ul><img src="pic.png" alt=""/><p>After the picture.</p>"#);
        let nav = r##"<html><body><nav epub:type="toc"><ol><li><a href="ch1.xhtml">One</a></li><li><a href="ch2.xhtml">Two</a><ol><li><a href="ch2.xhtml#sec">A section</a></li></ol></li></ol></nav></body></html>"##;
        let css = b"p { text-indent: 1.5em; margin: 0 } h1 { text-align: center }".to_vec();
        let pic = png(600, 300);
        let bytes = book(&[("ch1.xhtml", &ch1), ("ch2.xhtml", &ch2)], &[("style.css", &css), ("pic.png", &pic)], Some(nav));
        let b = Book::from_bytes(bytes.clone()).expect("opens");
        assert!(b.page_count() >= 3, "a long chapter spills over: {}", b.page_count());

        // Every line stays inside the text column.
        for p in 0..b.page_count() {
            for c in b.char_boxes(p) {
                assert!(c.x >= margin_x() - 0.5 && c.x + c.w <= page_w() - margin_x() + 0.5, "{:?} at {} on page {p}", c.ch, c.x);
                assert!(c.y >= margin_top() - 0.5 && c.y + c.h <= page_h() - margin_bottom() + 0.5, "{:?} at y {}", c.ch, c.y);
            }
        }
        assert!(page_text(&b, 0).starts_with("Chapter One"), "{}", page_text(&b, 0));
        // Words run in order over the pages, each once.
        let all: String = (0..b.page_count()).map(|p| page_text(&b, p)).collect::<Vec<_>>().join(" ");
        let words: Vec<&str> = all.split_whitespace().filter(|w| w.starts_with("word")).collect();
        let missing: Vec<usize> = (0..400).filter(|i| !words.contains(&format!("word{i}").as_str())).collect();
        assert_eq!(words.len(), 400, "missing {missing:?} in {all}");
        assert_eq!(words[399], "word399");

        // Chapter two starts on a page of its own, which the contents knows.
        let two = b.outline.iter().find(|o| o.title == "Two").and_then(|o| o.page).expect("Two in the contents");
        assert!(page_text(&b, two).starts_with("Two"), "{}", page_text(&b, two));
        let sec = b.outline.iter().find(|o| o.title == "A section").expect("nested entry");
        assert_eq!(sec.level, 1);
        assert_eq!(sec.page, Some(two));

        // The link at the end of chapter one leads to the section.
        let link_page = (0..b.page_count()).find(|&p| !b.links(p).is_empty()).expect("a link");
        match &b.links(link_page)[0].target {
            LinkTarget::Page(p, Some(y)) => {
                assert_eq!(*p, two);
                assert!(*y > margin_top() + 10.0, "below the heading: {y}");
            }
            t => panic!("{t:?}"),
        }

        // Search finds text, including across a line break.
        let needle = crate::pdf::normalize_query("lovelace");
        assert_eq!(crate::pdf::find_in_chars(&b.char_boxes(two), &needle).len(), 1);
        let needle = crate::pdf::normalize_query("word10 word11");
        let hits: usize = (0..b.page_count()).map(|p| crate::pdf::find_in_chars(&b.char_boxes(p), &needle).len()).sum();
        assert_eq!(hits, 1);

        // List markers and the picture.
        assert!(page_text(&b, two).contains("• First"), "{}", page_text(&b, two));
        let pics: usize = (0..b.page_count()).map(|p| b.pages[p as usize].images.len()).sum();
        assert_eq!(pics, 1);
        let img = b.render(two, 1.0).unwrap();
        assert_eq!((img.width, img.height), (page_w() as usize, page_h() as usize));
        let red = img.rgba.chunks_exact(4).filter(|p| p[0] > 150 && p[1] < 80).count();
        assert!(red > 10_000, "the picture is drawn: {red}");
        let dark = img.rgba.chunks_exact(4).filter(|p| p[0] < 90).count();
        assert!(dark > 200, "text is drawn: {dark}");

        // Search and topics: metadata and text.
        let dir = std::env::temp_dir().join(format!("folio-epub-book-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.epub");
        std::fs::write(&path, &bytes).unwrap();
        let prof = quick_profile(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(prof.title, "A Test & Book");
        assert_eq!(prof.author, "Ada Lovelace, Charles Babbage");
        assert_eq!(prof.keywords, "Engines");
        assert_eq!(prof.subject, "About engines.");
        assert_eq!(prof.language, "en");
        assert!(prof.text.contains("word5"));
    }

    #[test]
    fn flowing_pages_keep_their_place() {
        let long: String = (0..1500).map(|i| format!("word{i} ")).collect();
        let ch1 = xhtml(&format!("<h1>One</h1><p>{long}</p>"));
        let bytes = book(&[("ch1.xhtml", &ch1)], &[], None);
        let open = |g: Geom| with_geom(g, || Book::from_bytes(bytes.clone()).expect("opens"));
        let small = open(Geom::flowing((900.0, 700.0), 1.0, false, false, 1.0));
        let big = open(Geom::flowing((900.0, 700.0), 1.6, false, false, 1.0));
        assert_eq!(small.page_size(0), (small.geom().page_w, small.geom().page_h));
        // Bigger type, more pages.
        assert!(big.page_count() > small.page_count(), "{} vs {}", big.page_count(), small.page_count());
        // Every page draws at the size it says, with text inside its column.
        let img = big.render(1, 1.0).expect("renders");
        assert_eq!((img.width as f32, img.height as f32), (big.geom().page_w.round(), big.geom().page_h.round()));
        // The anchors climb through the book, and the first word on each
        // page is the word its anchor names (here, "word<n-1>": the heading
        // is word 0).
        for b in [&small, &big] {
            let a = b.page_anchors();
            assert!(a.windows(2).all(|w| w[0] <= w[1]), "{a:?}");
            for p in 1..b.page_count() {
                let first = page_text(b, p).split_whitespace().next().unwrap_or_default().to_string();
                assert_eq!(first, format!("word{}", a[p as usize] - 1), "page {p}");
            }
        }
        // Each glyph knows its word: the text of the chars numbered n is
        // "word<n-1>", on every page, at any size.
        for b in [&small, &big] {
            for p in [0, b.page_count() / 2, b.page_count() - 1] {
                let (chars, words) = (b.char_boxes(p), b.char_words(p));
                assert_eq!(chars.len(), words.len());
                let mut by_word: std::collections::BTreeMap<u32, String> = Default::default();
                for (c, w) in chars.iter().zip(&words) {
                    by_word.entry(*w).or_default().push(c.ch);
                }
                for (w, text) in by_word.iter().filter(|(w, _)| **w > 0) {
                    assert_eq!(text.trim().trim_end_matches('-'), format!("word{}", w - 1).as_str().get(..text.trim().trim_end_matches('-').len()).unwrap_or(""), "page {p}");
                }
            }
        }
        // A place found in one layout is found in the other.
        let at = small.page_anchors()[5];
        let p = big.page_anchors().iter().rposition(|&x| x <= at).unwrap();
        assert!(page_text(&big, p as u32).contains(&format!("word{} ", at - 1)));
    }

    #[test]
    fn justified_lines_fill_the_column() {
        let text: String = (0..120).map(|i| if i % 7 == 0 { "extraordinarily " } else { "a word " }).collect();
        let ch = xhtml(&format!("<p>{text}</p>"));
        let b = Book::from_bytes(book(&[("c.xhtml", &ch)], &[("style.css", b"")], None)).unwrap();
        let chars = b.char_boxes(0);
        // Group glyphs by line; all but the last line end at the right edge.
        let mut lines: Vec<(f32, f32)> = Vec::new();
        for c in chars.iter().filter(|c| !c.ch.is_whitespace()) {
            match lines.last_mut() {
                Some((y, right)) if (*y - c.y).abs() < 0.1 => *right = right.max(c.x + c.w),
                _ => lines.push((c.y, c.x + c.w)),
            }
        }
        assert!(lines.len() > 5);
        for (_, right) in &lines[..lines.len() - 1] {
            assert!((right - (page_w() - margin_x())).abs() < 0.6, "justified to the edge: {right}");
        }
        assert!(lines.last().unwrap().1 < page_w() - margin_x() - 20.0, "the last line isn't stretched");
    }

    #[test]
    fn cover_page_and_quick_reads() {
        let cover = png(400, 600);
        let ch = xhtml("<p>Text.</p>");
        let bytes = book(&[("c.xhtml", &ch)], &[("style.css", b""), ("cover.png", &cover)], None);
        let b = Book::from_bytes(bytes.clone()).unwrap();
        assert_eq!(b.page_count(), 2, "a cover page, then the text");
        assert!(b.char_boxes(0).is_empty());
        let c = b.cover(120).expect("cover");
        assert_eq!((c.width, c.height), (120, 180));
        let dir = std::env::temp_dir().join(format!("folio-epub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.epub");
        std::fs::write(&path, &bytes).unwrap();
        let q = quick_cover(path.to_str().unwrap(), 100).expect("quick cover");
        assert_eq!((q.width, q.height), (100, 150));
        let p = quick_profile(path.to_str().unwrap()).unwrap();
        assert_eq!(p.title, "A Test & Book");
        assert_eq!(p.text, "Text.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn not_an_epub() {
        assert!(Book::from_bytes(b"not a zip".to_vec()).is_err());
    }

    /// Set `FOLIO_TEST_EPUB` to a real book to lay it out, time it, and (with
    /// `FOLIO_TEST_OUT`) write a few pages as PNGs.
    #[test]
    fn real_book() {
        let Some(path) = std::env::var("FOLIO_TEST_EPUB").ok().filter(|p| std::path::Path::new(p).exists()) else { return };
        let t = std::time::Instant::now();
        let b = Book::open(&path).expect("opens");
        eprintln!("{} pages in {:?}; outline {}", b.page_count(), t.elapsed(), b.outline.len());
        for o in b.outline.iter().take(8) {
            eprintln!("  {:?}", o);
        }
        let t = std::time::Instant::now();
        let _ = b.render(b.page_count() / 2, 2.0).unwrap();
        eprintln!("render at 2x: {:?}", t.elapsed());
        if let Ok(dir) = std::env::var("FOLIO_TEST_OUT") {
            let n = b.page_count();
            for p in [0, 1, 2, 3, 4, 5, n / 3, n / 2, n - 1] {
                let img = b.render(p.min(n - 1), 1.5).unwrap();
                let buf = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.rgba).unwrap();
                buf.save(format!("{dir}/epub-p{p}.png")).unwrap();
            }
        }
    }
}
