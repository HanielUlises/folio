//! One open document of any format Folio reads: PDF (pdfium), EPUB (laid
//! out by Folio, see `epub.rs`) or DjVu (`djvu.rs`). The engine worker holds
//! one of these and asks it for pages, text, links and contents without
//! caring which it is.

use crate::pdf::{self, CharBox, Engine, LinkBox, OutlineItem, PageImage};

/// A document format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Epub,
    Djvu,
}

impl Kind {
    /// The format, from the file name, or else from the first bytes.
    pub fn of(path: &std::path::Path) -> Option<Kind> {
        Self::by_name(path).or_else(|| {
            let mut head = [0u8; 64];
            let n = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).ok()?;
            Self::sniff(&head[..n])
        })
    }

    /// The format a file name says it is.
    pub fn by_name(path: &std::path::Path) -> Option<Kind> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "pdf" => Some(Kind::Pdf),
            "epub" => Some(Kind::Epub),
            "djvu" | "djv" => Some(Kind::Djvu),
            _ => None,
        }
    }

    /// The format some data starts like.
    pub fn sniff(head: &[u8]) -> Option<Kind> {
        if head.starts_with(b"%PDF-") {
            Some(Kind::Pdf)
        } else if head.starts_with(b"AT&TFORM") {
            Some(Kind::Djvu)
        } else if head.starts_with(b"PK\x03\x04") && head.windows(20).any(|w| w == b"application/epub+zip") {
            Some(Kind::Epub)
        } else {
            None
        }
    }

    /// The usual file extension.
    #[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Pdf => "pdf",
            Kind::Epub => "epub",
            Kind::Djvu => "djvu",
        }
    }
}

/// Whether Folio opens files like this one (by name).
pub fn supported(path: &std::path::Path) -> bool {
    Kind::by_name(path).is_some()
}

/// Whether highlights and signatures can be written into this file. Only
/// PDFs carry them; for other books Folio keeps highlights itself.
pub fn writable(path: &str) -> bool {
    Kind::by_name(std::path::Path::new(path)).is_none_or(|k| k == Kind::Pdf)
}

pub enum AnyDoc {
    Pdf(pdf::Doc),
    Epub(Box<crate::epub::Book>),
    Djvu(Box<crate::djvu::DjvuDoc>),
}

impl AnyDoc {
    pub fn open(engine: &Engine, path: &str) -> Result<Self, String> {
        match Kind::of(std::path::Path::new(path)) {
            Some(Kind::Epub) => crate::epub::Book::open(path).map(|b| AnyDoc::Epub(Box::new(b))),
            Some(Kind::Djvu) => crate::djvu::DjvuDoc::open(path).map(|d| AnyDoc::Djvu(Box::new(d))),
            _ => engine.open(path).map(AnyDoc::Pdf),
        }
    }

    pub fn page_count(&self) -> u32 {
        match self {
            AnyDoc::Pdf(d) => d.page_count,
            AnyDoc::Epub(b) => b.page_count(),
            AnyDoc::Djvu(d) => d.page_count,
        }
    }

    /// A page's size without loading the page, where the format allows.
    pub fn quick_page_size(&self, page: u32) -> Option<(f32, f32)> {
        match self {
            AnyDoc::Pdf(d) => d.quick_page_size(page),
            _ => self.page_size(page),
        }
    }

    pub fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        match self {
            AnyDoc::Pdf(d) => d.page_size(page),
            AnyDoc::Epub(b) => (page < b.page_count()).then(|| b.page_size(page)),
            AnyDoc::Djvu(d) => d.page_size(page),
        }
    }

    pub fn render(&self, page: u32, scale: f32) -> Result<PageImage, String> {
        match self {
            AnyDoc::Pdf(d) => d.render(page, scale),
            AnyDoc::Epub(b) => b.render(page, scale),
            AnyDoc::Djvu(d) => d.render(page, scale),
        }
    }

    pub fn char_boxes(&self, page: u32) -> Vec<CharBox> {
        match self {
            AnyDoc::Pdf(d) => d.char_boxes(page),
            AnyDoc::Epub(b) => b.char_boxes(page),
            AnyDoc::Djvu(d) => d.char_boxes(page),
        }
    }

    /// For each of `char_boxes(page)`, the number of its word in the text
    /// (an EPUB; empty for others).
    pub fn char_words(&self, page: u32) -> Vec<u32> {
        match self {
            AnyDoc::Epub(b) => b.char_words(page),
            _ => Vec::new(),
        }
    }

    pub fn links(&self, page: u32) -> Vec<LinkBox> {
        match self {
            AnyDoc::Pdf(d) => d.links(page),
            AnyDoc::Epub(b) => b.links(page),
            AnyDoc::Djvu(d) => d.links(page),
        }
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        match self {
            AnyDoc::Pdf(d) => d.outline(),
            AnyDoc::Epub(b) => b.outline(),
            AnyDoc::Djvu(d) => d.outline(),
        }
    }

    pub fn find_in_page(&self, page: u32, needle: &[char]) -> Vec<Vec<(f32, f32, f32, f32)>> {
        match self {
            AnyDoc::Pdf(d) => d.find_in_page(page, needle),
            _ => pdf::find_in_chars(&self.char_boxes(page), needle),
        }
    }

    /// Where each page starts in the text, for a book Folio lays out itself
    /// (an EPUB); empty for others. See `epub::Book::page_anchors`.
    pub fn anchors(&self) -> Vec<u32> {
        match self {
            AnyDoc::Epub(b) => b.page_anchors(),
            _ => Vec::new(),
        }
    }

    /// The page geometry an EPUB was laid out for.
    pub fn flow(&self) -> Option<crate::epub::Geom> {
        match self {
            AnyDoc::Epub(b) => Some(b.geom()),
            _ => None,
        }
    }

    pub fn as_pdf(&mut self) -> Option<&mut pdf::Doc> {
        match self {
            AnyDoc::Pdf(d) => Some(d),
            _ => None,
        }
    }
}

