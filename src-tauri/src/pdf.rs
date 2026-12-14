//! pdfium engine wrapper.
//!
//! We bind pdfium once and *leak* the handle to obtain a `&'static Pdfium`.
//! This lets us keep a `PdfDocument<'static>` open for the lifetime of an open
//! book — pages, text and bounds are then read straight from the parsed
//! document with no re-parsing per page, which keeps scrolling fast.

use crate::model::{text_box_height, text_box_lines, MarkKind, TextAlign, TextFont, TextStyle, TEXT_LEAD, TEXT_PAD};
use pdfium_render::prelude::*;
use std::path::PathBuf;

/// The pdfium shared library, embedded so the executable is self-contained.
/// `build.rs` places the platform library here.
const EMBEDDED_PDFIUM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pdfium_embedded.bin"));

/// Remove the `com.apple.quarantine` attribute from a freshly written file.
///
/// macOS propagates quarantine from a quarantined process to everything it
/// writes, and then refuses to `dlopen` the result unless it is notarised.
/// Opening Folio straight from the downloaded disk image is exactly that case,
/// so the library we just extracted would be unloadable. The bytes came from
/// inside our own executable, so clearing the flag adds no exposure.
#[cfg(target_os = "macos")]
fn strip_quarantine(path: &std::path::Path) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let (Ok(p), Ok(name)) = (
        CString::new(path.as_os_str().as_bytes()),
        CString::new("com.apple.quarantine"),
    ) else {
        return;
    };
    // SAFETY: both pointers are valid NUL-terminated C strings that outlive the
    // call. Failure (usually "attribute not present") is expected and ignored.
    unsafe {
        libc::removexattr(p.as_ptr(), name.as_ptr(), 0);
    }
}

/// Extract the embedded pdfium library to a cache directory and return the
/// directory it was written to, so it can be added to the load search path.
///
/// Best-effort: returns `None` if the library could not be written (e.g. a
/// read-only cache), in which case the caller falls back to the other search
/// locations. The extracted copy is reused across runs when it already matches
/// the embedded bytes.
fn extracted_pdfium_dir() -> Option<PathBuf> {
    if EMBEDDED_PDFIUM.is_empty() {
        return None;
    }
    let libname = Pdfium::pdfium_platform_library_name();
    let dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("folio")
        .join("pdfium");
    let target = dir.join(&libname);

    let up_to_date = std::fs::metadata(&target)
        .map(|m| m.len() == EMBEDDED_PDFIUM.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::create_dir_all(&dir).ok()?;
        // Write to a temp file and rename so a concurrent run never sees a
        // half-written library.
        let mut tmp_name = libname.clone();
        tmp_name.push(".tmp");
        let tmp = dir.join(&tmp_name);
        std::fs::write(&tmp, EMBEDDED_PDFIUM).ok()?;
        std::fs::rename(&tmp, &target).ok()?;
    }
    #[cfg(target_os = "macos")]
    strip_quarantine(&target);
    Some(dir)
}

/// Files this big are read from disk as needed, not held in memory.
const LAZY_FROM: u64 = 24 << 20;

/// One rendered page as RGBA8, ready to upload as an egui texture.
pub struct PageImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// A single glyph's box in page points, converted to a top-left origin.
#[derive(Clone, Copy)]
pub struct CharBox {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where a link in a page goes.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    /// A page of this document (0-based), and a spot on it in points from the
    /// top when the link names one (citations, references, sections).
    Page(u32, Option<f32>),
    /// A web address.
    Url(String),
}

/// A clickable area of a page, in page points with a top-left origin.
#[derive(Clone, Debug)]
pub struct LinkBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub target: LinkTarget,
}

/// One entry in a document's table of contents (outline / bookmarks).
#[derive(Clone, Debug)]
pub struct OutlineItem {
    pub level: u32,
    pub title: String,
    pub page: Option<u32>, // 0-based target page, if the bookmark has a destination
}

pub struct Engine {
    pdfium: &'static Pdfium,
}

pub struct Doc {
    inner: PdfDocument<'static>,
    pub page_count: u32,
}

impl Engine {
    pub fn new() -> Result<Self, String> {
        // Search a few likely locations for the shared library. Copies shipped
        // next to the executable come first: inside a macOS .app the library in
        // `Contents/Frameworks` is covered by the bundle's code signature,
        // whereas the extracted fallback below is not, and Gatekeeper may
        // refuse to load it. The embedded copy is the last resort, so a bare
        // executable still works with no library shipped alongside it.
        // Android: the library is packaged in the APK and found by name.
        #[cfg(target_os = "android")]
        if let Ok(b) = Pdfium::bind_to_library("libpdfium.so") {
            return Ok(Self { pdfium: Box::leak(Box::new(Pdfium::new(b))) });
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::var_os("FOLIO_PDFIUM_DIR") {
            dirs.push(PathBuf::from(d));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(p) = exe.parent() {
                dirs.push(p.to_path_buf());
                dirs.push(p.join("pdfium"));
                // Inside a macOS .app the executable lives in `Contents/MacOS`;
                // shared libraries belong in the sibling `Contents/Frameworks`.
                #[cfg(target_os = "macos")]
                if let Some(contents) = p.parent() {
                    dirs.push(contents.join("Frameworks"));
                }
            }
        }
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pdfium"));
        if let Some(d) = extracted_pdfium_dir() {
            dirs.push(d);
        }

        // Keep every failure: "not found" on its own is indistinguishable from
        // "found but refused to load", which is the interesting case.
        let mut bindings = None;
        let mut attempts: Vec<String> = Vec::new();
        for d in &dirs {
            let path = Pdfium::pdfium_platform_library_name_at_path(d);
            match Pdfium::bind_to_library(&path) {
                Ok(b) => {
                    bindings = Some(b);
                    break;
                }
                Err(e) => attempts.push(format!("  {}: {e}", path.display())),
            }
        }
        let bindings = bindings
            .or_else(|| Pdfium::bind_to_system_library().ok())
            .ok_or_else(|| {
                format!(
                    "{} could not be loaded. Tried:\n{}",
                    Pdfium::pdfium_platform_library_name().to_string_lossy(),
                    attempts.join("\n")
                )
            })?;

        let pdfium: &'static Pdfium = Box::leak(Box::new(Pdfium::new(bindings)));
        Ok(Self { pdfium })
    }

    /// The library itself, for the PDF Lab's whole-file tools.
    pub(crate) fn pdfium(&self) -> &'static Pdfium {
        self.pdfium
    }

