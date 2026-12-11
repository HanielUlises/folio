//! The PDF Lab: tools that work on whole files (merge, split, rotate,
//! compress, …), all on this computer. Each tool writes new files next to
//! (or wherever the user chose for) the ones it was given; the originals are
//! never changed.
//!
//! Jobs run on the PDF thread (pdfium works from one thread only), between
//! the reader's requests.

use crate::i18n::tr;
use crate::trf;
use crate::pdf::Engine;
use pdfium_render::prelude::*;
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// Where a number or a watermark goes on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    BottomCenter,
    BottomRight,
    BottomLeft,
    TopCenter,
    TopRight,
}

/// The page size for pictures made into a PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    /// Each page the size of its picture.
    Fit,
    A4,
    Letter,
}

#[derive(Clone, Debug)]
pub enum Job {
    /// Several PDFs into one, in order.
    Merge { inputs: Vec<String>, out: PathBuf },
    /// One file per range of pages (1-based, inclusive), named after the
    /// input in `dir`.
    Split { input: String, ranges: Vec<(u32, u32)>, dir: PathBuf },
    /// A new file of the given pages (0-based) in this order, each turned a
    /// further number of quarter turns clockwise: extract, remove, reorder
    /// and rotate are all this.
    Pages { input: String, pages: Vec<(u32, u8)>, out: PathBuf },
    /// Every page (or those given, 0-based) as a picture.
    ToImages { input: String, pages: Option<Vec<u32>>, dpi: f32, jpeg: bool, dir: PathBuf },
    /// Pictures into a PDF, one per page.
    FromImages { inputs: Vec<String>, paper: Paper, margin: f32, out: PathBuf },
    /// Page numbers on every page from `from` (1-based), counting from
    /// `start`.
    Numbers { input: String, spot: Spot, start: u32, from: u32, size: f32, out: PathBuf },
    /// A line of text across every page.
    Watermark { input: String, text: String, size: f32, opacity: f32, diagonal: bool, out: PathBuf },
    /// Pictures made smaller: no sharper than `dpi`, as JPEG of `quality`.
    Compress { input: String, dpi: f32, quality: u8, out: PathBuf },
    /// Trim each page by `margins` points (left, top, right, bottom).
    Crop { input: String, margins: [f32; 4], out: PathBuf },
    /// A copy without the password.
    Unlock { input: String, password: String, out: PathBuf },
    /// Read and write the file again, which mends a damaged structure.
    Repair { input: String, out: PathBuf },
    /// The text of every page, as plain text.
    Text { input: String, out: PathBuf },
}


/// What a job made.
#[derive(Clone, Debug)]
pub struct Done {
    pub files: Vec<PathBuf>,
    /// A line about the result ("2.4 MB → 0.9 MB"), when there is one.
    pub note: Option<String>,
}

