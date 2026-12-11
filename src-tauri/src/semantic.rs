//! What documents are about, beyond the words in them, worked out offline
//! from what Folio reads (metadata, chapter titles, first pages):
//!
//! - **Facts** about each document: its fields of study, whether it is a
//!   book, paper, slides or an invoice, its language and its year; and,
//!   for organizing, its publisher and the series it belongs to.
//! - **Concepts** for search: a search word that names a field, in English or
//!   Spanish ("matemáticas", "physics"), finds the documents in that field
//!   even when the word isn't in them; "libros", "papers", "2019", "años 90",
//!   "inglés" filter by type, year and language.
//! - **Likeness** between documents: weighted terms (tf-idf) compared by
//!   cosine, for "similar documents" and for gathering a document into the
//!   topic it most resembles.
//! - **Near spellings**, so a typo still finds the title.

use crate::organize::{self, DocProfile};
use std::collections::HashMap;
use std::sync::LazyLock;

/// What Folio worked out about a document.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Fields of study (indices into `organize::fields()`).
    pub fields: Vec<usize>,
    /// 0 book, 1 paper, 2 slides, 3 invoice or receipt.
    pub kind: Option<usize>,
    /// 0 English, 1 Spanish, 2 French, 3 German, 4 Portuguese, 5 Italian.
    pub lang: Option<usize>,
    pub year: Option<u32>,
}

pub fn facts(p: &DocProfile, file_name: &str) -> Facts {
    Facts {
        fields: organize::doc_fields(&FIELDS, p, file_name),
        kind: organize::kind_of(p),
        lang: organize::language_of(&format!("{} {}", p.title, p.text)),
        year: organize::year_of(p),
    }
}

/// The field table, built once (its names are in the language at startup;
/// search only uses its words, which hold both languages).
static FIELDS: LazyLock<Vec<organize::Field>> = LazyLock::new(organize::fields);

/// A field's name in the current language.
pub fn field_name(i: usize) -> &'static str {
    organize::fields().get(i).map_or("", |f| f.name)
}

pub fn kind_name(k: usize) -> &'static str {
    use crate::i18n::tr;
    [tr("Book"), tr("Paper"), tr("Slides"), tr("Invoice or receipt")].get(k).copied().unwrap_or("")
}

pub fn lang_name(l: usize) -> &'static str {
    use crate::i18n::tr;
    [tr("English"), tr("Spanish"), tr("French"), tr("German"), tr("Portuguese"), tr("Italian")].get(l).copied().unwrap_or("")
}

// ── Publishers and series ──────────────────────────────────────────────────

/// Publishers, as they appear in books, and the name to show.
const PUBLISHERS: &[(&str, &str)] = &[
    ("springer", "Springer"),
    ("o'reilly", "O'Reilly"),
    ("oreilly", "O'Reilly"),
    ("mit press", "MIT Press"),
    ("cambridge university press", "Cambridge University Press"),
    ("oxford university press", "Oxford University Press"),
    ("princeton university press", "Princeton University Press"),
    ("university of chicago press", "University of Chicago Press"),
    ("yale university press", "Yale University Press"),
    ("harvard university press", "Harvard University Press"),
    ("wiley", "Wiley"),
    ("pearson", "Pearson"),
    ("elsevier", "Elsevier"),
    ("academic press", "Academic Press"),
    ("addison-wesley", "Addison-Wesley"),
    ("addison wesley", "Addison-Wesley"),
    ("prentice hall", "Prentice Hall"),
    ("mcgraw-hill", "McGraw-Hill"),
    ("mcgraw hill", "McGraw-Hill"),
    ("no starch press", "No Starch Press"),
    ("manning publications", "Manning"),
    ("packt", "Packt"),
    ("apress", "Apress"),
    ("pragmatic bookshelf", "Pragmatic Bookshelf"),
    ("crc press", "CRC Press"),
    ("taylor & francis", "Taylor & Francis"),
    ("routledge", "Routledge"),
    ("penguin", "Penguin"),
    ("random house", "Random House"),
    ("harpercollins", "HarperCollins"),
    ("dover publications", "Dover"),
    ("american mathematical society", "American Mathematical Society"),
    ("world scientific", "World Scientific"),
    ("de gruyter", "De Gruyter"),
    ("birkhäuser", "Birkhäuser"),
    ("birkhauser", "Birkhäuser"),
    ("sage publications", "SAGE"),
    ("ieee", "IEEE"),
    ("acm", "ACM"),
    ("fondo de cultura económica", "Fondo de Cultura Económica"),
    ("fondo de cultura economica", "Fondo de Cultura Económica"),
    ("alianza editorial", "Alianza Editorial"),
    ("editorial anagrama", "Anagrama"),
    ("siglo xxi", "Siglo XXI"),
    ("editorial planeta", "Planeta"),
    ("tecnos", "Tecnos"),
    ("ediciones cátedra", "Cátedra"),
    ("gredos", "Gredos"),
    ("reverté", "Reverté"),
];

