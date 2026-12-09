//! Library search. Besides a document's name, Folio searches what it reads
//! from the file: title, author, subject and keywords (the PDF's own
//! metadata) and the text of the first pages, plus the topics and tags it
//! is in. Words can come in any order and accents don't matter ("logica"
//! finds "Lógica").
//!
//! What Folio reads is kept in an index in the cache folder, so each file
//! is read once (again if it changes). The UI fills it in the background.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What was read from one file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DocMeta {
    /// The file's size when it was read: a different size means it changed.
    pub size: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub keywords: String,
    /// Text from the first pages.
    #[serde(default)]
    pub text: String,
    /// `text` folded (see [`fold`]), kept so a search doesn't redo it.
    #[serde(skip)]
    folded: String,
}

impl DocMeta {
    pub fn from_profile(size: u64, p: crate::organize::DocProfile) -> Self {
        let folded = fold(&p.text);
        Self { size, title: one_line(&p.title), author: one_line(&p.author), subject: one_line(&p.subject), keywords: one_line(&p.keywords), text: p.text, folded }
    }

    /// A file that couldn't be read (so it isn't tried again until it changes).
    pub fn unreadable(size: u64) -> Self {
        Self { size, ..Default::default() }
    }

    pub fn profile(&self) -> crate::organize::DocProfile {
        crate::organize::DocProfile {
            title: self.title.clone(),
            author: self.author.clone(),
            subject: self.subject.clone(),
            keywords: self.keywords.clone(),
            text: self.text.clone(),
        }
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every document's [`DocMeta`], by library id.
#[derive(Default)]
pub struct Index {
    pub docs: HashMap<String, DocMeta>,
    dirty: bool,
    /// Goes up with every change, so cached search results know they're old.
    pub generation: u64,
}

fn index_path() -> std::path::PathBuf {
    crate::paths::cache_dir().join("search-index.json")
}

impl Index {
    pub fn load() -> Self {
        let mut docs: HashMap<String, DocMeta> = std::fs::read(index_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for m in docs.values_mut() {
            m.folded = fold(&m.text);
        }
        Self { docs, dirty: false, generation: 0 }
    }

    /// Whether `id` (now `size` bytes) still has to be read.
    pub fn needs(&self, id: &str, size: u64) -> bool {
        self.docs.get(id).is_none_or(|m| m.size != size)
    }

    pub fn insert(&mut self, id: String, meta: DocMeta) {
        self.docs.insert(id, meta);
        self.dirty = true;
        self.generation += 1;
    }

    /// Forget documents no longer in the library.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let before = self.docs.len();
        self.docs.retain(|id, _| keep(id));
        if self.docs.len() != before {
            self.dirty = true;
            self.generation += 1;
        }
    }

    /// Write the index if it changed (it can always be rebuilt, so a
    /// failure only means reading the files again).
    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let path = index_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec(&self.docs) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Where a search word was found, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Title,
    File,
    Author,
    Keywords,
    Subject,
    Topic,
    Tag,
    Text,
}

impl Field {
    fn weight(self) -> u32 {
        match self {
            Field::Name => 12,
            Field::Title => 10,
            Field::File => 7,
            Field::Author | Field::Keywords => 7,
            Field::Subject | Field::Topic | Field::Tag => 5,
            Field::Text => 1,
        }
    }

    /// The label shown before the match ("Author: …").
    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Field::Name => tr("Name"),
            Field::Title => tr("Title"),
            Field::File => tr("File"),
            Field::Author => tr("Author"),
            Field::Keywords => tr("Keywords"),
            Field::Subject => tr("Subject"),
            Field::Topic => tr("Topic"),
            Field::Tag => tr("Tag"),
            Field::Text => tr("Text"),
        }
    }
}

/// A document that matches, and why.
#[derive(Clone, Debug)]
pub struct Hit {
    pub score: u32,
    /// When the name alone doesn't explain the match: where it was found
    /// and what to show ("Author", "Ada Lovelace").
    pub why: Option<(Field, String)>,
}

/// Lower case, without accents, one char for each char of `s` (so
/// positions in the result are positions in `s`).
pub fn fold(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

fn fold_char(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ą' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ñ' | 'ń' | 'ň' => 'n',
        'ç' | 'ć' | 'č' => 'c',
        'ý' | 'ÿ' => 'y',
        'ś' | 'š' | 'ß' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'ł' => 'l',
        'ř' => 'r',
        'ď' => 'd',
        'ť' => 't',
        _ => c,
    }
}

/// A search, ready to try against many documents.
pub struct Query {
    words: Vec<String>,
    whole: String,
}