/// Run `job`. `progress` hears how far along it is (0..1).
pub fn run(engine: &Engine, job: &Job, progress: &mut dyn FnMut(f32)) -> Result<Done, String> {
    let pdfium = engine.pdfium();
    let done = |files: Vec<PathBuf>| Ok(Done { files, note: None });
    match job {
        Job::Merge { inputs, out } => {
            let mut doc = pdfium.create_new_pdf().map_err(err)?;
            for (i, path) in inputs.iter().enumerate() {
                let src = load(pdfium, path, None)?;
                doc.pages_mut().append(&src).map_err(|e| named(path, e))?;
                progress((i + 1) as f32 / inputs.len() as f32);
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Split { input, ranges, dir } => {
            let src = load(pdfium, input, None)?;
            let n = src.pages().len() as u32;
            let stem = stem(input);
            let mut files = Vec::new();
            for (k, &(a, b)) in ranges.iter().enumerate() {
                let (a, b) = (a.clamp(1, n.max(1)), b.clamp(1, n.max(1)));
                if a > b {
                    continue;
                }
                let mut doc = pdfium.create_new_pdf().map_err(err)?;
                doc.pages_mut().copy_page_range_from_document(&src, (a - 1) as u16..=(b - 1) as u16, 0).map_err(err)?;
                let name = if a == b { format!("{stem} - {a}.pdf") } else { format!("{stem} - {a}-{b}.pdf") };
                let out = unique(&dir.join(name));
                write(&doc, &out)?;
                files.push(out);
                progress((k + 1) as f32 / ranges.len() as f32);
            }
            done(files)
        }
        Job::Pages { input, pages, out } => {
            let src = load(pdfium, input, None)?;
            let n = src.pages().len() as u32;
            let mut doc = pdfium.create_new_pdf().map_err(err)?;
            for (k, &(p, turn)) in pages.iter().filter(|(p, _)| *p < n).enumerate() {
                let at = doc.pages().len();
                doc.pages_mut().copy_page_range_from_document(&src, p as u16..=p as u16, at).map_err(err)?;
                if turn % 4 != 0 {
                    let mut page = doc.pages().get(at).map_err(err)?;
                    let now = degrees(&page);
                    page.set_rotation(rotation((now + 90 * turn as u16) % 360));
                }
                progress((k + 1) as f32 / pages.len().max(1) as f32);
            }
            if doc.pages().len() == 0 {
                return Err(tr("No pages are left to save.").to_string());
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::ToImages { input, pages, dpi, jpeg, dir } => {
            let src = load(pdfium, input, None)?;
            let n = src.pages().len() as u32;
            let list: Vec<u32> = pages.clone().unwrap_or_else(|| (0..n).collect()).into_iter().filter(|&p| p < n).collect();
            let stem = stem(input);
            let width = (n.max(1)).to_string().len();
            let mut files = Vec::new();
            for (k, &p) in list.iter().enumerate() {
                let page = src.pages().get(p as u16).map_err(err)?;
                let scale = dpi / 72.0;
                let cfg = PdfRenderConfig::new()
                    .set_target_width((page.width().value * scale).round().max(1.0) as i32)
                    .set_maximum_height((page.height().value * scale).round().max(1.0) as i32 * 2)
                    .render_form_data(true);
                let img = page.render_with_config(&cfg).map_err(err)?.as_image();
                let ext = if *jpeg { "jpg" } else { "png" };
                let out = unique(&dir.join(format!("{stem} - {:0width$}.{ext}", p + 1)));
                save_picture(&img, &out, *jpeg)?;
                files.push(out);
                progress((k + 1) as f32 / list.len().max(1) as f32);
            }
            done(files)
        }
        Job::FromImages { inputs, paper, margin, out } => {
            let mut doc = pdfium.create_new_pdf().map_err(err)?;
            for (k, path) in inputs.iter().enumerate() {
                let bytes = std::fs::read(path).map_err(|e| trf!("Couldn't read {name} ({e})", name = file_name(path), e = e))?;
                let img = image::load_from_memory(&bytes).map_err(|_| trf!("{name} isn't a picture Folio can read", name = file_name(path)))?;
                // Pictures are laid out at 150 dots per inch when the page
                // takes their size.
                let (iw, ih) = (img.width() as f32 * 72.0 / 150.0, img.height() as f32 * 72.0 / 150.0);
                let (pw, ph) = match paper {
                    Paper::Fit => (iw + 2.0 * margin, ih + 2.0 * margin),
                    // Sideways pictures get a sideways page.
                    Paper::A4 if iw > ih => (842.0, 595.0),
                    Paper::A4 => (595.0, 842.0),
                    Paper::Letter if iw > ih => (792.0, 612.0),
                    Paper::Letter => (612.0, 792.0),
                };
                let room = ((pw - 2.0 * margin).max(10.0), (ph - 2.0 * margin).max(10.0));
                let s = (room.0 / iw).min(room.1 / ih).min(if *paper == Paper::Fit { 1.0 } else { f32::MAX });
                let (w, h) = (iw * s, ih * s);
                let mut page = doc.pages_mut().create_page_at_end(PdfPagePaperSize::from_points(PdfPoints::new(pw), PdfPoints::new(ph))).map_err(err)?;
                // A JPEG goes in as it is (no bigger, no loss); others as
                // pixels.
                let is_jpeg = bytes.starts_with(&[0xff, 0xd8]);
                let mut obj = if is_jpeg {
                    PdfPageImageObject::new_from_jpeg_reader(&doc, Cursor::new(bytes)).map_err(err)?
                } else {
                    PdfPageImageObject::new(&doc, &img).map_err(err)?
                };
                obj.scale(w, h).map_err(err)?;
                obj.translate(PdfPoints::new((pw - w) / 2.0), PdfPoints::new((ph - h) / 2.0)).map_err(err)?;
                page.objects_mut().add_image_object(obj).map_err(err)?;
                progress((k + 1) as f32 / inputs.len() as f32);
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Numbers { input, spot, start, from, size, out } => {
            let mut doc = load(pdfium, input, None)?;
            let font = doc.fonts_mut().helvetica();
            let n = doc.pages().len();
            for i in 0..n {
                if (i as u32) + 1 < *from {
                    continue;
                }
                let label = (start + i as u32 + 1 - from).to_string();
                let mut page = doc.pages().get(i).map_err(err)?;
                page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
                let f = Frame::of(&page);
                let (dw, dh) = f.display();
                let w = text_width(&doc, &label, font, *size)?;
                let pad = (dw.min(dh) * 0.045).max(18.0);
                let x = match spot {
                    Spot::BottomLeft => pad,
                    Spot::BottomRight | Spot::TopRight => dw - pad - w,
                    _ => (dw - w) / 2.0,
                };
                let y = match spot {
                    Spot::TopCenter | Spot::TopRight => pad + size * 0.75,
                    _ => dh - pad,
                };
                let obj = text(&doc, &label, font, *size, PdfColor::new(0x30, 0x30, 0x30, 255), &f, (x, y), 0.0)?;
                stamp(&mut page, obj)?;
                progress((i + 1) as f32 / n as f32);
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Watermark { input, text: words, size, opacity, diagonal, out } => {
            let mut doc = load(pdfium, input, None)?;
            let font = doc.fonts_mut().helvetica_bold();
            let n = doc.pages().len();
            let alpha = (opacity.clamp(0.05, 1.0) * 255.0).round() as u8;
            for i in 0..n {
                let mut page = doc.pages().get(i).map_err(err)?;
                page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
                let f = Frame::of(&page);
                let (dw, dh) = f.display();
                // Across the page's diagonal, or straight across its middle;
                // made smaller where it wouldn't fit.
                let angle = if *diagonal { (dh / dw).atan() } else { 0.0 };
                let span = if *diagonal { dw.hypot(dh) * 0.8 } else { dw * 0.85 };
                let w0 = text_width(&doc, words, font, *size)?;
                let sz = if w0 > span { size * span / w0 } else { *size };
                let w = w0 * sz / size;
                let (c, s) = (angle.cos(), angle.sin());
                // The start of the line, so its middle sits at the page's
                // centre (display space: y down; the line climbs to the right).
                let cap = sz * 0.35;
                let x = dw / 2.0 - c * w / 2.0 + s * cap;
                let y = dh / 2.0 + s * w / 2.0 + c * cap;
                let obj = text(&doc, words, font, sz, PdfColor::new(0x90, 0x90, 0x90, alpha), &f, (x, y), angle.to_degrees())?;
                stamp(&mut page, obj)?;
                progress((i + 1) as f32 / n as f32);
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Compress { input, dpi, quality, out } => {
            let before = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
            let bytes = squeeze(pdfium, input, *dpi, *quality, progress)?;
            let after = bytes.len() as u64;
            if after >= before && before > 0 {
                // Nothing to gain: the copy would only be bigger.
                return Err(tr("This document is already as small as Folio can make it.").to_string());
            }
            write_bytes(&bytes, out)?;
            Ok(Done { files: vec![out.clone()], note: Some(format!("{} → {}", size_text(before), size_text(after))) })
        }
        Job::Crop { input, margins, out } => {
            let doc = load(pdfium, input, None)?;
            let n = doc.pages().len();
            let [l, t, r, b] = *margins;
            for i in 0..n {
                let mut page = doc.pages().get(i).map_err(err)?;
                let f = Frame::of(&page);
                let (dw, dh) = f.display();
                if l + r >= dw - 20.0 || t + b >= dh - 20.0 {
                    return Err(tr("Those margins leave nothing of the page.").to_string());
                }
                // The trimmed display rectangle, in user space.
                let (x0, y0) = f.to_user(l, dh - b);
                let (x1, y1) = f.to_user(dw - r, t);
                let rect = PdfRect::new_from_values(y0.min(y1), x0.min(x1), y0.max(y1), x0.max(x1));
                page.boundaries_mut().set_crop(rect).map_err(err)?;
                page.boundaries_mut().set_media(rect).map_err(err)?;
                progress((i + 1) as f32 / n as f32);
            }
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Unlock { input, password, out } => {
            let src = load(pdfium, input, Some(password))?;
            // A fresh document with the same pages carries no password.
            let mut doc = pdfium.create_new_pdf().map_err(err)?;
            doc.pages_mut().append(&src).map_err(err)?;
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Repair { input, out } => {
            let doc = load(pdfium, input, None)?;
            write(&doc, out)?;
            done(vec![out.clone()])
        }
        Job::Text { input, out } => {
            let doc = load(pdfium, input, None)?;
            let n = doc.pages().len();
            let mut all = String::new();
            for i in 0..n {
                let page = doc.pages().get(i).map_err(err)?;
                if let Ok(t) = page.text() {
                    all.push_str(&t.all());
                }
                all.push_str("\n\n\u{c}\n");
                progress((i + 1) as f32 / n as f32);
            }
            std::fs::write(out, all).map_err(|e| e.to_string())?;
            done(vec![out.clone()])
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

fn err(e: PdfiumError) -> String {
    format!("{e:?}")
}

fn named(path: &str, e: PdfiumError) -> String {
    trf!("{name}: {e}", name = file_name(path), e = err(e))
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// A file's name without its extension.
pub fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document".to_string())
}

fn load<'a>(pdfium: &'a Pdfium, path: &str, password: Option<&str>) -> Result<PdfDocument<'a>, String> {
    let bytes = std::fs::read(path).map_err(|e| trf!("Couldn't read {name} ({e})", name = file_name(path), e = e))?;
    pdfium.load_pdf_from_byte_vec(bytes, password).map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            if password.is_some_and(|p| !p.is_empty()) {
                trf!("Wrong password for {name}", name = file_name(path))
            } else {
                trf!("{name} has a password. Unlock it first.", name = file_name(path))
            }
        }
        other => trf!("{name} isn't a PDF Folio can read ({e})", name = file_name(path), e = err(other)),
    })
}

/// Write `doc` to `out` (through a temporary file, so a failure leaves no
/// half-written file).
fn write(doc: &PdfDocument, out: &Path) -> Result<(), String> {
    write_bytes(&doc.save_to_bytes().map_err(err)?, out)
}

/// `path`, or `name (2).ext`, `name (3).ext`… whichever doesn't exist yet.
pub fn unique(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).expect("a free name")
}

fn save_picture(img: &image::DynamicImage, out: &Path, jpeg: bool) -> Result<(), String> {
    let r = if jpeg {
        let mut f = std::fs::File::create(out).map_err(|e| e.to_string())?;
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 90).encode_image(&img.to_rgb8()).map_err(|e| e.to_string())
    } else {
        img.save_with_format(out, image::ImageFormat::Png).map_err(|e| e.to_string())
    };
    r.map_err(|e| trf!("Couldn't write {name} ({e})", name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), e = e))
}

pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    }
}

fn degrees(page: &PdfPage) -> u16 {
    match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 90,
        Ok(PdfPageRenderRotation::Degrees180) => 180,
        Ok(PdfPageRenderRotation::Degrees270) => 270,
        _ => 0,
    }
}

fn rotation(deg: u16) -> PdfPageRenderRotation {
    match deg % 360 {
        90 => PdfPageRenderRotation::Degrees90,
        180 => PdfPageRenderRotation::Degrees180,
        270 => PdfPageRenderRotation::Degrees270,
        _ => PdfPageRenderRotation::None,
    }
}

/// The page as it shows: its visible box and turn, to place things the right
/// way up whatever the page's own rotation.
struct Frame {
    left: f32,
    bottom: f32,
    bw: f32,
    bh: f32,
    rot: u16,
}

impl Frame {
    fn of(page: &PdfPage) -> Self {
        let b = page.boundaries();
        let r = b.crop().or_else(|_| b.media()).map(|r| r.bounds);
        let (l, bo, ri, t) = match r {
            Ok(r) => (r.left().value, r.bottom().value, r.right().value, r.top().value),
            Err(_) => (0.0, 0.0, page.width().value, page.height().value),
        };
        Self { left: l, bottom: bo, bw: (ri - l).max(1.0), bh: (t - bo).max(1.0), rot: degrees(page) }
    }

    /// Size as shown (turned), in points.
    fn display(&self) -> (f32, f32) {
        match self.rot {
            90 | 270 => (self.bh, self.bw),
            _ => (self.bw, self.bh),
        }
    }

    /// A point as shown (points, top-left origin) → PDF user space.
    fn to_user(&self, x: f32, y: f32) -> (f32, f32) {
        let (u, v) = match self.rot {
            90 => (y, x),
            180 => (self.bw - x, y),
            270 => (self.bw - y, self.bh - x),
            _ => (x, self.bh - y),
        };
        (u + self.left, v + self.bottom)
    }
}

/// Put `obj` on the page as part of its content. Writing a page's content
/// anew is slow on a dense page (a fifth of a second each, in a long book),
/// so the text goes in as a stamp that is then flattened into the page,
/// which only adds to the content. A page with forms or highlights would
/// have them flattened too: those are written anew instead.
fn stamp<'a>(page: &mut PdfPage<'a>, obj: PdfPageTextObject<'a>) -> Result<(), String> {
    page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
    let plain = page.annotations().iter().all(|a| matches!(a.annotation_type(), PdfPageAnnotationType::Link | PdfPageAnnotationType::Popup));
    if !plain {
        page.objects_mut().add_text_object(obj).map_err(err)?;
        return page.regenerate_content().map_err(err);
    }
    let r = obj.bounds().map_err(err)?.to_rect();
    let pad = PdfPoints::new(4.0);
    let rect = PdfRect::new(r.bottom() - pad, r.left() - pad, r.top() + pad, r.right() + pad);
    let mut annot = page.annotations_mut().create_stamp_annotation().map_err(err)?;
    annot.set_bounds(rect).map_err(err)?;
    // Flattening takes only what is printed.
    annot.set_is_printed(true).map_err(err)?;
    annot.objects_mut().add_text_object(obj).map_err(err)?;
    page.flatten().map_err(err)
}

fn text_width(doc: &PdfDocument, s: &str, font: PdfFontToken, size: f32) -> Result<f32, String> {
    let t = PdfPageTextObject::new(doc, s, font, PdfPoints::new(size)).map_err(err)?;
    let b = t.bounds().map_err(err)?;
    Ok(b.width().value)
}

/// A line of text whose baseline starts at `at` (as shown), climbing `angle`
/// degrees to the right.
#[allow(clippy::too_many_arguments)]
fn text<'a>(doc: &PdfDocument<'a>, s: &str, font: PdfFontToken, size: f32, color: PdfColor, f: &Frame, at: (f32, f32), angle: f32) -> Result<PdfPageTextObject<'a>, String> {
    let mut t = PdfPageTextObject::new(doc, s, font, PdfPoints::new(size)).map_err(err)?;
    t.set_fill_color(color).map_err(err)?;
    // Upright as shown: undo the page's own turn, then climb.
    let turn = angle + f.rot as f32;
    if turn != 0.0 {
        t.rotate_counter_clockwise_degrees(turn).map_err(err)?;
    }
    let (u, v) = f.to_user(at.0, at.1);
    t.translate(PdfPoints::new(u), PdfPoints::new(v)).map_err(err)?;
    Ok(t)
}

// ── Compress ─────────────────────────────────────────────────────────────────
//
// pdfium-render can't swap a picture for a smaller one where it stands on the
// page (only add a new one on top of everything), so this works with pdfium
// itself: each picture object is given new JPEG data in place, keeping its
// place among the page's objects and its position.

mod ffi {
    use pdfium_render::prelude::*;
    use std::os::raw::{c_int, c_uchar, c_ulong, c_void};

    /// JPEG bytes for pdfium to read.
    pub struct Source {
        pub access: FPDF_FILEACCESS,
        bytes: Vec<u8>,
    }

    unsafe extern "C" fn get_block(param: *mut c_void, pos: c_ulong, buf: *mut c_uchar, size: c_ulong) -> c_int {
        let src = &*(param as *const Source);
        let (pos, size) = (pos as usize, size as usize);
        if pos + size > src.bytes.len() {
            return 0;
        }
        std::ptr::copy_nonoverlapping(src.bytes.as_ptr().add(pos), buf, size);
        1
    }

    impl Source {
        pub fn new(bytes: Vec<u8>) -> Box<Self> {
            let mut s = Box::new(Source { access: FPDF_FILEACCESS { m_FileLen: 0, m_GetBlock: Some(get_block), m_Param: std::ptr::null_mut() }, bytes });
            s.access.m_FileLen = s.bytes.len() as c_ulong;
            s.access.m_Param = &*s as *const Source as *mut c_void;
            s
        }
    }

    /// Where pdfium writes the saved file.
    #[repr(C)]
    pub struct Sink {
        pub write: FPDF_FILEWRITE,
        pub bytes: Vec<u8>,
    }

    unsafe extern "C" fn write_block(this: *mut FPDF_FILEWRITE, data: *const c_void, size: c_ulong) -> c_int {
        // `write` is the first field of the #[repr(C)] `Sink`.
        let sink = &mut *(this as *mut Sink);
        sink.bytes.extend_from_slice(std::slice::from_raw_parts(data as *const u8, size as usize));
        1
    }

    impl Sink {
        pub fn new() -> Box<Self> {
            Box::new(Sink { write: FPDF_FILEWRITE { version: 1, WriteBlock: Some(write_block) }, bytes: Vec::new() })
        }
    }
}

/// `input` with its pictures made smaller (see `smaller_jpeg`), as the bytes
/// of a new file.
fn squeeze(pdfium: &Pdfium, input: &str, dpi: f32, quality: u8, progress: &mut dyn FnMut(f32)) -> Result<Vec<u8>, String> {
    let b = pdfium.bindings();
    let data = std::fs::read(input).map_err(|e| trf!("Couldn't read {name} ({e})", name = file_name(input), e = e))?;
    let doc = b.FPDF_LoadMemDocument64(&data, None);
    if doc.is_null() {
        return Err(trf!("{name} isn't a PDF Folio can read ({e})", name = file_name(input), e = "load"));
    }
    // Sources must outlive the document: pdfium may read them until saving.
    let mut sources: Vec<Box<ffi::Source>> = Vec::new();
    let n = b.FPDF_GetPageCount(doc);
    for i in 0..n {
        let page = b.FPDF_LoadPage(doc, i);
        if page.is_null() {
            continue;
        }
        let mut changed = false;
        for k in 0..b.FPDFPage_CountObjects(page) {
            let obj = b.FPDFPage_GetObject(page, k);
            // 3: FPDF_PAGEOBJ_IMAGE
            if obj.is_null() || b.FPDFPageObj_GetType(obj) != 3 || b.is_true(b.FPDFPageObj_HasTransparency(obj)) {
                continue;
            }
            let mut m = FS_MATRIX { a: 0.0, b: 0.0, c: 0.0, d: 0.0, e: 0.0, f: 0.0 };
            if !b.is_true(b.FPDFPageObj_GetMatrix(obj, &mut m)) {
                continue;
            }
            let shown_w = m.a.hypot(m.b);
            let old = b.FPDFImageObj_GetImageDataRaw(obj, std::ptr::null_mut(), 0) as usize;
            let Some(pic) = raw_picture(b, obj) else { continue };
            let Some(jpeg) = smaller_jpeg(pic, shown_w, dpi, quality, old) else { continue };
            let mut src = ffi::Source::new(jpeg);
            if b.is_true(b.FPDFImageObj_LoadJpegFileInline(std::ptr::null_mut(), 0, obj, &mut src.access)) {
                // Keep it where it was (loading may reset the matrix).
                b.FPDFPageObj_SetMatrix(obj, &m);
                changed = true;
                sources.push(src);
            }
        }
        if changed {
            b.FPDFPage_GenerateContent(page);
        }
        b.FPDF_ClosePage(page);
        progress((i + 1) as f32 / n.max(1) as f32);
    }
    let mut sink = ffi::Sink::new();
    let ok = b.is_true(b.FPDF_SaveAsCopy(doc, &mut sink.write, 0));
    b.FPDF_CloseDocument(doc);
    drop(sources);
    if !ok {
        return Err(tr("Couldn't write the smaller copy.").to_string());
    }
    Ok(std::mem::take(&mut sink.bytes))
}

/// A picture object's pixels, as pdfium decodes them.
fn raw_picture(b: &dyn PdfiumLibraryBindings, obj: FPDF_PAGEOBJECT) -> Option<image::DynamicImage> {
    let bm = b.FPDFImageObj_GetBitmap(obj);
    if bm.is_null() {
        return None;
    }
    let (w, h, stride, fmt) = (b.FPDFBitmap_GetWidth(bm), b.FPDFBitmap_GetHeight(bm), b.FPDFBitmap_GetStride(bm), b.FPDFBitmap_GetFormat(bm));
    let buf = b.FPDFBitmap_GetBuffer(bm) as *const u8;
    let out = (|| {
        if w <= 0 || h <= 0 || buf.is_null() {
            return None;
        }
        let (w, h, stride) = (w as usize, h as usize, stride as usize);
        let px = unsafe { std::slice::from_raw_parts(buf, stride * h) };
        // 1 gray, 2 BGR, 3 BGRx, 4 BGRA
        let bpp = match fmt {
            1 => 1,
            2 => 3,
            3 | 4 => 4,
            _ => return None,
        };
        if fmt == 1 {
            let mut g = Vec::with_capacity(w * h);
            for y in 0..h {
                g.extend_from_slice(&px[y * stride..y * stride + w]);
            }
            return image::GrayImage::from_raw(w as u32, h as u32, g).map(image::DynamicImage::ImageLuma8);
        }
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            let row = &px[y * stride..y * stride + w * bpp];
            for p in row.chunks_exact(bpp) {
                rgb.extend_from_slice(&[p[2], p[1], p[0]]);
            }
        }
        image::RgbImage::from_raw(w as u32, h as u32, rgb).map(image::DynamicImage::ImageRgb8)
    })();
    b.FPDFBitmap_Destroy(bm);
    out
}