    /// Open a document. A file of ordinary size is read fully into memory
    /// rather than handed to pdfium by path: pdfium would otherwise keep
    /// reading it lazily, so another program writing over it (or, on Windows,
    /// anything even renaming it) while it is open would corrupt the document
    /// or fail outright. A big book is worth reading lazily: its pages come
    /// from disk as they are needed. Folio's own saves replace the file
    /// instead of writing over it, so an open one keeps its old contents
    /// (except on Windows, where everything is read into memory).
    pub fn open(&self, path: &str) -> Result<Doc, String> {
        self.open_checked(path).map(|(d, _)| d)
    }

    /// `open`, also telling whether the file may hold highlights Folio saved
    /// into it (see `may_hold_folio_marks`).
    pub fn open_checked(&self, path: &str) -> Result<(Doc, bool), String> {
        let lazy = cfg!(unix) && std::fs::metadata(path).is_ok_and(|m| m.len() >= LAZY_FROM);
        let (loaded, marks) = if lazy {
            let marks = file_may_hold_folio_marks(path).map_err(|e| e.to_string())?;
            (self.pdfium.load_pdf_from_file(path, None), marks)
        } else {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let marks = may_hold_folio_marks(&bytes);
            (self.pdfium.load_pdf_from_byte_vec(bytes, None), marks)
        };
        let inner = loaded.map_err(|e| match e {
                PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                    crate::i18n::tr("This document has a password. Folio can't open those yet.").to_string()
                }
                other => format!("{other:?}"),
            })?;
        let page_count = inner.pages().len() as u32;
        Ok((Doc { inner, page_count }, marks))
    }

    /// Open a document only to read from it, briefly (a library profile):
    /// pdfium reads just the parts it needs from disk instead of the whole
    /// file, so a big book costs no more than a small one.
    pub fn open_to_read(&self, path: &str) -> Result<Doc, String> {
        let inner = self.pdfium.load_pdf_from_file(path, None).map_err(|e| format!("{e:?}"))?;
        let page_count = inner.pages().len() as u32;
        Ok(Doc { inner, page_count })
    }

    /// Render page 0 of `path` at `target_w` pixels wide, for a library cover.
    /// Read lazily from disk (only page 0 is needed, and nothing is written).
    pub fn thumbnail(&self, path: &str, target_w: u32) -> Result<PageImage, String> {
        let inner = self.pdfium.load_pdf_from_file(path, None).map_err(|e| format!("{e:?}"))?;
        let page_count = inner.pages().len() as u32;
        let doc = Doc { inner, page_count };
        let (w_pts, _) = doc.page_size(0).ok_or_else(|| "empty document".to_string())?;
        let scale = (target_w as f32 / w_pts).max(0.01);
        doc.render(0, scale)
    }
}

impl Doc {
    /// Whether the document carries digital signatures. Saving rewrites the
    /// whole file, which would invalidate them.
    pub fn is_signed(&self) -> bool {
        !self.inner.signatures().is_empty()
    }

    /// The displayed page size without loading the page (which parses all of
    /// its content): pdfium reads it from the page's boxes and rotation alone.
    /// Sizing every page of a long book this way takes milliseconds instead of
    /// seconds.
    pub fn quick_page_size(&self, page_index: u32) -> Option<(f32, f32)> {
        let r = self.inner.pages().page_size(page_index as u16).ok()?;
        let (w, h) = (r.width().value, r.height().value);
        (w > 0.0 && h > 0.0).then_some((w, h))
    }

    /// Page size in points (unscaled), as displayed — crop box, rotated.
    pub fn page_size(&self, page_index: u32) -> Option<(f32, f32)> {
        let pages = self.inner.pages();
        let page = pages.get(page_index as u16).ok()?;
        Some(self.display_size(&page))
    }

    /// Displayed page size in points: the crop box, with width/height swapped
    /// for 90°/270° rotation — the same frame `char_boxes` maps glyphs into.
    fn display_size(&self, page: &PdfPage) -> (f32, f32) {
        let (l, b, r, t) = self.effective_box(page);
        let (bw, bh) = ((r - l).max(1.0), (t - b).max(1.0));
        match page_rotation_degrees(page) {
            90 | 270 => (bh, bw),
            _ => (bw, bh),
        }
    }

