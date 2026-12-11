//! DjVu documents, through `djvu-rs` (MIT, pure Rust, written from the
//! public DjVu specification: IW44 wavelet images, JB2 bilevel masks, BZZ,
//! the hidden text layer, NAVM bookmarks and hyperlinks).
//!
//! Pages are measured in points like a PDF's (a DjVu page is `width` pixels
//! at `dpi`), so the reader treats both the same way.

use crate::pdf::{CharBox, LinkBox, LinkTarget, OutlineItem, PageImage};
use djvu_rs::djvu_render::{render_pixmap, RenderOptions, Resampling};
use djvu_rs::text::{TextZone, TextZoneKind};
use djvu_rs::{DjVuBookmark, DjVuDocument, Rotation};

pub struct DjvuDoc {
    doc: DjVuDocument,
    pub page_count: u32,
    /// Displayed size of every page, in points.
    sizes: Vec<(f32, f32)>,
    /// Component id of every page (bookmarks and links may name a page by it).
    page_ids: Vec<String>,
}

impl DjvuDoc {
    pub fn open(path: &str) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        Self::from_bytes(&bytes, std::path::Path::new(path).parent())
    }

    /// Parse a document. An "indirect" DjVu book is an index file next to
    /// one file per page, found in `dir`.
    pub fn from_bytes(bytes: &[u8], dir: Option<&std::path::Path>) -> Result<Self, String> {
        let doc = match DjVuDocument::parse(bytes) {
            Ok(d) => d,
            Err(e) => match dir {
                Some(dir) => DjVuDocument::parse_from_dir(bytes, dir).map_err(|_| e.to_string())?,
                None => return Err(e.to_string()),
            },
        };
        let page_count = doc.page_count() as u32;
        if page_count == 0 {
            return Err(crate::i18n::tr("This DjVu file has no pages.").to_string());
        }
        let sizes = (0..page_count as usize)
            .map(|i| {
                doc.page(i)
                    .map(|p| {
                        let dpi = p.dpi().max(1) as f32;
                        let (w, h) = (p.width() as f32 * 72.0 / dpi, p.height() as f32 * 72.0 / dpi);
                        if turned(p.rotation()) {
                            (h, w)
                        } else {
                            (w, h)
                        }
                    })
                    .unwrap_or((612.0, 792.0))
            })
            .collect();
        let page_ids = doc
            .component_directory()
            .map(|dir| dir.into_iter().filter(|c| c.kind == 'P').map(|c| c.id).collect())
            .unwrap_or_default();
        Ok(Self { doc, page_count, sizes, page_ids })
    }

    pub fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        self.sizes.get(page as usize).copied()
    }

    /// Render a page at `scale` pixels per point.
    pub fn render(&self, page: u32, scale: f32) -> Result<PageImage, String> {
        let p = self.doc.page(page as usize).map_err(|e| e.to_string())?;
        let dpi = p.dpi().max(1) as f32;
        // The compositor's size is in the page's own (unrotated) frame.
        let k = scale * 72.0 / dpi;
        let w = ((p.width() as f32 * k).round() as u32).max(1);
        let h = ((p.height() as f32 * k).round() as u32).max(1);
        // A page drawn smaller than it was scanned is composited at twice
        // the size and averaged down (calm, readable text; Lanczos looks
        // much the same but takes several times as long); a bigger one gets
        // smooth glyph edges instead of blocky pixels.
        let ss = if k < 1.0 { 2 } else { 1 };
        let opts = RenderOptions {
            width: w * ss,
            height: h * ss,
            aa: ss == 2,
            resampling: Resampling::Bilinear,
            mask_aa: true,
            // Show what can be decoded of a damaged page rather than nothing.
            permissive: true,
            ..Default::default()
        };
        let pm = render_pixmap(p, &opts).map_err(|e| e.to_string())?;
        let (width, height) = (pm.width as usize, pm.height as usize);
        let mut rgba = pm.data;
        rgba.truncate(width * height * 4);
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok(PageImage { width, height, rgba })
    }

    /// The page's hidden text (OCR), as glyph boxes in points: what search,
    /// selection and copying work from. Empty when the page has no text layer.
    pub fn char_boxes(&self, page: u32) -> Vec<CharBox> {
        let Ok(p) = self.doc.page(page as usize) else { return Vec::new() };
        let k = 72.0 / p.dpi().max(1) as f32;
        let (dw, dh) = if turned(p.rotation()) { (p.height(), p.width()) } else { (p.width(), p.height()) };
        // Rotated to how the page is shown, still in its pixels.
        let Ok(Some(layer)) = p.text_layer_at_size(dw as u32, dh as u32) else { return Vec::new() };
        let mut words = Vec::new();
        let mut line = 0usize;
        for z in &layer.zones {
            collect_words(z, &mut line, &mut words);
        }
        let mut out = Vec::new();
        for (i, w) in words.iter().enumerate() {
            let chars: Vec<char> = w.text.chars().filter(|c| !c.is_control()).collect();
            if chars.is_empty() {
                continue;
            }
            let (x, y, ww, hh) = (w.x as f32 * k, w.y as f32 * k, w.w as f32 * k, w.h as f32 * k);
            match &w.chars {
                // Each letter's own box, when the file has them.
                Some(boxes) if boxes.len() == chars.len() => {
                    for (c, b) in chars.iter().zip(boxes) {
                        out.push(CharBox { ch: *c, x: b.0 as f32 * k, y, w: b.2 as f32 * k, h: hh });
                    }
                }
                // Otherwise the word's box, shared out evenly.
                _ => {
                    let cw = ww / chars.len() as f32;
                    for (j, c) in chars.iter().enumerate() {
                        out.push(CharBox { ch: *c, x: x + cw * j as f32, y, w: cw, h: hh });
                    }
                }
            }
            // A space after each word: across the gap to the next word on
            // the line, or nothing at the end of a line (so a search still
            // finds words split over two lines).
            let next = words.get(i + 1);
            let end = x + ww;
            let gap = match next {
                Some(n) if n.line == w.line => (n.x as f32 * k - end).max(0.0),
                _ => 0.0,
            };
            out.push(CharBox { ch: ' ', x: end, y, w: gap, h: hh });
        }
        out
    }

    /// The page's hyperlinks: other pages of the book, or web addresses.
    pub fn links(&self, page: u32) -> Vec<LinkBox> {
        let Ok(p) = self.doc.page(page as usize) else { return Vec::new() };
        let Ok(areas) = p.hyperlinks() else { return Vec::new() };
        let k = 72.0 / p.dpi().max(1) as f32;
        let (pw, ph) = (p.width() as f32, p.height() as f32);
        let rot = p.rotation();
        let mut out = Vec::new();
        for a in areas {
            use djvu_rs::annotation::Shape;
            let r = match &a.shape {
                Shape::Rect(r) | Shape::Oval(r) | Shape::Text(r) => (r.x as f32, r.y as f32, r.width as f32, r.height as f32),
                Shape::Poly(pts) if !pts.is_empty() => {
                    let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0 as f32), b.max(p.0 as f32)));
                    let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1 as f32), b.max(p.1 as f32)));
                    (x0, y0, x1 - x0, y1 - y0)
                }
                _ => continue,
            };
            // Annotation areas have their origin at the bottom left.
            let (x, y, w, h) = (r.0, ph - r.1 - r.3, r.2, r.3);
            let (x, y, w, h) = match rot {
                Rotation::Rot180 => (pw - x - w, ph - y - h, w, h),
                Rotation::Cw90 => (ph - y - h, x, h, w),
                Rotation::Ccw90 => (y, pw - x - w, h, w),
                _ => (x, y, w, h),
            };
            let Some(target) = self.target(&a.url) else { continue };
            out.push(LinkBox { x: x * k, y: y * k, w: w * k, h: h * k, target });
        }
        out
    }

    /// Where a DjVu address leads: `#12`, `#page=12`, `#+1`, a page's
    /// component name, or the web.
    fn target(&self, url: &str) -> Option<LinkTarget> {
        let url = url.trim();
        if url.is_empty() {
            return None;
        }
        match url.strip_prefix('#') {
            Some(frag) => self.page_of(frag).map(|p| LinkTarget::Page(p, None)),
            None => Some(LinkTarget::Url(url.to_string())),
        }
    }

    fn page_of(&self, frag: &str) -> Option<u32> {
        let n = page_number(frag).or_else(|| self.page_ids.iter().position(|id| id == frag).map(|i| i as u32))?;
        (n < self.page_count).then_some(n)
    }

    /// The bookmarks (NAVM), flattened with levels.
    pub fn outline(&self) -> Vec<OutlineItem> {
        let mut out = Vec::new();
        fn walk(d: &DjvuDoc, items: &[DjVuBookmark], level: u32, out: &mut Vec<OutlineItem>) {
            for b in items {
                if out.len() > 5000 || level > 32 {
                    return;
                }
                let title = b.title.split_whitespace().collect::<Vec<_>>().join(" ");
                if !title.is_empty() {
                    let page = b.url.strip_prefix('#').and_then(|f| d.page_of(f));
                    out.push(OutlineItem { level, title, page });
                }
                walk(d, &b.children, level + 1, out);
            }
        }
        walk(self, self.doc.bookmarks(), 0, &mut out);
        out
    }

    /// Metadata and the text of the first pages, for search and topics.
    pub fn profile(&self) -> crate::organize::DocProfile {
        let meta = self.doc.metadata().ok().flatten().unwrap_or_default();
        let mut text = String::new();
        for i in 0..self.page_count.min(4) {
            if let Ok(Some(t)) = self.doc.page(i as usize).and_then(|p| p.text()) {
                for c in t.chars() {
                    text.push(if c.is_control() && c != '\n' { ' ' } else { c });
                }
                text.push('\n');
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
        let mut language = String::new();
        for (k, v) in &meta.extra {
            if k.eq_ignore_ascii_case("language") || k.eq_ignore_ascii_case("lang") {
                language = v.clone();
            }
        }
        crate::organize::DocProfile {
            title: meta.title.unwrap_or_default(),
            author: meta.author.unwrap_or_default(),
            subject: meta.subject.unwrap_or_default(),
            keywords: meta.keywords.unwrap_or_default(),
            language,
            text,
            outline: self.outline().iter().filter(|o| o.level <= 1).take(300).map(|o| o.title.as_str()).collect::<Vec<_>>().join("\n"),
            pages: self.page_count,
            aspect: self.page_size(0).map_or(0.0, |(w, h)| if h > 0.0 { w / h } else { 0.0 }),
            created: String::new(),
        }
    }
}

/// Whether a page is shown turned a quarter.
fn turned(r: Rotation) -> bool {
    matches!(r, Rotation::Cw90 | Rotation::Ccw90)
}

/// A page number in a DjVu link (`12`, `page=12`, `page_12`, `+1`), 0-based.
fn page_number(frag: &str) -> Option<u32> {
    let digits = frag.strip_prefix("page").map(|r| r.trim_start_matches(['=', '_'])).unwrap_or(frag).trim();
    let n: i64 = digits.trim_start_matches('+').parse().ok()?;
    Some((n.max(1) - 1) as u32)
}

/// A word of the text layer, in displayed page pixels.
struct Word {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    text: String,
    line: usize,
    /// Its letters' boxes `(x, y, w, h)`, when the file has them.
    chars: Option<Vec<(u32, u32, u32, u32)>>,
}

fn collect_words(z: &TextZone, line: &mut usize, out: &mut Vec<Word>) {
    match z.kind {
        TextZoneKind::Word => {
            let chars: Vec<_> = z.children.iter().filter(|c| c.kind == TextZoneKind::Character).map(|c| (c.rect.x, c.rect.y, c.rect.width, c.rect.height)).collect();
            let text = z.text.trim().to_string();
            if !text.is_empty() {
                out.push(Word { x: z.rect.x, y: z.rect.y, w: z.rect.width, h: z.rect.height, text, line: *line, chars: (!chars.is_empty()).then_some(chars) });
            }
        }
        // A line with no words below it: split it on spaces.
        TextZoneKind::Line if z.children.is_empty() => {
            *line += 1;
            let words: Vec<&str> = z.text.split_whitespace().collect();
            let total: usize = words.iter().map(|w| w.chars().count() + 1).sum::<usize>().max(1);
            let mut at = 0usize;
            for w in words {
                let n = w.chars().count();
                let x = z.rect.x + (z.rect.width as u64 * at as u64 / total as u64) as u32;
                let ww = (z.rect.width as u64 * n as u64 / total as u64) as u32;
                out.push(Word { x, y: z.rect.y, w: ww, h: z.rect.height, text: w.to_string(), line: *line, chars: None });
                at += n + 1;
            }
            *line += 1;
        }
        TextZoneKind::Character => {}
        kind => {
            if kind == TextZoneKind::Line {
                *line += 1;
            }
            for c in &z.children {
                collect_words(c, line, out);
            }
            if kind == TextZoneKind::Line {
                *line += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_numbers_in_links() {
        assert_eq!(page_number("12"), Some(11));
        assert_eq!(page_number("page=3"), Some(2));
        assert_eq!(page_number("page_1"), Some(0));
        assert_eq!(page_number("+2"), Some(1));
        assert_eq!(page_number("p0003.djvu"), None);
    }

    /// Set `FOLIO_TEST_DJVU` to a DjVu file to check opening, rendering and
    /// the text layer on a real book.
    #[test]
    fn real_file() {
        let Some(path) = std::env::var("FOLIO_TEST_DJVU").ok().filter(|p| std::path::Path::new(p).exists()) else { return };
        let d = DjvuDoc::open(&path).expect("opens");
        assert!(d.page_count > 0);
        let (w, h) = d.page_size(0).unwrap();
        assert!(w > 50.0 && h > 50.0, "a page size in points: {w}×{h}");
        for i in 0..d.page_count.min(3) as usize {
            let p = d.doc.page(i).unwrap();
            eprintln!("page {i}: {}×{} px at {} dpi, {:?}", p.width(), p.height(), p.dpi(), p.rotation());
        }
        let t = std::time::Instant::now();
        let img = d.render(0, 1.5).expect("renders");
        eprintln!("page 0 at 1.5: {}×{} in {:?}", img.width, img.height, t.elapsed());
        assert_eq!(img.rgba.len(), img.width * img.height * 4);
        assert!((img.width as f32 - w * 1.5).abs() < 3.0);
        // Not a blank page.
        let dark = img.rgba.chunks_exact(4).filter(|p| p[0] < 100).count();
        assert!(dark > 100, "ink on page 0");
        if let Ok(dir) = std::env::var("FOLIO_TEST_OUT") {
            for (i, s) in [(0u32, 1.5f32), (d.page_count / 2, 1.0), (d.page_count / 2, 3.0)] {
                let img = d.render(i, s).unwrap();
                let buf = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.rgba).unwrap();
                buf.save(format!("{dir}/djvu-p{i}-{s}.png")).unwrap();
            }
        }
        if let Ok(dir) = std::env::var("FOLIO_TEST_OUT") {
            // The text layer drawn over the page: boxes should sit on the words.
            let page = (0..d.page_count).find(|&p| d.char_boxes(p).len() > 200).unwrap_or(0);
            let s = 1.0;
            let img = d.render(page, s).unwrap();
            let mut buf = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.rgba).unwrap();
            for c in d.char_boxes(page).iter().filter(|c| !c.ch.is_whitespace()) {
                let (x0, y0) = ((c.x * s) as u32, (c.y * s) as u32);
                let (x1, y1) = (((c.x + c.w) * s) as u32, ((c.y + c.h) * s) as u32);
                for x in x0..x1.min(buf.width() - 1) {
                    for y in [y0, y1.min(buf.height() - 1)] {
                        buf.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
                    }
                }
            }
            buf.save(format!("{dir}/djvu-text-p{page}.png")).unwrap();
            let text: String = d.char_boxes(page).iter().map(|c| c.ch).collect();
            eprintln!("page {page} text: {}", text.chars().take(200).collect::<String>());
        }
        let mut chars = 0;
        for p in 0..d.page_count.min(10) {
            chars += d.char_boxes(p).len();
        }
        eprintln!("chars in the first pages: {chars}; outline {:?}; profile title {:?}", d.outline().len(), d.profile().title);
    }
}