impl Query {
    pub fn new(q: &str) -> Self {
        let whole = fold(&one_line(q));
        let words = whole.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
        Self { words, whole }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Does this document match? Every word has to be found somewhere.
    pub fn find(&self, name: &str, file: &str, meta: Option<&DocMeta>, topics: &[&str], tags: &[&str]) -> Option<Hit> {
        if self.is_empty() {
            return Some(Hit { score: 0, why: None });
        }
        // The fields, best first, each folded once.
        use std::borrow::Cow;
        let mut fields: Vec<(Field, &str, Cow<str>)> = vec![(Field::Name, name, fold(name).into()), (Field::File, file, fold(file).into())];
        if let Some(m) = meta {
            for (f, v) in [(Field::Title, &m.title), (Field::Author, &m.author), (Field::Keywords, &m.keywords), (Field::Subject, &m.subject)] {
                if !v.is_empty() {
                    fields.push((f, v, fold(v).into()));
                }
            }
        }
        for t in topics {
            fields.push((Field::Topic, t, fold(t).into()));
        }
        for t in tags {
            fields.push((Field::Tag, t, fold(t).into()));
        }
        if let Some(m) = meta {
            if !m.text.is_empty() {
                let folded: Cow<str> = if m.folded.len() >= m.text.len() / 2 { Cow::Borrowed(&m.folded) } else { fold(&m.text).into() };
                fields.push((Field::Text, &m.text, folded));
            }
        }
        fields.sort_by_key(|(f, ..)| std::cmp::Reverse(f.weight()));

        let mut score = 0;
        let mut in_name = true;
        // The best field (other than the name) where some word was found.
        let mut best: Option<(Field, usize, usize)> = None;
        for w in &self.words {
            // The best field holding this word scores it.
            let (i, at) = fields.iter().enumerate().find_map(|(i, (_, _, folded))| folded.find(w.as_str()).map(|at| (i, at)))?;
            let f = fields[i].0;
            score += f.weight() * if starts_word(&fields[i].2, at) { 2 } else { 1 };
            if f == Field::Name {
                continue;
            }
            // Not in the name: this is what explains the match.
            in_name = false;
            if best.is_none_or(|(bf, ..)| f.weight() > bf.weight()) {
                best = Some((f, i, at));
            }
        }
        // The whole search, as typed, in the name or title.
        if self.words.len() > 1 && fields.iter().any(|(f, _, folded)| matches!(f, Field::Name | Field::Title) && folded.contains(self.whole.as_str())) {
            score += 20;
        }
        let why = if in_name {
            None
        } else {
            best.map(|(f, i, at)| {
                let original = fields[i].1;
                let shown = if f == Field::Text { snippet(original, at, self.words[0].chars().count()) } else { one_line(original) };
                (f, shown)
            })
        };
        Some(Hit { score, why })
    }
}

/// Whether byte `at` of `s` is the start of a word.
fn starts_word(s: &str, at: usize) -> bool {
    s[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric())
}

/// A few words of `text` around the match at byte `at` of its folded form.
fn snippet(text: &str, at: usize, len: usize) -> String {
    // `fold` keeps one char per char, so count chars to find the spot.
    let folded_prefix_chars = fold(text)[..at].chars().count();
    let chars: Vec<char> = text.chars().collect();
    // Start at the word holding the match (cards are narrow: what was
    // searched for has to show), and run on for a few words.
    let mut from = folded_prefix_chars.min(chars.len());
    while from > 0 && chars[from - 1].is_alphanumeric() {
        from -= 1;
    }
    let to = (folded_prefix_chars + len + 60).min(chars.len());
    let mut s = one_line(&chars[from..to].iter().collect::<String>());
    if from > 0 {
        s = format!("…{s}");
    }
    if to < chars.len() {
        if let Some(sp) = s.rfind(' ') {
            s = format!("{}…", &s[..sp]);
        }
    }
    format!("“{s}”")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> DocMeta {
        DocMeta {
            size: 1,
            title: "Notes on the Analytical Engine".into(),
            author: "Ada Lovelace".into(),
            subject: "Computing".into(),
            keywords: "Babbage, Bernoulli numbers".into(),
            text: "The engine weaves algebraic patterns just as the Jacquard loom weaves flowers and leaves. Lógica y máquinas.".into(),
            ..Default::default()
        }
    }

    #[test]
    fn name_matches_need_no_reason() {
        let q = Query::new("notes");
        let h = q.find("Notes on the engine", "notes.pdf", Some(&meta()), &[], &[]).unwrap();
        assert!(h.why.is_none());
    }

    #[test]
    fn metadata_matches_say_where() {
        let h = Query::new("lovelace").find("scan 0042", "scan0042.pdf", Some(&meta()), &[], &[]).unwrap();
        assert_eq!(h.why.as_ref().map(|w| w.0), Some(Field::Author));
        assert_eq!(h.why.unwrap().1, "Ada Lovelace");
        // Words in any order, from different places.
        assert!(Query::new("bernoulli ada").find("scan", "scan.pdf", Some(&meta()), &[], &[]).is_some());
        // Every word must be somewhere.
        assert!(Query::new("ada turing").find("scan", "scan.pdf", Some(&meta()), &[], &[]).is_none());
        // Topics and tags count.
        let h = Query::new("history").find("scan", "scan.pdf", None, &["History of computing"], &[]).unwrap();
        assert_eq!(h.why.map(|w| w.0), Some(Field::Topic));
    }

    #[test]
    fn text_and_accents() {
        let h = Query::new("jacquard").find("scan", "scan.pdf", Some(&meta()), &[], &[]).unwrap();
        let (f, s) = h.why.unwrap();
        assert_eq!(f, Field::Text);
        assert!(s.contains("Jacquard loom"), "{s}");
        assert!(Query::new("logica MAQUINAS").find("scan", "scan.pdf", Some(&meta()), &[], &[]).is_some());
        assert!(Query::new("ló").find("Lógica", "x.pdf", None, &[], &[]).is_some());
    }

    #[test]
    fn better_matches_score_higher() {
        let q = Query::new("engine");
        let by_name = q.find("Engine manual", "a.pdf", None, &[], &[]).unwrap();
        let by_text = q.find("scan", "b.pdf", Some(&DocMeta { text: "the engine".into(), ..Default::default() }), &[], &[]).unwrap();
        assert!(by_name.score > by_text.score);
    }
}