    /// Render a page at `scale` pixels-per-point, composited over white.
    pub fn render(&self, page_index: u32, scale: f32) -> Result<PageImage, String> {
        let pages = self.inner.pages();
        let page = pages.get(page_index as u16).map_err(|e| format!("{e:?}"))?;

        let (w_pts, h_pts) = self.display_size(&page);
        let w_px = ((w_pts * scale).round() as i32).max(1);
        let h_px = ((h_pts * scale).round() as i32).max(1);

        // Screen-quality rendering: anti-aliased text, paths and images, with
        // form-field contents and annotations drawn as other viewers show them.
        let bitmap = page
            .render_with_config(
                &PdfRenderConfig::new()
                    .set_target_width(w_px)
                    .set_target_height(h_px)
                    .set_clear_color(PdfColor::WHITE)
                    .render_form_data(true)
                    .render_annotations(true)
                    .set_text_smoothing(true)
                    .set_path_smoothing(true)
                    .set_image_smoothing(true),
            )
            .map_err(|e| format!("{e:?}"))?;

        let width = bitmap.width() as usize;
        let height = bitmap.height() as usize;
        let mut rgba = bitmap.as_rgba_bytes();
        drop(bitmap);

        // Composite over white so transparent PDF backgrounds read as paper.
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a != 255 {
                let ia = 255 - a;
                px[0] = ((px[0] as u32 * a + 255 * ia) / 255) as u8;
                px[1] = ((px[1] as u32 * a + 255 * ia) / 255) as u8;
                px[2] = ((px[2] as u32 * a + 255 * ia) / 255) as u8;
                px[3] = 255;
            }
        }

