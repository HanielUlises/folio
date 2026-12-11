//! A small, forgiving XML/HTML tokenizer for EPUB files.
//!
//! EPUB chapters are meant to be well-formed XHTML, but books in the wild
//! carry HTML entities XML doesn't define (`&nbsp;`), unquoted attributes,
//! stray `&` and unclosed tags. A strict XML parser gives up on those; this
//! one turns any input into a stream of tags and text and never fails.

use std::borrow::Cow;

/// One piece of a document.
#[derive(Debug, Clone, PartialEq)]
pub enum Token<'a> {
    /// An opening tag. `selfclosing` for `<br/>`-style tags.
    Open { name: String, attrs: Vec<(String, String)>, selfclosing: bool },
    /// A closing tag.
    Close(String),
    /// Text between tags, with entities decoded (whitespace kept as is).
    Text(Cow<'a, str>),
}

/// Split `src` into tokens. Tag and attribute names are lower-cased and
/// stripped of a namespace prefix (`dc:title` is `title`); comments,
/// declarations and processing instructions are dropped. Raw-text elements
/// (`script`, `style`) keep their content as one text token.
pub fn tokenize<'a>(src: &'a str) -> Vec<Token<'a>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_from = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        // Flush text before the tag.
        let rest = &src[i..];
        let push_text = |out: &mut Vec<Token<'a>>, from: usize, to: usize| {
            if to > from {
                out.push(Token::Text(decode_entities(&src[from..to])));
            }
        };
        if rest.starts_with("<!--") {
            push_text(&mut out, text_from, i);
            i = rest.find("-->").map_or(b.len(), |e| i + e + 3);
            text_from = i;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            push_text(&mut out, text_from, i);
            let end = rest.find("]]>").map_or(b.len(), |e| i + e);
            out.push(Token::Text(Cow::Borrowed(&src[i + 9..end.max(i + 9)])));
            i = (end + 3).min(b.len());
            text_from = i;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            push_text(&mut out, text_from, i);
            i = rest.find('>').map_or(b.len(), |e| i + e + 1);
            text_from = i;
            continue;
        }
        let closing = rest.starts_with("</");
        let name_at = if closing { i + 2 } else { i + 1 };
        // A `<` not followed by a name is just text.
        if name_at >= b.len() || !(b[name_at].is_ascii_alphabetic() || b[name_at] == b'_') {
            i += 1;
            continue;
        }
        push_text(&mut out, text_from, i);
        let end = tag_end(b, name_at);
        let inner = &src[name_at..end];
        i = (end + 1).min(b.len());
        text_from = i;
        let (raw_name, attr_src) = match inner.find(|c: char| c.is_whitespace() || c == '/') {
            Some(k) => (&inner[..k], &inner[k..]),
            None => (inner, ""),
        };
        let name = local(raw_name);
        if closing {
            out.push(Token::Close(name));
            continue;
        }
        let selfclosing = inner.trim_end().ends_with('/');
        let attrs = parse_attrs(attr_src);
        let raw = !selfclosing && (name == "script" || name == "style");
        out.push(Token::Open { name: name.clone(), attrs, selfclosing });
        if raw {
            // Everything up to the matching close tag is its content.
            let close = format!("</{name}");
            let lower = src[i..].to_ascii_lowercase();
            let stop = lower.find(&close).map_or(b.len(), |e| i + e);
            if stop > i {
                out.push(Token::Text(Cow::Borrowed(&src[i..stop])));
            }
            out.push(Token::Close(name));
            i = src[stop..].find('>').map_or(b.len(), |e| stop + e + 1);
            text_from = i;
        }
    }
    if text_from < b.len() {
        out.push(Token::Text(decode_entities(&src[text_from..])));
    }
    out
}

/// Where the tag starting at `from` ends (the index of its `>`), skipping
/// over quoted attribute values.
fn tag_end(b: &[u8], from: usize) -> usize {
    let mut i = from;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return i,
            None => {}
        }
        i += 1;
    }
    b.len()
}

/// A name without its namespace prefix, lower-cased.
fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if i == start {
            break;
        }
        let raw = &s[start..i];
        // Keep `xlink:href` and `epub:type` recognisable by their full name
        // too: the prefix matters for a few of them.
        let name = raw.to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = decode_entities(&s[vs..i]).into_owned();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = decode_entities(&s[vs..i]).into_owned();
            }
        }
        out.push((name, value));
    }
    out
}

/// An attribute's value by name. A name without a prefix also finds a
/// prefixed one (`href` finds `xlink:href`).
pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == name)
        .or_else(|| attrs.iter().find(|(n, _)| n.rsplit(':').next() == Some(name)))
        .map(|(_, v)| v.as_str())
}