/// The picture as a JPEG no sharper than `dpi` where it is shown (`shown_w`
/// points wide), when that is smaller than its `old` data.
fn smaller_jpeg(pic: image::DynamicImage, shown_w: f32, dpi: f32, quality: u8, old: usize) -> Option<Vec<u8>> {
    if shown_w < 8.0 || pic.width() < 16 {
        return None;
    }
    let want_w = (shown_w / 72.0 * dpi).round().max(16.0) as u32;
    let pic = if pic.width() > want_w + want_w / 10 {
        let want_h = ((pic.height() as f32) * want_w as f32 / pic.width() as f32).round().max(1.0) as u32;
        pic.resize_exact(want_w, want_h, image::imageops::FilterType::Triangle)
    } else {
        pic
    };
    let mut jpeg = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(20, 95));
    let ok = match &pic {
        image::DynamicImage::ImageLuma8(g) => enc.encode_image(g),
        other => enc.encode_image(&other.to_rgb8()),
    };
    ok.ok()?;
    (jpeg.len() + 512 < old).then_some(jpeg)
}

/// Write `bytes` to `out` through a temporary file.
fn write_bytes(bytes: &[u8], out: &Path) -> Result<(), String> {
    let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = out.with_file_name(format!(".{name}.folio-tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        trf!("Couldn't write {name} ({e})", name = name, e = e)
    })?;
    std::fs::rename(&tmp, out).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Pages from a list like "1-3, 5, 8-" (1-based; an open end runs to the
/// last page), as 0-based numbers in the order given. Empty: none.
pub fn parse_pages(s: &str, count: u32) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    for part in s.split([',', ';', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
        let bad = || trf!("“{part}” isn't a page or a range of pages", part = part);
        let num = |t: &str, dflt: u32| -> Result<u32, String> {
            let t = t.trim();
            if t.is_empty() {
                Ok(dflt)
            } else {
                t.parse::<u32>().map_err(|_| bad())
            }
        };
        let (a, b) = match part.split_once(['-', '–']) {
            Some((a, b)) => (num(a, 1)?, num(b, count)?),
            None => {
                let n = num(part, 0)?;
                (n, n)
            }
        };
        if a == 0 || b == 0 || a > count {
            return Err(trf!("“{part}” is past the last page ({count})", part = part, count = count));
        }
        let b = b.min(count);
        if a <= b {
            out.extend((a..=b).map(|p| p - 1));
        } else {
            out.extend((b..=a).rev().map(|p| p - 1));
        }
    }
    Ok(out)
}

/// Office documents become PDFs through LibreOffice, when it's installed.
#[cfg(not(target_os = "android"))]
pub fn office() -> Option<PathBuf> {
    let names = ["soffice", "libreoffice"];
    let dirs = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    let extra = [
        PathBuf::from("/Applications/LibreOffice.app/Contents/MacOS"),
        PathBuf::from(r"C:\Program Files\LibreOffice\program"),
        PathBuf::from(r"C:\Program Files (x86)\LibreOffice\program"),
    ];
    for d in dirs.iter().chain(extra.iter()) {
        for n in names {
            for f in [d.join(n), d.join(format!("{n}.exe"))] {
                if f.is_file() {
                    return Some(f);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "android")]
pub fn office() -> Option<PathBuf> {
    None
}

/// Turn an office document into a PDF in `dir` with LibreOffice (slow; run
/// off the UI thread).
pub fn office_to_pdf(soffice: &Path, input: &str, dir: &Path) -> Result<PathBuf, String> {
    let status = std::process::Command::new(soffice)
        .args(["--headless", "--norestore", "--convert-to", "pdf", "--outdir"])
        .arg(dir)
        .arg(input)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    let made = dir.join(format!("{}.pdf", stem(input)));
    if status.success() && made.is_file() {
        Ok(made)
    } else {
        Err(trf!("LibreOffice couldn't convert {name}", name = file_name(input)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_lists() {
        assert_eq!(parse_pages("1-3, 5", 10).unwrap(), vec![0, 1, 2, 4]);
        assert_eq!(parse_pages("8-", 10).unwrap(), vec![7, 8, 9]);
        assert_eq!(parse_pages("3-1", 10).unwrap(), vec![2, 1, 0]);
        assert_eq!(parse_pages("-2", 10).unwrap(), vec![0, 1]);
        assert!(parse_pages("11", 10).is_err());
        assert!(parse_pages("a", 10).is_err());
        assert!(parse_pages("", 10).unwrap().is_empty());
    }
}

#[cfg(test)]
mod real_files {
    //! `FOLIO_TEST_PDF` (and optionally `FOLIO_TEST_IMAGE`) set: every tool
    //! runs on that file and what it makes is opened again.
    use super::*;

    fn count(engine: &Engine, p: &Path) -> u32 {
        engine.open(&p.to_string_lossy()).map(|d| d.page_count).unwrap_or(0)
    }

    #[test]
    fn every_tool_on_a_real_file() {
        let Ok(pdf) = std::env::var("FOLIO_TEST_PDF") else { return };
        let engine = Engine::new().expect("pdfium");
        let n = count(&engine, Path::new(&pdf));
        assert!(n >= 3, "need a PDF of 3+ pages");
        let dir = std::env::temp_dir().join(format!("folio-lab-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut quiet = |_| {};
        let mut go = |job: Job| run(&engine, &job, &mut quiet);

        let merged = dir.join("merged.pdf");
        go(Job::Merge { inputs: vec![pdf.clone(), pdf.clone()], out: merged.clone() }).unwrap();
        assert_eq!(count(&engine, &merged), 2 * n);

        let parts = go(Job::Split { input: pdf.clone(), ranges: vec![(1, 2), (3, 3)], dir: dir.clone() }).unwrap();
        assert_eq!(parts.files.len(), 2);
        assert_eq!(count(&engine, &parts.files[0]), 2);

        let picked = dir.join("picked.pdf");
        go(Job::Pages { input: pdf.clone(), pages: vec![(2, 1), (0, 0)], out: picked.clone() }).unwrap();
        assert_eq!(count(&engine, &picked), 2);

        let shots = go(Job::ToImages { input: pdf.clone(), pages: Some(vec![0]), dpi: 72.0, jpeg: true, dir: dir.clone() }).unwrap();
        assert!(image::open(&shots.files[0]).is_ok());

        let back = dir.join("from-images.pdf");
        go(Job::FromImages { inputs: vec![shots.files[0].to_string_lossy().into_owned()], paper: Paper::A4, margin: 24.0, out: back.clone() }).unwrap();
        assert_eq!(count(&engine, &back), 1);

        for (name, job) in [
            ("numbers", Job::Numbers { input: pdf.clone(), spot: Spot::BottomCenter, start: 1, from: 1, size: 10.0, out: dir.join("numbers.pdf") }),
            ("mark", Job::Watermark { input: pdf.clone(), text: "DRAFT".into(), size: 72.0, opacity: 0.2, diagonal: true, out: dir.join("mark.pdf") }),
            ("crop", Job::Crop { input: pdf.clone(), margins: [20.0, 20.0, 20.0, 20.0], out: dir.join("crop.pdf") }),
            ("repair", Job::Repair { input: pdf.clone(), out: dir.join("repair.pdf") }),
            ("text", Job::Text { input: pdf.clone(), out: dir.join("text.txt") }),
        ] {
            let t = std::time::Instant::now();
            let d = go(job).unwrap_or_else(|e| panic!("{name}: {e}"));
            eprintln!("{name}: {:?} in {:?}", d.files, t.elapsed());
        }
        assert_eq!(count(&engine, &dir.join("numbers.pdf")), n);
        let t = std::time::Instant::now();
        match go(Job::Compress { input: pdf.clone(), dpi: 120.0, quality: 70, out: dir.join("small.pdf") }) {
            Ok(d) => {
                eprintln!("compress: {:?} in {:?}", d.note, t.elapsed());
                assert_eq!(count(&engine, &dir.join("small.pdf")), n);
            }
            Err(e) => eprintln!("compress: {e}"),
        }
        eprintln!("left in {}", dir.display());
    }
}