        Ok(PageImage { width, height, rgba })
    }

    /// Per-character boxes for a page, in *rendered-image* points with a
    /// top-left origin — i.e. aligned with what `render` produces, so overlays
    /// sit exactly on the glyphs. This accounts for the crop box (glyph coords
    /// are in page user space, which may have a non-zero origin) and for page
    /// rotation (pdfium renders rotated; the text layout is not).
    /// The page's links (internal jumps and web addresses) with their areas.
    pub fn links(&self, page_index: u32) -> Vec<LinkBox> {
        let pages = self.inner.pages();
        let Ok(page) = pages.get(page_index as u16) else {
            return Vec::new();
        };
        let (box_left, box_bottom, box_right, box_top) = self.effective_box(&page);
        let bw = (box_right - box_left).max(1.0);
        let bh = (box_top - box_bottom).max(1.0);
        let rot = page_rotation_degrees(&page);
        // A destination's spot as points from the top of its page.
        let spot = |d: &PdfDestination| -> Option<f32> {
            let idx = d.page_index().ok()?;
            let y = match d.view_settings().ok()? {
                PdfDestinationViewSettings::SpecificCoordinatesAndZoom(_, Some(y), _) => y.value,
                PdfDestinationViewSettings::FitPageHorizontallyToWindow(Some(y)) => y.value,
                PdfDestinationViewSettings::FitBoundsHorizontallyToWindow(Some(y)) => y.value,
                _ => return None,
            };
            let target = pages.get(idx).ok()?;
            let (_, _, _, top) = self.effective_box(&target);
            Some((top - y).max(0.0))
        };
        let mut out = Vec::new();
        for link in page.links().iter() {
            let Ok(r) = link.rect() else { continue };
            let local = |d: &PdfDestination| d.page_index().ok().map(|i| LinkTarget::Page(i as u32, spot(d)));
            let mut target = link.destination().as_ref().and_then(local);
            if target.is_none() {
                if let Some(a) = link.action() {
                    if let Some(l) = a.as_local_destination_action() {
                        target = l.destination().ok().as_ref().and_then(local);
                    } else if let Some(u) = a.as_uri_action() {
                        target = u.uri().ok().filter(|u| !u.is_empty()).map(LinkTarget::Url);
                    }
                }
            }
            let Some(target) = target else { continue };
            let (ul, ur) = (r.left().value - box_left, r.right().value - box_left);
            let (vb, vt) = (r.bottom().value - box_bottom, r.top().value - box_bottom);
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (u, v) in [(ul, vb), (ur, vb), (ul, vt), (ur, vt)] {
                let (x, y) = map_rot(u, v, bw, bh, rot);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            out.push(LinkBox { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0), target });
        }
        out
    }

    pub fn char_boxes(&self, page_index: u32) -> Vec<CharBox> {
        let pages = self.inner.pages();
        let Ok(page) = pages.get(page_index as u16) else {
            return Vec::new();
        };

        // Effective visible box (crop box if present, else media box).
        let (box_left, box_bottom, box_right, box_top) = self.effective_box(&page);
        let bw = (box_right - box_left).max(1.0);
        let bh = (box_top - box_bottom).max(1.0);
        let rot = page_rotation_degrees(&page);

        let Ok(text) = page.text() else {
            return Vec::new();
        };
        let chars = text.chars();
        let mut out = Vec::with_capacity(chars.len());
        for i in 0..chars.len() {
            let Ok(c) = chars.get(i) else { continue };
            let ch = c.unicode_char().unwrap_or(' ');
            let Ok(b) = c.loose_bounds() else { continue };
            // Corners relative to the crop-box origin, in y-up user space.
            let ul = b.left().value - box_left;
            let ur = b.right().value - box_left;
            let vb = b.bottom().value - box_bottom;
            let vt = b.top().value - box_bottom;
            // Map every corner into rendered (top-left, y-down) space, then take
            // the axis-aligned bounding box — correct for any 90° rotation.
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (u, v) in [(ul, vb), (ur, vb), (ul, vt), (ur, vt)] {
                let (x, y) = map_rot(u, v, bw, bh, rot);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            out.push(CharBox {
                ch,
                x: x0,
                y: y0,
                w: (x1 - x0).max(0.0),
                h: (y1 - y0).max(0.0),
            });
        }
        out
    }

    /// The document's table of contents, flattened depth-first with levels.
    pub fn outline(&self) -> Vec<OutlineItem> {
        let mut out = Vec::new();
        let bookmarks = self.inner.bookmarks();
        let mut node = bookmarks.root();
        while let Some(bm) = node {
            let next = bm.next_sibling();
            collect_bookmarks(&bm, 0, &mut out);
            node = next;
            if out.len() > 5000 {
                break; // guard against pathological / cyclic outlines
            }
        }
        out
    }

    /// Remove every highlight annotation Folio wrote into this document and
    /// return them as normalised display-space rectangles, one entry per
    /// annotation: `(page, rects, colour)`.
    ///
    /// Folio draws its own highlights as an overlay, so once they have been
    /// saved into the file they must be taken out of the in-memory copy again
    /// — otherwise pdfium would bake them into the page image as well and every
    /// highlight would show twice (and could no longer be removed). The file on
    /// disk is untouched; `save_with_highlights` writes them back.
    pub fn take_folio_highlights(&self) -> Vec<Mark> {
        (0..self.page_count).flat_map(|index| self.take_folio_highlights_on(index)).collect()
    }

    /// `take_folio_highlights` for one page (0-based). Loading a page parses
    /// its whole content, so a long book is done a page at a time (see the
    /// engine's import), never all at once before the first page shows.
    pub fn take_folio_highlights_on(&self, index: u32) -> Vec<Mark> {
        let mut out = Vec::new();
        let pages = self.inner.pages();
        {
            let Ok(mut page) = pages.get(index as u16) else { return out };
            if page.annotations().is_empty() {
                return out;
            }
            // Annotation edits must not trigger a rewrite of the page's content
            // stream (pdfium-render's default), which can bloat or alter it.
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            let frame = PageFrame::of(self, &page);
            let mut doomed = Vec::new();
            for (i, annot) in page.annotations().iter().enumerate() {
                let kind = match annot.annotation_type() {
                    PdfPageAnnotationType::Highlight => MarkKind::Highlight,
                    PdfPageAnnotationType::Text => MarkKind::Note,
                    PdfPageAnnotationType::Stamp => MarkKind::Text,
                    _ => continue,
                };
                if annot.creator().as_deref() != Some(FOLIO_AUTHOR) {
                    continue;
                }
                let rects: Vec<[f32; 4]> = if kind.is_highlight() {
                    annot.attachment_points().iter().map(|q| frame.quad_to_norm(&q)).collect()
                } else {
                    // A note or text box: the box it sits in.
                    annot.bounds().map(|b| vec![frame.quad_to_norm(&PdfQuadPoints::from_rect(&b))]).unwrap_or_default()
                };
                let rects: Vec<[f32; 4]> = rects.into_iter().filter(|r| r[2] > 0.0 && r[3] > 0.0).collect();
                let color = annot_color(&annot).unwrap_or_else(|| "#f9e04b".to_string());
                let note = annot.contents().unwrap_or_default();
                let (mut size, mut style) = (0.0, TextStyle::default());
                if let (MarkKind::Text, Some(r)) = (kind, rects.first()) {
                    // Typeface and size from the text drawn; without it, the
                    // size follows from the box's height.
                    let read = read_text_style(&annot, &note, frame.rot);
                    size = read.map(|(s, _)| s).unwrap_or_else(|| {
                        let lines = note.split('\n').count().max(1) as f32;
                        (r[3] * frame.display().1 / (lines * TEXT_LEAD + 2.0 * TEXT_PAD)).max(1.0)
                    });
                    style = read.map(|(_, st)| st).unwrap_or_default();
                }
                if !rects.is_empty() {
                    out.push(Mark { page: index, rects, color, note, kind, size, style });
                }
                doomed.push(i);
            }
            // Delete back to front so earlier indices stay valid.
            for i in doomed.into_iter().rev() {
                let annots = page.annotations_mut();
                if let Ok(a) = annots.get(i) {
                    let _ = annots.delete_annotation(a);
                }
            }
        }
        out
    }

    /// Serialise the document with `marks` added as standard PDF annotations
    /// (highlights, with their notes as comments, and sticky notes), so they
    /// show up in any PDF viewer. The in-memory document is restored
    /// afterwards, so the overlay stays the only copy Folio draws.
    pub fn save_with_highlights(&mut self, marks: &[Mark]) -> Result<Vec<u8>, String> {
        // The standard fonts, by typeface and then regular, bold, italic,
        // bold italic.
        let fonts = {
            let f = self.inner.fonts_mut();
            [
                [f.helvetica(), f.helvetica_bold(), f.helvetica_oblique(), f.helvetica_bold_oblique()],
                [f.times_roman(), f.times_bold(), f.times_italic(), f.times_bold_italic()],
                [f.courier(), f.courier_bold(), f.courier_oblique(), f.courier_bold_oblique()],
            ]
        };
        let pages = self.inner.pages();
        let mut touched: Vec<u32> = Vec::new();
        for Mark { page: index, rects, color, note, kind, size, style } in marks {
            if rects.is_empty() || *index >= self.page_count {
                continue;
            }
            let mut page = pages.get(*index as u16).map_err(|e| format!("{e:?}"))?;
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            let frame = PageFrame::of(self, &page);
            let color = PdfColor::from_hex(color).unwrap_or(PdfColor::new(0xf9, 0xe0, 0x4b, 255));
            if *kind == MarkKind::Text {
                // A stamp that draws the text, so any viewer shows it; its
                // contents keep the text itself for Folio.
                let err = |e: PdfiumError| format!("{e:?}");
                let (dw, dh) = frame.display();
                let size = size.max(1.0);
                let pad = TEXT_PAD * size;
                let font = fonts[style.font as usize][style.bold as usize + 2 * style.italic as usize];
                let measure = |s: &str| -> f32 {
                    if s.is_empty() {
                        return 0.0;
                    }
                    PdfPageTextObject::new(&self.inner, s, font, PdfPoints::new(size)).ok().and_then(|o| o.width().ok()).map_or(0.0, |w| w.value)
                };
                let mut r = rects[0];
                // A box with a width of its own wraps its text in it.
                let wrap = style.wrap.then(|| (r[2] * dw - 2.0 * pad).max(size));
                let shown = text_box_lines(note, wrap, measure);
                let mut lines = Vec::new();
                let mut widest = 0.0f32;
                for (i, line) in shown.iter().enumerate() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let obj = PdfPageTextObject::new(&self.inner, line, font, PdfPoints::new(size)).map_err(err)?;
                    let w = obj.width().map(|w| w.value).unwrap_or(0.0);
                    widest = widest.max(w);
                    lines.push((i, w, obj));
                }
                if lines.is_empty() {
                    continue;
                }
                // Otherwise it's as wide as its longest line.
                if !style.wrap {
                    r[2] = r[2].max((widest + 2.0 * pad) / dw);
                }
                r[2] = r[2].min(1.0 - r[0]);
                r[3] = r[3].max(text_box_height(shown.len(), size) / dh);
                let q = frame.norm_to_quad(r);
                let (l, rt) = (q.left().value, q.right().value);
                let (b, t) = (q.bottom().value, q.top().value);
                let mut annot = page.annotations_mut().create_stamp_annotation().map_err(err)?;
                annot.set_bounds(PdfRect::new_from_values(b, l, t, rt)).map_err(err)?;
                annot.set_contents(note).map_err(err)?;
                annot.set_stroke_color(color).map_err(err)?;
                annot.set_creator(FOLIO_AUTHOR).map_err(err)?;
                let _ = annot.set_is_printed(true);
                for (i, w, mut obj) in lines {
                    // Baseline of line i, in display space.
                    let x = match style.align {
                        TextAlign::Left => r[0] * dw + pad,
                        TextAlign::Center => r[0] * dw + (r[2] * dw - w) / 2.0,
                        TextAlign::Right => (r[0] + r[2]) * dw - pad - w,
                    };
                    let y = r[1] * dh + pad + (i as f32 * TEXT_LEAD + 0.95) * size;
                    let (u, v) = frame.to_user(x, y);
                    obj.set_fill_color(color).map_err(err)?;
                    if frame.rot != 0 {
                        obj.rotate_counter_clockwise_degrees(frame.rot as f32).map_err(err)?;
                    }
                    obj.translate(PdfPoints::new(u), PdfPoints::new(v)).map_err(err)?;
                    annot.objects_mut().add_text_object(obj).map_err(err)?;
                }
                touched.push(*index);
                continue;
            }
            if *kind == MarkKind::Note {
                let q = frame.norm_to_quad(rects[0]);
                let (l, r) = (q.left().value, q.right().value);
                let (b, t) = (q.bottom().value, q.top().value);
                let mut annot = page.annotations_mut().create_text_annotation(note).map_err(|e| format!("{e:?}"))?;
                annot.set_bounds(PdfRect::new_from_values(b, l, t, r)).map_err(|e| format!("{e:?}"))?;
                annot.set_stroke_color(color).map_err(|e| format!("{e:?}"))?;
                annot.set_creator(FOLIO_AUTHOR).map_err(|e| format!("{e:?}"))?;
                let _ = annot.set_is_printed(true);
                touched.push(*index);
                continue;
            }
            let mut annot = page
                .annotations_mut()
                .create_highlight_annotation()
                .map_err(|e| format!("{e:?}"))?;
            let (mut l, mut b, mut r, mut t) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for rect in rects {
                let q = frame.norm_to_quad(*rect);
                l = l.min(q.left().value);
                r = r.max(q.right().value);
                b = b.min(q.bottom().value);
                t = t.max(q.top().value);
                annot
                    .attachment_points_mut()
                    .create_attachment_point_at_end(q)
                    .map_err(|e| format!("{e:?}"))?;
            }
            annot
                .set_bounds(PdfRect::new_from_values(b, l, t, r))
                .map_err(|e| format!("{e:?}"))?;
            annot.set_stroke_color(color).map_err(|e| format!("{e:?}"))?;
            annot.set_creator(FOLIO_AUTHOR).map_err(|e| format!("{e:?}"))?;
            if !note.is_empty() {
                annot.set_contents(note).map_err(|e| format!("{e:?}"))?;
            }
            let _ = annot.set_is_printed(true);
            touched.push(*index);
        }
        let bytes = self.inner.save_to_bytes().map_err(|e| format!("{e:?}"));
        // Undo the additions in memory whether or not serialising succeeded.
        if !touched.is_empty() {
            self.take_folio_highlights();
        }
        bytes
    }

    /// What the document says it is about (title, subject, keywords) and the
    /// text of its first pages, for "Organize by topic".
    pub fn profile(&self) -> crate::organize::DocProfile {
        let meta = self.inner.metadata();
        let tag = |t: PdfDocumentMetadataTagType| meta.get(t).map(|m| m.value().to_string()).unwrap_or_default();
        let mut text = String::new();
        let pages = self.inner.pages();
        for i in 0..self.page_count.min(5) {
            if let Ok(page) = pages.get(i as u16) {
                if let Ok(t) = page.text() {
                    text.push_str(&t.all());
                    text.push('\n');
                }
            }
            if text.len() > 16_000 {
                break;
            }
        }
        let mut end = text.len().min(16_000);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        crate::organize::DocProfile {
            title: tag(PdfDocumentMetadataTagType::Title),
            author: tag(PdfDocumentMetadataTagType::Author),
            subject: tag(PdfDocumentMetadataTagType::Subject),
            keywords: tag(PdfDocumentMetadataTagType::Keywords),
            language: String::new(),
            text,
            // Chapter titles say a lot about a book: the first two levels.
            outline: self.outline().into_iter().filter(|o| o.level <= 1).take(300).map(|o| o.title).collect::<Vec<_>>().join("\n"),
            pages: self.page_count,
            aspect: pages.get(0).map(|p| p.width().value / p.height().value.max(1.0)).unwrap_or(0.0),
            created: tag(PdfDocumentMetadataTagType::CreationDate),
        }
    }

    /// Draw `sig` into the pages as part of their content (not as an
    /// annotation, so every viewer and printer shows it and it can't simply
    /// be deleted), at each `(page, [x, y, w, h])` in normalised display
    /// space, then serialise the document. Meant for a freshly opened copy:
    /// the change can't be taken back in memory.
    pub fn stamp_signature(&self, sig: &crate::model::Signature, places: &[(u32, [f32; 4])]) -> Result<Vec<u8>, String> {
        let pages = self.inner.pages();
        let color = PdfColor::from_hex(&sig.color).unwrap_or(PdfColor::new(0x1b, 0x1b, 0x1f, 255));
        let err = |e: PdfiumError| format!("{e:?}");
        for &(index, [rx, ry, rw, rh]) in places {
            if index >= self.page_count {
                continue;
            }
            let mut page = pages.get(index as u16).map_err(err)?;
            // Stage every stroke, then write the page's content once.
            page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
            let frame = PageFrame::of(self, &page);
            let (dw, dh) = frame.display();
            let width = (sig.pen * rh * dh).clamp(0.4, 6.0);
            // A signature point → PDF user space.
            let at = |p: [f32; 2]| -> (PdfPoints, PdfPoints) {
                let (u, v) = frame.to_user((rx + p[0] * rw) * dw, (ry + p[1] * rh) * dh);
                (PdfPoints::new(u), PdfPoints::new(v))
            };
            for stroke in sig.strokes.iter().filter(|s| !s.is_empty()) {
                let (x0, y0) = at(stroke[0]);
                let mut path = PdfPagePathObject::new(&self.inner, x0, y0, Some(color), Some(PdfPoints::new(width)), None).map_err(err)?;
                path.set_line_cap(PdfPageObjectLineCap::Round).map_err(err)?;
                path.set_line_join(PdfPageObjectLineJoin::Round).map_err(err)?;
                if stroke.len() == 1 {
                    // A dot: a line too short to see, drawn with round ends.
                    path.line_to(PdfPoints::new(x0.value + 0.05), y0).map_err(err)?;
                } else {
                    // Smooth the pen's polyline: a curve through the midpoints
                    // of each pair of points, bent by the point between them
                    // (a quadratic Bézier, written as the equivalent cubic).
                    let mut prev = stroke[0];
                    for i in 1..stroke.len() - 1 {
                        let c = stroke[i];
                        let n = stroke[i + 1];
                        let mid = [(c[0] + n[0]) / 2.0, (c[1] + n[1]) / 2.0];
                        let c1 = [prev[0] + (c[0] - prev[0]) * 2.0 / 3.0, prev[1] + (c[1] - prev[1]) * 2.0 / 3.0];
                        let c2 = [mid[0] + (c[0] - mid[0]) * 2.0 / 3.0, mid[1] + (c[1] - mid[1]) * 2.0 / 3.0];
                        let (ex, ey) = at(mid);
                        let (ax, ay) = at(c1);
                        let (bx, by) = at(c2);
                        path.bezier_to(ex, ey, ax, ay, bx, by).map_err(err)?;
                        prev = mid;
                    }
                    let (lx, ly) = at(stroke[stroke.len() - 1]);
                    path.line_to(lx, ly).map_err(err)?;
                }
                page.objects_mut().add_path_object(path).map_err(err)?;
            }
            page.regenerate_content().map_err(err)?;
        }
        self.inner.save_to_bytes().map_err(err)
    }

    /// Search one page for `needle` (already normalised with
    /// [`normalize_query`]). Returns one entry per match, each a list of
    /// display-space rectangles in points `(x0, y0, x1, y1)` — one per text line
    /// the match spans.
    pub fn find_in_page(&self, page_index: u32, needle: &[char]) -> Vec<Vec<(f32, f32, f32, f32)>> {
        if needle.is_empty() {
            return Vec::new();
        }
        find_in_chars(&self.char_boxes(page_index), needle)
    }
}