/// Replace character and entity references. Unknown ones stay as written.
pub fn decode_entities(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace() || c == '<').map(|e| e + 1);
        match end {
            Some(e) if rest.as_bytes()[e] == b';' && e <= 32 => {
                let name = &rest[1..e];
                if let Some(c) = entity(name) {
                    out.push_str(&c);
                    rest = &rest[e + 1..];
                    continue;
                }
                out.push('&');
                rest = &rest[1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn entity(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix(['x', 'X']) { u32::from_str_radix(hex, 16).ok()? } else { num.parse().ok()? };
        return char::from_u32(code).map(String::from);
    }
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "shy" => '\u{ad}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "zwnj" => '\u{200c}',
        "zwj" => '\u{200d}',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "sbquo" => '‚',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "laquo" => '«',
        "raquo" => '»',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "hellip" => '…',
        "bull" => '•',
        "middot" => '·',
        "dagger" => '†',
        "Dagger" => '‡',
        "prime" => '′',
        "Prime" => '″',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "sect" => '§',
        "para" => '¶',
        "deg" => '°',
        "plusmn" => '±',
        "times" => '×',
        "divide" => '÷',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        "sup1" => '¹',
        "sup2" => '²',
        "sup3" => '³',
        "iexcl" => '¡',
        "iquest" => '¿',
        "cent" => '¢',
        "pound" => '£',
        "euro" => '€',
        "yen" => '¥',
        "ordf" => 'ª',
        "ordm" => 'º',
        "micro" => 'µ',
        "acute" => '´',
        "uml" => '¨',
        "cedil" => '¸',
        "macr" => '¯',
        "not" => '¬',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "szlig" => 'ß',
        "aelig" => 'æ',
        "AElig" => 'Æ',
        "oelig" => 'œ',
        "OElig" => 'Œ',
        "oslash" => 'ø',
        "Oslash" => 'Ø',
        "aring" => 'å',
        "Aring" => 'Å',
        "ccedil" => 'ç',
        "Ccedil" => 'Ç',
        "eth" => 'ð',
        "ETH" => 'Ð',
        "thorn" => 'þ',
        "THORN" => 'Þ',
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "pi" => 'π',
        "mu" => 'μ',
        "sigma" => 'σ',
        "omega" => 'ω',
        "Omega" => 'Ω',
        _ => return accented(name).map(String::from),
    };
    Some(c.to_string())
}

/// `&eacute;`, `&Ntilde;`, `&ouml;` and the like.
fn accented(name: &str) -> Option<char> {
    let (base, mark) = name.split_at(1);
    let base = base.chars().next()?;
    let table: &[(&str, &str, &str)] = &[
        ("acute", "aeiouyAEIOUY", "áéíóúýÁÉÍÓÚÝ"),
        ("grave", "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ("circ", "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ("uml", "aeiouyAEIOUY", "äëïöüÿÄËÏÖÜŸ"),
        ("tilde", "anoANO", "ãñõÃÑÕ"),
    ];
    let (_, from, to) = table.iter().find(|(m, ..)| *m == mark)?;
    let at = from.chars().position(|c| c == base)?;
    to.chars().nth(at)
}

/// Resolve `href` (relative, maybe with a `#fragment`) against the file
/// `base` lives in, both inside the zip. Returns the file path and fragment.
pub fn resolve(base: &str, href: &str) -> (String, Option<String>) {
    let (path, frag) = match href.split_once('#') {
        Some((p, f)) => (p, Some(percent_decode(f))),
        None => (href, None),
    };
    let path = percent_decode(path);
    if path.is_empty() {
        return (base.to_string(), frag);
    }
    let mut parts: Vec<&str> = if path.starts_with('/') { Vec::new() } else { base.split('/').collect() };
    if !path.starts_with('/') {
        parts.pop(); // the file name
    }
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    (parts.join("/"), frag)
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(t: &[Token]) -> Vec<String> {
        t.iter()
            .map(|t| match t {
                Token::Open { name, .. } => format!("<{name}>"),
                Token::Close(n) => format!("</{n}>"),
                Token::Text(s) => s.to_string(),
            })
            .collect()
    }

    #[test]
    fn tags_text_and_entities() {
        let t = tokenize("<?xml version='1.0'?><!DOCTYPE html><p class=\"a b\">Caf&eacute; &amp; t&#233;&#x2014;&nbsp;x<br/>y</p><!-- c -->");
        assert_eq!(names(&t), ["<p>", "Café & té—\u{a0}x", "<br>", "y", "</p>"]);
        match &t[0] {
            Token::Open { attrs, .. } => assert_eq!(attr(attrs, "class"), Some("a b")),
            _ => panic!(),
        }
        match &t[2] {
            Token::Open { selfclosing, .. } => assert!(selfclosing),
            _ => panic!(),
        }
    }

    #[test]
    fn forgiving() {
        // Stray ampersand, unknown entity, unquoted attribute, a lone `<`.
        let t = tokenize("<a href=x.html#n1>A & B &foo; 1 < 2</a>");
        assert_eq!(names(&t), ["<a>", "A & B &foo; 1 < 2", "</a>"]);
        match &t[0] {
            Token::Open { attrs, .. } => assert_eq!(attr(attrs, "href"), Some("x.html#n1")),
            _ => panic!(),
        }
        // Namespaces drop away; `>` inside a quoted value doesn't end a tag.
        let t = tokenize("<dc:title id='t' alt=\"a>b\">T</dc:title><svg:image xlink:href=\"c.jpg\"/>");
        assert_eq!(names(&t)[..3], ["<title>", "T", "</title>"]);
        match &t[3] {
            Token::Open { name, attrs, .. } => {
                assert_eq!(name, "image");
                assert_eq!(attr(attrs, "href"), Some("c.jpg"));
            }
            _ => panic!(),
        }
        // Style content isn't parsed as tags.
        let t = tokenize("<style>p > a { x: 1 }</style><p>z</p>");
        assert_eq!(names(&t), ["<style>", "p > a { x: 1 }", "</style>", "<p>", "z", "</p>"]);
    }

    #[test]
    fn resolves_paths() {
        assert_eq!(resolve("OEBPS/text/ch1.xhtml", "../images/a%20b.jpg"), ("OEBPS/images/a b.jpg".into(), None));
        assert_eq!(resolve("OEBPS/ch1.xhtml", "ch2.xhtml#sec"), ("OEBPS/ch2.xhtml".into(), Some("sec".into())));
        assert_eq!(resolve("OEBPS/ch1.xhtml", "#n3"), ("OEBPS/ch1.xhtml".into(), Some("n3".into())));
        assert_eq!(resolve("content.opf", "ch1.xhtml"), ("ch1.xhtml".into(), None));
    }
}