/// What a document is about, for search and topics, read without opening
/// it for reading where that's cheaper.
pub fn profile(engine: &Engine, path: &str) -> Option<crate::organize::DocProfile> {
    match Kind::of(std::path::Path::new(path)) {
        Some(Kind::Epub) => crate::epub::quick_profile(path).ok(),
        Some(Kind::Djvu) => crate::djvu::DjvuDoc::open(path).ok().map(|d| d.profile()),
        _ => engine.open_to_read(path).ok().map(|d| d.profile()),
    }
}

/// A library cover, `target_w` pixels wide: the first page (an EPUB's own
/// cover picture when it has one).
pub fn thumbnail(engine: &Engine, path: &str, target_w: u32) -> Result<PageImage, String> {
    match Kind::of(std::path::Path::new(path)) {
        Some(Kind::Epub) => match crate::epub::quick_cover(path, target_w) {
            Some(img) => Ok(img),
            None => crate::epub::Book::open_with(path, crate::epub::Geom::classic())?.cover(target_w).ok_or_else(|| "empty book".to_string()),
        },
        Some(Kind::Djvu) => {
            let d = crate::djvu::DjvuDoc::open(path)?;
            let (w, _) = d.page_size(0).ok_or("empty document")?;
            d.render(0, (target_w as f32 / w).max(0.01))
        }
        _ => engine.thumbnail(path, target_w),
    }
}

/// A language code as a name people search for ("en" → "English").
pub fn language_name(code: &str) -> String {
    let main = code.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    let name = match main.as_str() {
        "en" | "eng" => "English",
        "es" | "spa" => "Español",
        "fr" | "fre" | "fra" => "Français",
        "de" | "ger" | "deu" => "Deutsch",
        "it" | "ita" => "Italiano",
        "pt" | "por" => "Português",
        "nl" | "dut" | "nld" => "Nederlands",
        "ru" | "rus" => "Русский",
        "pl" | "pol" => "Polski",
        "sv" | "swe" => "Svenska",
        "fi" | "fin" => "Suomi",
        "da" | "dan" => "Dansk",
        "no" | "nb" | "nn" | "nor" => "Norsk",
        "la" | "lat" => "Latina",
        "el" | "gre" | "ell" => "Ελληνικά",
        "zh" | "chi" | "zho" => "中文",
        "ja" | "jpn" => "日本語",
        "ko" | "kor" => "한국어",
        "ca" | "cat" => "Català",
        "eo" | "epo" => "Esperanto",
        "hu" | "hun" => "Magyar",
        "cs" | "cze" | "ces" => "Čeština",
        "uk" | "ukr" => "Українська",
        "tr" | "tur" => "Türkçe",
        "ar" | "ara" => "العربية",
        "he" | "heb" => "עברית",
        _ => return code.trim().to_string(),
    };
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn formats() {
        assert_eq!(Kind::by_name(Path::new("a/Book.EPUB")), Some(Kind::Epub));
        assert_eq!(Kind::by_name(Path::new("scan.djv")), Some(Kind::Djvu));
        assert_eq!(Kind::by_name(Path::new("x.pdf")), Some(Kind::Pdf));
        assert_eq!(Kind::by_name(Path::new("notes.txt")), None);
        assert_eq!(Kind::sniff(b"%PDF-1.7\n"), Some(Kind::Pdf));
        assert_eq!(Kind::sniff(b"AT&TFORM\0\0\0\0DJVM"), Some(Kind::Djvu));
        assert_eq!(Kind::sniff(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x08\0\0\0mimetypeapplication/epub+zip"), Some(Kind::Epub));
        assert_eq!(Kind::sniff(b"PK\x03\x04 just a zip"), None);
        assert_eq!(Kind::Djvu.ext(), "djvu");
        assert!(writable("/x/a.pdf") && !writable("/x/a.epub") && !writable("/x/a.djvu"));
        assert_eq!(language_name("en-US"), "English");
        assert_eq!(language_name("xx"), "xx");
    }
}