/// Every match of `needle` (normalised with [`normalize_query`]) among a
/// page's glyphs, as in [`Doc::find_in_page`]. Shared by every format.
pub fn find_in_chars(chars: &[CharBox], needle: &[char]) -> Vec<Vec<(f32, f32, f32, f32)>> {
    {
        if needle.is_empty() {
            return Vec::new();
        }
        // Normalised haystack: lower-cased, whitespace runs collapsed to one
        // space, each normalised char remembering the glyph it came from.
        let mut hay: Vec<(char, usize)> = Vec::with_capacity(chars.len());
        for (i, c) in chars.iter().enumerate() {
            if c.ch.is_whitespace() || c.ch.is_control() {
                if hay.last().map(|(h, _)| *h != ' ').unwrap_or(false) {
                    hay.push((' ', i));
                }
                continue;
            }
            for lc in c.ch.to_lowercase() {
                hay.push((lc, i));
            }
        }
        let mut out = Vec::new();
        let n = needle.len();
        let mut i = 0;
        while i + n <= hay.len() {
            if hay[i..i + n].iter().zip(needle).all(|((h, _), q)| h == q) {
                let (a, b) = (hay[i].1, hay[i + n - 1].1);
                out.push(line_rects(&chars[a..=b]));
                i += n;
            } else {
                i += 1;
            }
        }
        out
    }
}