/// The publisher, from the labels and the first pages (copyright pages name
/// it). Short names ("acm", "ieee") must stand as words.
pub(crate) fn publisher_of(p: &DocProfile) -> Option<String> {
    let hay = format!("{}\n{}\n{}\n{}", p.title, p.subject, p.keywords, p.text).to_lowercase();
    PUBLISHERS
        .iter()
        .filter_map(|(needle, name)| {
            let mut from = 0;
            while let Some(at) = hay[from..].find(needle) {
                let start = from + at;
                let end = start + needle.len();
                let before = hay[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
                let after = hay[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                if before && after {
                    return Some((start, *name));
                }
                from = end;
            }
            None
        })
        // The first named is the one on the copyright page, usually.
        .min_by_key(|(at, _)| *at)
        .map(|(_, n)| n.to_string())
}

/// Named series that print their name on the first pages.
const SERIES: &[&str] = &[
    "graduate texts in",
    "undergraduate texts in",
    "lecture notes in",
    "springer series in",
    "cambridge studies in",
    "cambridge tracts in",
    "oxford graduate texts in",
    "london mathematical society",
    "texts in applied",
    "progress in mathematics",
    "studies in",
    "colección",
    "biblioteca de",
];

/// The series a document is part of: one named on its first pages, or its
/// title with a volume ("…, Volume 2", "Tomo 3", "Part II").
pub(crate) fn series_of(p: &DocProfile) -> Option<(String, Option<u32>)> {
    // A volume in the title.
    if let Some(v) = volume_in(&p.title) {
        return Some(v);
    }
    // A named series on the first pages (only well-known openings, to the
    // end of the line).
    let lower = p.text.to_lowercase();
    for opening in SERIES.iter().take(10) {
        // At the start of a word ("graduate" isn't in "undergraduate").
        let at = lower.match_indices(opening).map(|(i, _)| i).find(|&i| lower[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()));
        if let Some(at) = at {
            let line_end = lower[at..].find('\n').map_or(lower.len(), |e| at + e);
            let mut end = (at + 64).min(line_end);
            while !p.text.is_char_boundary(end) {
                end -= 1;
            }
            let name = crate::model::one_line(p.text.get(at..end)?);
            let name = name.trim_end_matches(|c: char| !c.is_alphanumeric()).to_string();
            if name.split(' ').count() >= 3 {
                return Some((title_case(&name), None));
            }
        }
    }
    None
}

/// "Name, Volume 2" → ("Name", 2); also "Vol. 2", "Tomo 2", "Part II",
/// "Book 3", "Libro 3".
fn volume_in(title: &str) -> Option<(String, Option<u32>)> {
    let t = crate::model::one_line(title);
    let lower = t.to_lowercase();
    for mark in ["volume ", "vol. ", "vol ", "tomo ", "part ", "parte ", "book ", "libro "] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(mark) {
            let start = from + at;
            let rest = &lower[start + mark.len()..];
            let num: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
            let value = num.parse::<u32>().ok().or_else(|| roman(&num));
            let before_ok = lower[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            if let (Some(v), true) = (value, before_ok) {
                let name = t[..start].trim_end_matches(|c: char| c.is_whitespace() || ",:;-–—(".contains(c)).to_string();
                if name.chars().count() >= 3 {
                    return Some((name, Some(v)));
                }
            }
            from = start + mark.len();
        }
    }
    None
}

fn roman(s: &str) -> Option<u32> {
    let v = match s {
        "i" => 1,
        "ii" => 2,
        "iii" => 3,
        "iv" => 4,
        "v" => 5,
        "vi" => 6,
        "vii" => 7,
        "viii" => 8,
        "ix" => 9,
        "x" => 10,
        _ => return None,
    };
    Some(v)
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ── Search: concepts and filters ───────────────────────────────────────────

/// What a search word means besides its letters.
#[derive(Clone, Debug, PartialEq)]
pub enum Meaning {
    /// Names fields of study (indices).
    Fields(Vec<usize>),
    /// A type of document.
    Kind(usize),
    /// A language.
    Lang(usize),
    Year(u32),
    /// The decade's first year.
    Decade(u32),
}

/// Words that ask for a type, a language or a decade.
fn facet_word(w: &str) -> Option<Meaning> {
    let kind = |k| Some(Meaning::Kind(k));
    let lang = |l| Some(Meaning::Lang(l));
    match w {
        "book" | "books" | "libro" | "libros" | "ebook" | "ebooks" => kind(0),
        "paper" | "papers" | "article" | "articles" | "articulo" | "articulos" => kind(1),
        "slides" | "slide" | "diapositiva" | "diapositivas" | "presentacion" | "presentaciones" => kind(2),
        "invoice" | "invoices" | "receipt" | "receipts" | "factura" | "facturas" | "recibo" | "recibos" => kind(3),
        "english" | "ingles" => lang(0),
        "spanish" | "espanol" | "castellano" => lang(1),
        "french" | "frances" => lang(2),
        "german" | "aleman" => lang(3),
        "portuguese" | "portugues" => lang(4),
        "italian" | "italiano" => lang(5),
        _ => {
            // "2019", "1990s", "90s".
            let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
            let rest = &w[digits.len()..];
            match (digits.len(), rest) {
                (4, "") => digits.parse().ok().filter(|y| (1900..2100).contains(y)).map(Meaning::Year),
                (4, "s") => digits.parse::<u32>().ok().filter(|y| (1900..2100).contains(y)).map(|y| Meaning::Decade(y / 10 * 10)),
                (2, "s") => digits.parse::<u32>().ok().map(|y| Meaning::Decade(if y >= 30 { 1900 + y } else { 2000 + y })),
                _ => None,
            }
        }
    }
}

/// Words a search can leave out: they would match nearly everything.
const QUIET: &[&str] = &[
    "de", "del", "la", "el", "los", "las", "y", "en", "sobre", "con", "para", "por", "un", "una", "of", "the", "a", "an", "and", "in", "on", "about", "for", "with", "to",
];

/// The fields a word names: a field's own words, in either language, or
/// the start of one (4 letters or more).
fn concept(w: &str) -> Vec<usize> {
    if w.chars().count() < 4 {
        return Vec::new();
    }
    let singular = organize::singular(w);
    FIELD_WORDS
        .iter()
        .enumerate()
        .filter(|(_, words)| words.iter().any(|fw| fw == w || *fw == singular || (fw.len() > w.len() + 1 && fw.starts_with(w) && !fw.contains(' '))))
        .map(|(i, _)| i)
        .collect()
}

/// Each field's words, folded (no accents), as typed searches are.
static FIELD_WORDS: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| FIELDS.iter().map(|f| f.words.iter().map(|w| crate::search::fold(w)).collect()).collect());

/// A search read for meaning: the words to match, and what each may also
/// mean. Two-word filters ("años 90", "decade 1990") become one.
pub fn read_query(words: &[String]) -> Vec<(String, Vec<Meaning>)> {
    let mut out: Vec<(String, Vec<Meaning>)> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if matches!(w.as_str(), "anos" | "decada" | "decade") {
            if let Some(next) = words.get(i + 1) {
                if let Ok(n) = next.trim_end_matches('s').parse::<u32>() {
                    let y = match next.trim_end_matches('s').len() {
                        2 if n >= 30 => 1900 + n,
                        2 => 2000 + n,
                        4 => n,
                        _ => 0,
                    };
                    if (1900..2100).contains(&y) {
                        out.push((format!("{w} {next}"), vec![Meaning::Decade(y / 10 * 10)]));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        let mut meanings = Vec::new();
        if let Some(m) = facet_word(w) {
            meanings.push(m);
        }
        let fields = concept(w);
        if !fields.is_empty() {
            meanings.push(Meaning::Fields(fields));
        }
        out.push((w.clone(), meanings));
        i += 1;
    }
    // Leave out filler words, unless that leaves nothing.
    let kept: Vec<(String, Vec<Meaning>)> = out.iter().filter(|(w, _)| !QUIET.contains(&w.as_str())).cloned().collect();
    if kept.is_empty() { out } else { kept }
}

/// Does a document have this meaning? Returns what to show for it.
pub fn holds(m: &Meaning, f: &Facts) -> Option<String> {
    match m {
        Meaning::Fields(fs) => f.fields.iter().find(|x| fs.contains(x)).map(|&x| field_name(x).to_string()),
        Meaning::Kind(k) => (f.kind == Some(*k)).then(|| kind_name(*k).to_string()),
        Meaning::Lang(l) => (f.lang == Some(*l)).then(|| lang_name(*l).to_string()),
        Meaning::Year(y) => (f.year == Some(*y)).then(|| y.to_string()),
        Meaning::Decade(d) => f.year.filter(|y| y / 10 * 10 == *d).map(|y| y.to_string()),
    }
}

/// Is `word` within a typo or two of some word in `text` (both folded)?
/// One edit for words of 5 to 7 letters, two from 8.
pub fn near_word(word: &str, text: &str) -> bool {
    let n = word.chars().count();
    if n < 5 {
        return false;
    }
    let max = if n >= 8 { 2 } else { 1 };
    let w: Vec<char> = word.chars().collect();
    text.split(|c: char| !c.is_alphanumeric()).any(|t| {
        let tn = t.chars().count();
        tn + max >= n && tn <= n + max && edits(&w, &t.chars().collect::<Vec<_>>(), max)
    })
}

/// Whether `a` becomes `b` in at most `max` edits (insert, delete, change,
/// or swapping two neighbours).
fn edits(a: &[char], b: &[char], max: usize) -> bool {
    let (n, m) = (a.len(), b.len());
    let mut prev2 = vec![0usize; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return false;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m] <= max
}

// ── Likeness ───────────────────────────────────────────────────────────────

/// Every document as weighted terms, for comparing them.
#[derive(Default)]
pub struct Corpus {
    /// Unit-length tf-idf vectors, sparse: (term, weight), sorted by term.
    vecs: HashMap<String, Vec<(u32, f32)>>,
}

impl Corpus {
    /// Build from `(id, profile, file name)`.
    pub fn build<'a>(docs: impl Iterator<Item = (&'a str, DocProfile, String)>) -> Self {
        let mut ids: HashMap<String, u32> = HashMap::new();
        let mut raw: Vec<(String, HashMap<u32, f32>)> = Vec::new();
        for (id, p, file) in docs {
            let mut bag: HashMap<u32, f32> = HashMap::new();
            let labels = format!("{}\n{}\n{}\n{}", p.title, p.subject, p.keywords, organize::clean_file_name(&file));
            for (text, w) in [(labels.as_str(), 4.0), (p.outline.as_str(), 2.0), (p.text.as_str(), 1.0)] {
                for (term, _) in organize::terms(text) {
                    let n = ids.len() as u32;
                    let t = *ids.entry(term).or_insert(n);
                    *bag.entry(t).or_default() += w;
                }
            }
            raw.push((id.to_string(), bag));
        }
        let n = raw.len().max(1) as f32;
        let mut df: HashMap<u32, usize> = HashMap::new();
        for (_, bag) in &raw {
            for t in bag.keys() {
                *df.entry(*t).or_default() += 1;
            }
        }
        let vecs = raw
            .into_iter()
            .map(|(id, bag)| {
                let mut v: Vec<(u32, f32)> = bag
                    .into_iter()
                    // A term in a single document can't link it to another.
                    .filter(|(t, _)| df.get(t).copied().unwrap_or(0) >= 2)
                    .map(|(t, c)| (t, (1.0 + c).ln() * ((n + 1.0) / (df[&t] as f32 + 0.5)).ln()))
                    .collect();
                let norm = v.iter().map(|(_, w)| w * w).sum::<f32>().sqrt().max(1e-6);
                v.iter_mut().for_each(|(_, w)| *w /= norm);
                v.sort_by_key(|(t, _)| *t);
                (id, v)
            })
            .collect();
        Self { vecs }
    }

    /// How alike two documents are, 0 to 1.
    pub fn likeness(&self, a: &str, b: &str) -> f32 {
        match (self.vecs.get(a), self.vecs.get(b)) {
            (Some(x), Some(y)) => dot(x, y),
            _ => 0.0,
        }
    }

    /// The documents most like `id`, most alike first, above a floor.
    pub fn similar(&self, id: &str, floor: f32) -> Vec<(String, f32)> {
        let Some(v) = self.vecs.get(id) else { return Vec::new() };
        let mut out: Vec<(String, f32)> = self.vecs.iter().filter(|(o, _)| o.as_str() != id).map(|(o, w)| (o.clone(), dot(v, w))).filter(|(_, s)| *s >= floor).collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

fn dot(a: &[(u32, f32)], b: &[(u32, f32)]) -> f32 {
    let (mut i, mut j, mut s) = (0, 0, 0.0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                s += a[i].1 * b[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(title: &str, text: &str) -> DocProfile {
        DocProfile { title: title.into(), text: text.into(), ..Default::default() }
    }

    #[test]
    fn a_field_word_in_either_language_is_a_concept() {
        let q = read_query(&["matematicas".to_string()]);
        let f = facts(&p("Algebraic topology", "homology, manifold, theorem, lemma, algebraic topology"), "x.pdf");
        assert!(q[0].1.iter().any(|m| holds(m, &f).is_some()), "{q:?} {f:?}");
        let q = read_query(&["physics".to_string()]);
        assert!(!q[0].1.iter().any(|m| holds(m, &f).is_some()));
    }

    #[test]
    fn filters_for_type_language_and_years() {
        let words: Vec<String> = ["libros", "de", "anos", "90"].iter().map(|s| s.to_string()).collect();
        let q = read_query(&words);
        assert_eq!(q.len(), 2, "{q:?}");
        assert!(q[0].1.contains(&Meaning::Kind(0)));
        assert_eq!(q[1].1, vec![Meaning::Decade(1990)]);
        assert_eq!(facet_word("2019"), Some(Meaning::Year(2019)));
        assert_eq!(facet_word("1980s"), Some(Meaning::Decade(1980)));
    }

    #[test]
    fn typos_are_forgiven() {
        assert!(near_word("topolgy", "algebraic topology"));
        assert!(near_word("algoritms", "introduction to algorithms"));
        assert!(!near_word("topology", "geography"));
        assert!(!near_word("cat", "car"));
    }

    #[test]
    fn publishers_and_series() {
        let b = p("Linear Algebra Done Right", "Undergraduate Texts in Mathematics\nSpringer Cham Heidelberg");
        assert_eq!(publisher_of(&b).as_deref(), Some("Springer"));
        assert_eq!(series_of(&b).map(|s| s.0), Some("Undergraduate Texts in Mathematics".to_string()));
        assert_eq!(volume_in("The Art of Computer Programming, Volume 3"), Some(("The Art of Computer Programming".to_string(), Some(3))));
        assert_eq!(volume_in("Historia de España. Tomo II"), Some(("Historia de España.".to_string(), Some(2))));
        // "acm" must be a word, not part of one.
        assert_eq!(publisher_of(&p("Lacmus", "")), None);
    }

    #[test]
    fn alike_documents_are_found() {
        let docs = vec![
            ("a", p("Sourdough bread", "sourdough bread flour starter oven crust"), "a.pdf".to_string()),
            ("b", p("Bread at home", "bread flour oven sourdough kneading"), "b.pdf".to_string()),
            ("c", p("Group theory", "groups subgroup homomorphism ring"), "c.pdf".to_string()),
            ("d", p("Rings and groups", "ring subgroup ideal homomorphism"), "d.pdf".to_string()),
        ];
        let c = Corpus::build(docs.into_iter());
        let s = c.similar("a", 0.05);
        assert_eq!(s.first().map(|x| x.0.as_str()), Some("b"), "{s:?}");
        assert!(c.likeness("a", "c") < 0.05);
    }
}