impl Doc {
    /// The visible page box (crop box, falling back to media box) as
    /// `(left, bottom, right, top)` in user-space points.
    ///
    /// That is the box pdfium itself draws: the crop box clipped to the media
    /// box, either inherited from the page tree. (The page's own crop box
    /// alone can be larger than the media box, which drew the page stretched,
    /// and disagreed with `quick_page_size`.)
    fn effective_box(&self, page: &PdfPage) -> (f32, f32, f32, f32) {
        let b = page
            .boundaries()
            .bounding()
            .or_else(|_| page.boundaries().crop())
            .or_else(|_| page.boundaries().media())
            .map(|bb| bb.bounds);
        match b {
            Ok(r) => (r.left().value, r.bottom().value, r.right().value, r.top().value),
            Err(_) => (0.0, 0.0, page.width().value, page.height().value),
        }
    }
}

/// Author ("T") recorded on highlight annotations Folio writes, so it can tell
/// its own annotations apart from ones made in other applications.
const FOLIO_AUTHOR: &str = "Folio";

/// Whether a PDF file may hold annotations Folio wrote (see `FOLIO_AUTHOR`),
/// from its raw bytes. Finding them means loading every page, which for a
/// long book is seconds of work, so a file that can't hold any is spared it.
/// It can't when its objects are all in the clear (no object streams, no
/// encryption) and Folio's name appears nowhere in them in any of the ways a
/// PDF writes text: plainly, in hex, or as UTF-16 (raw or hex). Otherwise it
/// may, and the pages are looked at.
pub fn may_hold_folio_marks(bytes: &[u8]) -> bool {
    use memchr::memmem::find;
    let name = FOLIO_AUTHOR.as_bytes();
    let hex = |b: &[u8], upper: bool| -> Vec<u8> {
        b.iter().flat_map(|c| if upper { format!("{c:02X}") } else { format!("{c:02x}") }.into_bytes()).collect()
    };
    let utf16: Vec<u8> = name.iter().flat_map(|&c| [0, c]).collect();
    let mut needles = vec![b"/ObjStm".to_vec(), b"/Encrypt".to_vec(), name.to_vec(), utf16.clone()];
    for upper in [false, true] {
        needles.push(hex(name, upper));
        needles.push(hex(&utf16, upper));
    }
    needles.iter().any(|n| find(bytes, n).is_some())
}

/// `may_hold_folio_marks` for a file too big to hold in memory, a piece at a
/// time (each carrying the end of the one before, where a name may be cut).
fn file_may_hold_folio_marks(path: &str) -> std::io::Result<bool> {
    use std::io::Read;
    const PIECE: u64 = 4 << 20;
    const CARRY: usize = 64;
    let mut file = std::fs::File::open(path)?;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        if file.by_ref().take(PIECE).read_to_end(&mut buf)? == 0 {
            return Ok(false);
        }
        if may_hold_folio_marks(&buf) {
            return Ok(true);
        }
        buf.drain(..buf.len().saturating_sub(CARRY));
    }
}

/// An annotation's colour as `#rrggbb`. pdfium-render's `stroke_color()`
/// crashes on an annotation that carries its own appearance (a text box
/// always does; another app may add one to a highlight), so for those the
/// colour comes from what the appearance draws.
fn annot_color(annot: &PdfPageAnnotation) -> Option<String> {
    let hex = |c: PdfColor| format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
    let objects = annot.objects();
    if objects.len() > 0 {
        return objects.iter().find_map(|o| o.fill_color().ok().filter(|c| c.alpha() > 0)).map(hex);
    }
    annot.stroke_color().ok().map(hex)
}

/// A Folio text box's size and style, from the text its stamp draws.
fn read_text_style(annot: &PdfPageAnnotation, note: &str, rot: u16) -> Option<(f32, TextStyle)> {
    let objects = annot.objects();
    let texts: Vec<(f32, f32, f32, String)> = objects
        .iter()
        .filter_map(|o| {
            let t = o.as_text_object()?;
            let b = o.bounds().ok()?;
            Some((t.unscaled_font_size().value, b.left().value, b.right().value, t.font().name()))
        })
        .collect();
    let (size, _, _, name) = texts.first()?.clone();
    let lower = name.to_lowercase();
    let font = if lower.contains("times") || lower.contains("serif") && !lower.contains("sans") {
        TextFont::Serif
    } else if lower.contains("courier") || lower.contains("mono") {
        TextFont::Mono
    } else {
        TextFont::Sans
    };
    let bold = lower.contains("bold");
    let italic = lower.contains("italic") || lower.contains("oblique");
    // More lines drawn than written: it wraps.
    let written = note.split('\n').filter(|l| !l.trim().is_empty()).count();
    let wrap = texts.len() > written;
    // Lines that start together are on the left, that end together on the
    // right; otherwise centred. (Sideways pages are left as they are.)
    let near = |a: f32, b: f32| (a - b).abs() < size * 0.15;
    let align = if rot != 0 || texts.len() < 2 {
        TextAlign::Left
    } else if texts.iter().all(|t| near(t.1, texts[0].1)) {
        TextAlign::Left
    } else if texts.iter().all(|t| near(t.2, texts[0].2)) {
        TextAlign::Right
    } else {
        TextAlign::Center
    };
    Some((size.max(1.0), TextStyle { font, bold, italic, align, wrap }))
}

/// A highlight, note or text box as written into (and read back from) a PDF.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    /// 0-based page.
    pub page: u32,
    /// Normalised display-space rects `[x, y, w, h]`: the highlighted lines,
    /// or for a note or text box the one box it sits in.
    pub rects: Vec<[f32; 4]>,
    /// `#rrggbb`.
    pub color: String,
    /// The note written on it; for a note or text box, its text.
    pub note: String,
    pub kind: MarkKind,
    /// A text box's font size, in points.
    pub size: f32,
    /// A text box's typeface, alignment and wrapping.
    pub style: TextStyle,
}

/// Lower-case a search query and collapse its whitespace, matching how
/// [`Doc::find_in_page`] normalises page text.
pub fn normalize_query(q: &str) -> Vec<char> {
    let mut out = Vec::new();
    for ch in q.trim().chars() {
        if ch.is_whitespace() {
            if out.last().map(|c| *c != ' ').unwrap_or(false) {
                out.push(' ');
            }
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

/// Bounding rectangles of a run of glyphs, one per text line.
fn line_rects(chars: &[CharBox]) -> Vec<(f32, f32, f32, f32)> {
    let mut out: Vec<(f32, f32, f32, f32)> = Vec::new();
    for c in chars.iter().filter(|c| c.w > 0.0 && c.h > 0.0 && !c.ch.is_whitespace()) {
        let (x0, y0, x1, y1) = (c.x, c.y, c.x + c.w, c.y + c.h);
        if let Some(last) = out.last_mut() {
            let overlap = last.3.min(y1) - last.1.max(y0);
            if overlap > 0.5 * (last.3 - last.1).min(y1 - y0) {
                *last = (last.0.min(x0), last.1.min(y0), last.2.max(x1), last.3.max(y1));
                continue;
            }
        }
        out.push((x0, y0, x1, y1));
    }
    out
}

/// The geometry needed to move between Folio's normalised display space
/// (0..1, top-left origin, page rotation applied) and PDF user space.
struct PageFrame {
    left: f32,
    bottom: f32,
    bw: f32,
    bh: f32,
    rot: u16,
}

impl PageFrame {
    fn of(doc: &Doc, page: &PdfPage) -> Self {
        let (l, b, r, t) = doc.effective_box(page);
        Self { left: l, bottom: b, bw: (r - l).max(1.0), bh: (t - b).max(1.0), rot: page_rotation_degrees(page) }
    }

    /// Displayed (rotated) page size in points.
    fn display(&self) -> (f32, f32) {
        match self.rot {
            90 | 270 => (self.bh, self.bw),
            _ => (self.bw, self.bh),
        }
    }

    /// Display-space point (points, top-left origin) → PDF user space.
    fn to_user(&self, x: f32, y: f32) -> (f32, f32) {
        let (u, v) = match self.rot {
            90 => (y, x),
            180 => (self.bw - x, y),
            270 => (self.bw - y, self.bh - x),
            _ => (x, self.bh - y),
        };
        (u + self.left, v + self.bottom)
    }

    /// Normalised display rect `[x, y, w, h]` → quad points, ordered the way
    /// viewers expect (top-left, top-right, bottom-left, bottom-right as seen
    /// on screen), so the highlight follows the text direction when rotated.
    fn norm_to_quad(&self, r: [f32; 4]) -> PdfQuadPoints {
        let (dw, dh) = self.display();
        let (x0, y0, x1, y1) = (r[0] * dw, r[1] * dh, (r[0] + r[2]) * dw, (r[1] + r[3]) * dh);
        let tl = self.to_user(x0, y0);
        let tr = self.to_user(x1, y0);
        let bl = self.to_user(x0, y1);
        let br = self.to_user(x1, y1);
        PdfQuadPoints::new_from_values(tl.0, tl.1, tr.0, tr.1, bl.0, bl.1, br.0, br.1)
    }

    /// Quad points in user space → normalised display rect `[x, y, w, h]`.
    fn quad_to_norm(&self, q: &PdfQuadPoints) -> [f32; 4] {
        let (dw, dh) = self.display();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (u, v) in [(q.x1, q.y1), (q.x2, q.y2), (q.x3, q.y3), (q.x4, q.y4)] {
            let (x, y) = map_rot(u.value - self.left, v.value - self.bottom, self.bw, self.bh, self.rot);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        [x0 / dw, y0 / dh, (x1 - x0) / dw, (y1 - y0) / dh]
    }
}

/// Recursively flatten a bookmark subtree into `out`, indenting by `level`.
fn collect_bookmarks(bm: &PdfBookmark, level: u32, out: &mut Vec<OutlineItem>) {
    if level > 32 || out.len() > 5000 {
        return;
    }
    let title = bm.title().unwrap_or_default();
    let page = bm
        .destination()
        .and_then(|d| d.page_index().ok())
        .map(|p| p as u32);
    if !title.trim().is_empty() {
        out.push(OutlineItem { level, title, page });
    }
    let mut child = bm.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        collect_bookmarks(&c, level + 1, out);
        child = next;
    }
}

/// Page rotation as a multiple of 90°, matching how pdfium renders the bitmap.
fn page_rotation_degrees(page: &PdfPage) -> u16 {
    match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 90,
        Ok(PdfPageRenderRotation::Degrees180) => 180,
        Ok(PdfPageRenderRotation::Degrees270) => 270,
        _ => 0,
    }
}

/// Map a crop-relative, y-up point `(u, v)` in a `bw × bh` box into rendered
/// image space (top-left origin, y-down), applying the page's display rotation.
fn map_rot(u: f32, v: f32, bw: f32, bh: f32, rot: u16) -> (f32, f32) {
    match rot {
        90 => (v, u),
        180 => (bw - u, v),
        270 => (bh - v, bw - u),
        _ => (u, bh - v),
    }
}
