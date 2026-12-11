//! "Organize by topic": suggest topics for a library from what its documents
//! are about, entirely offline.
//!
//! Each document is read as weighted words and two-word phrases: its title,
//! subject, keywords and file name count most, then the text of its first
//! pages. A term counts for a document in proportion to how often it appears
//! there and how rare it is across the library (tf-idf). Terms that several
//! documents share, but not nearly all of them, become topics; one is picked
//! at a time, skipping any that would only repeat a topic already chosen.
//! A document joins every topic it is strongly about, so it may land in
//! several, or in none. Topics the user already has are matched by name and
//! reused instead of being suggested again.

//! "Organize by topic": suggest topics for a library from what its documents
//! are about, entirely offline.
//!
//! The user first says what to sort by (subject, author, document type,
//! language, decade) and how fine the topics should be. Then:
//!
//! - **Fields.** Each document is matched against a curated list of fields of
//!   study (Mathematics, Law, Cooking…) by the words in its title, subject,
//!   keywords, chapter titles and first pages.
//! - **Subjects.** Each document is read as weighted words and two-word
//!   phrases: its labels count most, then chapter titles, then text. A term
//!   counts in proportion to how often it appears and how rare it is across
//!   the library (tf-idf). Terms several documents share, but not nearly all
//!   of them, become topics; vague words ("system", "intelligence") never do
//!   on their own, and a one-word subject must be in the titles or keywords
//!   of at least two of its documents. With nesting, each subject goes inside
//!   the field most of its documents belong to.
//! - **Author, type, language, decade** come from the metadata, page count
//!   and shape, ISBN/DOI marks, the words used, and copyright years.
//!
//! A document may land in several topics, or in none. Topics the user
//! already has are matched by name and reused instead of being duplicated.

use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// What Folio could read about a document.
#[derive(Clone, Debug, Default)]
pub struct DocProfile {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    /// The language it is written in, as the file names it ("en", "fr").
    /// Shown by search; not used for topics.
    pub language: String,
    /// Text from the first pages.
    pub text: String,
    /// Chapter and section titles from the table of contents, one a line.
    pub outline: String,
    /// Number of pages (0 if unknown).
    pub pages: u32,
    /// The first page's width over its height (0 if unknown).
    pub aspect: f32,
    /// The creation date as stored in the file ("D:20190312…" in a PDF).
    pub created: String,
}

/// How fine the suggested topics are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Detail {
    /// Broad fields only.
    Broad,
    /// Fields and the main subjects within them.
    #[default]
    Balanced,
    /// Many specific subjects.
    Detailed,
}

/// The user's answers to "how should Folio organize?".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub subject: bool,
    pub author: bool,
    pub kind: bool,
    pub language: bool,
    pub decade: bool,
    pub publisher: bool,
    pub series: bool,
    /// Put documents no subject took into the subject they read most like.
    pub gather: bool,
    pub detail: Detail,
    /// Put subjects inside their fields, and other groupings inside a topic
    /// of their own ("Authors").
    pub nest: bool,
    /// Fewest documents a topic needs.
    pub min_docs: usize,
    /// Only sort documents that aren't in any topic yet.
    pub only_unsorted: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { subject: true, author: false, kind: false, language: false, decade: false, publisher: false, series: false, gather: true, detail: Detail::Balanced, nest: true, min_docs: 2, only_unsorted: false }
    }
}

impl Options {
    pub fn any(&self) -> bool {
        self.subject || self.author || self.kind || self.language || self.decade || self.publisher || self.series
    }
}

/// What a suggested topic groups by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facet {
    Field,
    Subject,
    Author,
    Kind,
    Language,
    Decade,
    Publisher,
    Series,
    /// Holds other suggestions ("Authors"), no documents of its own.
    Group,
}

/// A suggested topic and the documents that would go in it.
#[derive(Clone, Debug)]
pub struct Suggestion {
    /// The name shown (and given to a new topic).
    pub name: String,
    /// An existing topic with this name, reused rather than duplicated.
    pub existing: Option<String>,
    /// Ids of the documents to put in it (only ones not already there).
    pub docs: Vec<String>,
    /// The suggestion this one goes inside (always earlier in the list).
    pub parent: Option<usize>,
    /// Other suggestions it is also shown inside, as a cross reference (a
    /// subject that belongs to two fields).
    pub also: Vec<usize>,
    pub facet: Facet,
}

/// One document to sort: its id, file name, what was read from it, and the
/// topics it is already in.
pub struct Input<'a> {
    pub id: &'a str,
    pub file_name: &'a str,
    pub profile: &'a DocProfile,
    pub topics: &'a [String],
}

/// How strongly a document's own labels count against its body text.
const HEAD_WEIGHT: f32 = 4.0;
/// How strongly chapter titles count.
const OUTLINE_WEIGHT: f32 = 2.0;
/// A document joins a topic when the term is among its strongest this many.
const TOP_TERMS: usize = 14;

/// Suggest topics with the default choices, subjects side by side.
#[cfg(test)]
pub fn suggest(docs: &[Input], existing: &[(String, String)]) -> Vec<Suggestion> {
    suggest_with(docs, existing, &Options { nest: false, ..Options::default() })
}

/// Suggest topics for `docs`. `existing` is the user's topics as
/// `(id, name)`. A parent always comes before what goes inside it.
pub fn suggest_with(docs: &[Input], existing: &[(String, String)], opts: &Options) -> Vec<Suggestion> {
    let n = docs.len();
    let mut out: Vec<Suggestion> = Vec::new();
    if n == 0 || !opts.any() {
        return out;
    }
    let min = opts.min_docs.max(2);
    if opts.subject {
        subjects(docs, existing, opts, min, &mut out);
        if opts.gather {
            gather(docs, &mut out);
        }
    }
    // The other groupings, each inside a topic of its own when nesting and
    // there is more than one kind of topic.
    let several = [opts.subject, opts.author, opts.kind, opts.language, opts.decade, opts.publisher, opts.series].iter().filter(|x| **x).count() > 1;
    let group = |out: &mut Vec<Suggestion>, name: &str, found: Vec<(String, Vec<usize>)>, facet: Facet| {
        if found.is_empty() {
            return;
        }
        let parent = (opts.nest && several).then(|| {
            out.push(Suggestion { name: name.to_string(), existing: None, docs: Vec::new(), parent: None, also: Vec::new(), facet: Facet::Group });
            out.len() - 1
        });
        for (name, members) in found {
            out.push(Suggestion { name, existing: None, docs: members.iter().map(|&i| docs[i].id.to_string()).collect(), parent, also: Vec::new(), facet });
        }
    };
    if opts.author {
        group(&mut out, tr("Authors"), by_author(docs, min), Facet::Author);
    }
    if opts.kind {
        group(&mut out, tr("Document types"), by_kind(docs, min), Facet::Kind);
    }
    if opts.language {
        group(&mut out, tr("Languages"), by_language(docs, min), Facet::Language);
    }
    if opts.decade {
        group(&mut out, tr("Decades"), by_decade(docs, min), Facet::Decade);
    }
    if opts.publisher {
        group(&mut out, tr("Publishers"), by_label(docs, min, |p| crate::semantic::publisher_of(p)), Facet::Publisher);
    }
    if opts.series {
        group(&mut out, tr("Series"), by_label(docs, min, |p| crate::semantic::series_of(p).map(|s| s.0)), Facet::Series);
    }
    finish(out, docs, existing)
}

/// Documents grouped by a label worked out from each (a publisher, a
/// series), largest first; labels are compared ignoring case.
fn by_label(docs: &[Input], min: usize, label: impl Fn(&DocProfile) -> Option<String>) -> Vec<(String, Vec<usize>)> {
    let mut groups: HashMap<String, (String, Vec<usize>)> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        if let Some(l) = label(d.profile) {
            groups.entry(l.to_lowercase()).or_insert_with(|| (l, Vec::new())).1.push(i);
        }
    }
    let mut out: Vec<(String, Vec<usize>)> = groups.into_values().filter(|(_, m)| m.len() >= min).collect();
    out.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    out.truncate(16);
    out
}

/// Documents that no field or subject took join the one whose documents
/// they read most like (by their weighted words), when the likeness is
/// clear. A subject keeps to what was found in it; a straggler only goes
/// where it plainly belongs.
fn gather(docs: &[Input], out: &mut [Suggestion]) {
    const ENOUGH: f32 = 0.16;
    let topical: Vec<usize> = (0..out.len()).filter(|&i| matches!(out[i].facet, Facet::Field | Facet::Subject) && !out[i].docs.is_empty()).collect();
    if topical.is_empty() {
        return;
    }
    let placed: HashSet<&str> = topical.iter().flat_map(|&i| out[i].docs.iter().map(String::as_str)).collect();
    let loose: Vec<usize> = (0..docs.len()).filter(|&i| !placed.contains(docs[i].id) && !docs[i].profile.text.is_empty()).collect();
    if loose.is_empty() {
        return;
    }
    let corpus = crate::semantic::Corpus::build(docs.iter().map(|d| (d.id, d.profile.clone(), d.file_name.to_string())));
    let mut moves: Vec<(usize, String)> = Vec::new();
    for i in loose {
        let id = docs[i].id;
        // The most specific suggestion it reads like: subjects come after
        // their field, so a tie goes to the later (deeper) one.
        let best = topical
            .iter()
            .map(|&s| {
                let m = &out[s].docs;
                let mean = m.iter().map(|o| corpus.likeness(id, o)).sum::<f32>() / m.len() as f32;
                (s, mean)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        if let Some((s, score)) = best {
            if score >= ENOUGH {
                moves.push((s, id.to_string()));
            }
        }
    }
    for (s, id) in moves {
        out[s].docs.push(id);
    }
}

/// Reuse existing topics of the same name, leave out documents already in
/// them, and drop suggestions that would change nothing (keeping a parent
/// that still has something inside).
fn finish(mut out: Vec<Suggestion>, docs: &[Input], existing: &[(String, String)]) -> Vec<Suggestion> {
    let by_name: HashMap<String, String> = existing.iter().map(|(id, name)| (name.to_lowercase(), id.clone())).collect();
    for s in &mut out {
        if s.existing.is_none() {
            s.existing = by_name.get(&s.name.to_lowercase()).cloned();
        }
        if let Some(tid) = &s.existing {
            s.docs.retain(|d| !docs.iter().any(|x| x.id == d && x.topics.contains(tid)));
        }
    }
    // Keep a suggestion that adds documents, or holds one that does.
    let mut keep: Vec<bool> = out.iter().map(|s| !s.docs.is_empty()).collect();
    for i in (0..out.len()).rev() {
        if keep[i] {
            if let Some(p) = out[i].parent {
                keep[p] = true;
            }
        }
    }
    // A group holding a single suggestion isn't worth the extra level.
    for i in 0..out.len() {
        if out[i].facet == Facet::Group && keep[i] {
            let inside = (0..out.len()).filter(|&j| keep[j] && out[j].parent == Some(i)).count();
            if inside < 2 && out[i].existing.is_none() {
                keep[i] = false;
            }
        }
    }
    let mut remap: Vec<Option<usize>> = vec![None; out.len()];
    let mut kept = Vec::new();
    for (i, s) in out.into_iter().enumerate() {
        if keep[i] {
            remap[i] = Some(kept.len());
            kept.push(s);
        }
    }
    for s in &mut kept {
        s.parent = s.parent.and_then(|p| remap[p]);
        s.also = s.also.iter().filter_map(|&a| remap[a]).filter(|a| Some(*a) != s.parent).collect();
    }
    kept
}

/// Fields and subjects.
fn subjects(docs: &[Input], existing: &[(String, String)], opts: &Options, min: usize, out: &mut Vec<Suggestion>) {
    let n = docs.len();
    let (max_subjects, max_fields) = match opts.detail {
        Detail::Broad => (0, 14),
        Detail::Balanced => (14, 14),
        Detail::Detailed => (30, 18),
    };

    // ── Fields ──
    let table = fields();
    let mut field_members: Vec<Vec<usize>> = vec![Vec::new(); table.len()];
    for (i, d) in docs.iter().enumerate() {
        for f in doc_fields(&table, d.profile, d.file_name) {
            field_members[f].push(i);
        }
    }
    let mut field_index: Vec<(usize, Vec<usize>)> = Vec::new(); // (suggestion index, members)
    if opts.detail != Detail::Detailed || opts.nest {
        let mut ranked: Vec<(usize, &Vec<usize>)> = field_members.iter().enumerate().filter(|(_, m)| m.len() >= min).collect();
        // Not a field that is nearly the whole of a larger library: it
        // wouldn't sort anything.
        ranked.retain(|(_, m)| n < 6 || m.len() * 10 < n * 9);
        ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        for (f, members) in ranked.into_iter().take(max_fields) {
            field_index.push((out.len(), members.clone()));
            out.push(Suggestion { name: table[f].name.to_string(), existing: None, docs: members.iter().map(|&i| docs[i].id.to_string()).collect(), parent: None, also: Vec::new(), facet: Facet::Field });
        }
    }
    let in_field: HashSet<usize> = field_index.iter().flat_map(|(_, m)| m.iter().copied()).collect();
    let field_names: HashSet<String> = table.iter().map(|f| f.name.to_lowercase()).collect();

    // ── Subjects ──
    // Broad: subjects only for what no field took, so nothing is left out.
    let max_subjects = if opts.detail == Detail::Broad { 8 } else { max_subjects };
    let pool: Vec<usize> = if opts.detail == Detail::Broad { (0..n).filter(|i| !in_field.contains(i)).collect() } else { (0..n).collect() };
    if pool.len() < min {
        return;
    }
    let mut bags: Vec<HashMap<String, f32>> = vec![HashMap::new(); n];
    let mut heads: Vec<HashSet<String>> = vec![HashSet::new(); n];
    let mut surface: HashMap<String, HashMap<String, u32>> = HashMap::new();
    for &i in &pool {
        let d = &docs[i];
        let bag = &mut bags[i];
        let labels = format!("{}\n{}\n{}\n{}", d.profile.title, d.profile.subject, d.profile.keywords, clean_file_name(d.file_name));
        for (term, shown) in terms(&labels) {
            *bag.entry(term.clone()).or_default() += HEAD_WEIGHT;
            *surface.entry(term.clone()).or_default().entry(shown).or_default() += 2;
            heads[i].insert(term);
        }
        for (term, shown) in terms(&d.profile.outline) {
            *bag.entry(term.clone()).or_default() += OUTLINE_WEIGHT;
            *surface.entry(term).or_default().entry(shown).or_default() += 1;
        }
        for (term, shown) in terms(&d.profile.text) {
            *bag.entry(term.clone()).or_default() += 1.0;
            *surface.entry(term).or_default().entry(shown).or_default() += 1;
        }
    }
    let mut df: HashMap<&str, usize> = HashMap::new();
    for &i in &pool {
        for t in bags[i].keys() {
            *df.entry(t.as_str()).or_default() += 1;
        }
    }
    let np = pool.len();
    let idf = |t: &str| ((np as f32 + 1.0) / (df.get(t).copied().unwrap_or(1) as f32 + 0.5)).ln();
    let mut weights: Vec<HashMap<String, f32>> = vec![HashMap::new(); n];
    let mut strongest: Vec<HashSet<String>> = vec![HashSet::new(); n];
    for &i in &pool {
        let w: HashMap<String, f32> = bags[i].iter().filter(|(t, _)| !vague(t)).map(|(t, c)| (t.clone(), (1.0 + c).ln() * idf(t))).collect();
        let mut ranked: Vec<(&String, &f32)> = w.iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        strongest[i] = ranked.iter().take(TOP_TERMS).map(|(t, _)| (*t).clone()).collect();
        weights[i] = w;
    }
    let about = |i: usize, term: &str| -> bool { heads[i].contains(term) || (strongest[i].contains(term) && bags[i].get(term).copied().unwrap_or(0.0) >= 3.0) };

    let mut taken: Vec<HashSet<usize>> = Vec::new();
    // The user's own topics first: a document about the topic's name goes in.
    for (tid, tname) in existing {
        let key: Vec<String> = terms(tname).into_iter().map(|(t, _)| t).collect();
        let Some(term) = key.iter().max_by_key(|t| t.split(' ').count()) else { continue };
        let members: Vec<usize> = pool.iter().copied().filter(|&i| about(i, term)).collect();
        let add: Vec<String> = members.iter().filter(|&&i| !docs[i].topics.contains(tid)).map(|&i| docs[i].id.to_string()).collect();
        taken.push(members.iter().copied().collect());
        if !add.is_empty() && !out.iter().any(|s| s.name.eq_ignore_ascii_case(tname)) {
            out.push(Suggestion { name: tname.clone(), existing: Some(tid.clone()), docs: add, parent: None, also: Vec::new(), facet: Facet::Subject });
        }
    }
    let existing_terms: HashSet<String> = existing.iter().flat_map(|(_, name)| terms(name).into_iter().map(|(t, _)| t)).collect();
    let max_df = if np <= 3 { np } else { ((np as f32) * 0.7).ceil() as usize };
    let mut candidates: Vec<(String, f32, Vec<usize>)> = df
        .iter()
        .filter(|(t, &c)| c >= min && c <= max_df && !existing_terms.contains(**t) && !vague(t) && !field_names.contains(**t))
        .filter_map(|(t, _)| {
            let members: Vec<usize> = pool.iter().copied().filter(|&i| about(i, t)).collect();
            if members.len() < min {
                return None;
            }
            // A word in titles or keywords says more than one met in passing.
            // One word alone must name the subject of two of its documents;
            // a phrase named only by body text needs more documents behind it.
            let in_labels = members.iter().filter(|&&i| heads[i].contains(*t)).count();
            let phrase = t.contains(' ');
            if !phrase && in_labels < 2 {
                return None;
            }
            if phrase && in_labels == 0 && members.len() < min.max(3) {
                return None;
            }
            let mut score: f32 = members.iter().map(|&i| weights[i].get(*t).copied().unwrap_or(0.0) * if heads[i].contains(*t) { 2.0 } else { 1.0 }).sum();
            if in_labels == 0 {
                score *= 0.5;
            }
            score *= (members.len() as f32).sqrt();
            if phrase {
                score *= 1.5; // "algebraic geometry" says more than "geometry"
            }
            Some((t.to_string(), score, members))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut chosen: Vec<String> = Vec::new();
    for (term, _, members) in candidates {
        if chosen.len() >= max_subjects {
            break;
        }
        let set: HashSet<usize> = members.iter().copied().collect();
        // Skip one that mostly repeats a topic already chosen, or a word
        // inside a chosen phrase ("geometry" once "algebraic geometry" is in).
        let repeats = taken.iter().any(|other| jaccard(&set, other) >= 0.6);
        let part_of = chosen.iter().any(|c| c.split(' ').any(|w| w == term) || term.split(' ').any(|w| w == c));
        if repeats || part_of {
            continue;
        }
        let name = display_name(&term, surface.get(&term));
        // Inside the field most of its documents are in; and shown in any
        // other field that holds a good part of them too ("Planning" in
        // both "Artificial intelligence" and "Robotics"), without a copy.
        let (parent, also) = if opts.nest {
            let mut by: Vec<(usize, usize)> = field_index.iter().map(|(idx, m)| (*idx, members.iter().filter(|i| m.contains(i)).count())).collect();
            by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let parent = by.first().filter(|(_, k)| *k * 10 >= members.len() * 6).map(|(idx, _)| *idx);
            let also = if parent.is_some() { by.iter().skip(1).filter(|(_, k)| *k >= min && *k * 10 >= members.len() * 4).map(|(idx, _)| *idx).take(2).collect() } else { Vec::new() };
            (parent, also)
        } else {
            (None, Vec::new())
        };
        chosen.push(term);
        taken.push(set);
        let s = Suggestion { name, existing: None, docs: members.iter().map(|&i| docs[i].id.to_string()).collect(), parent, also, facet: Facet::Subject };
        // Right after its field (and the field's other subjects), so a
        // parent always comes first and the list reads as a tree.
        match parent {
            Some(p) => {
                let mut at = p + 1;
                while at < out.len() && out[at].parent == Some(p) {
                    at += 1;
                }
                for x in out.iter_mut() {
                    for q in x.parent.iter_mut().chain(x.also.iter_mut()) {
                        if *q >= at {
                            *q += 1;
                        }
                    }
                }
                for (idx, _) in field_index.iter_mut() {
                    if *idx >= at {
                        *idx += 1;
                    }
                }
                out.insert(at, s);
            }
            None => out.push(s),
        }
    }
    // A field holding a single subject with the same documents is an empty
    // extra level: the subject's name says more, so it stands alone.
    for (idx, members) in &field_index {
        let kids: Vec<usize> = (0..out.len()).filter(|&j| out[j].parent == Some(*idx)).collect();
        if let [only] = kids[..] {
            let field_set: HashSet<&String> = out[*idx].docs.iter().collect();
            let kid_set: HashSet<&String> = out[only].docs.iter().collect();
            let inter = field_set.intersection(&kid_set).count() as f32;
            let union = field_set.union(&kid_set).count().max(1) as f32;
            if inter / union >= 0.85 && members.len() == out[*idx].docs.len() {
                out[only].parent = None;
                out[*idx].docs.clear();
            }
        }
    }
}

/// The fields a document belongs to (indices into `fields()`): the one it
/// is most about, and a second when nearly as strong.
pub(crate) fn doc_fields(table: &[Field], profile: &DocProfile, file_name: &str) -> Vec<usize> {
    let grams = grams(profile, file_name);
    let mut scores: Vec<(usize, f32)> = table
        .iter()
        .enumerate()
        .map(|(f, field)| (f, field.words.iter().map(|w| grams.get(w.as_str()).copied().unwrap_or(0.0).min(10.0)).sum::<f32>()))
        .filter(|(_, s)| *s >= 6.0)
        .collect();
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = Vec::new();
    if let Some(&(top, best)) = scores.first() {
        out.push(top);
        if let Some(&(second, s)) = scores.get(1) {
            if s >= best * 0.7 {
                out.push(second);
            }
        }
    }
    out
}

/// The words of a document, and every pair side by side, weighted (labels,
/// chapter titles, text), for matching fields. Unlike `terms`, common words
/// are kept so phrases like "number theory" are seen.
fn grams(profile: &DocProfile, file_name: &str) -> HashMap<String, f32> {
    let mut out: HashMap<String, f32> = HashMap::new();
    let labels = format!("{}\n{}\n{}\n{}", profile.title, profile.subject, profile.keywords, clean_file_name(file_name));
    for (text, w) in [(labels.as_str(), HEAD_WEIGHT), (profile.outline.as_str(), OUTLINE_WEIGHT), (profile.text.as_str(), 1.0)] {
        for line in text.lines() {
            let words: Vec<String> = line.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() >= 2).map(|w| singular(&w.to_lowercase())).collect();
            for (k, word) in words.iter().enumerate() {
                *out.entry(word.clone()).or_default() += w;
                if let Some(next) = words.get(k + 1) {
                    *out.entry(format!("{word} {next}")).or_default() += w;
                }
            }
        }
    }
    out
}

/// A field of study: its name and the words that point to it, normalised
/// as `grams` does.
pub(crate) struct Field {
    pub(crate) name: &'static str,
    pub(crate) words: Vec<String>,
}

fn field(name: &'static str, words: &str) -> Field {
    let words = words
        .split(',')
        .map(|w| w.split_whitespace().map(|x| singular(&x.to_lowercase())).collect::<Vec<_>>().join(" "))
        .filter(|w| !w.is_empty())
        .collect();
    Field { name, words }
}

/// The fields Folio knows, in English and Spanish words. Each list holds
/// words specific enough that a few of them together settle the field.
pub(crate) fn fields() -> Vec<Field> {
    vec![
        field(tr("Mathematics"), "mathematics, algebra, calculus, topology, geometry, theorem, lemma, corollary, integral, derivative, polynomial, matrix, matrices, manifold, homology, number theory, linear algebra, differential equation, eigenvalue, combinatorics, analysis real, real analysis, complex analysis, group theory, ring, field extension, vector space, matemáticas, matemática, álgebra, cálculo, topología, geometría, teorema, ecuación diferencial"),
        field(tr("Statistics"), "statistics, statistical, probability, regression, variance, bayesian, estimator, hypothesis test, distribution, random variable, sampling, stochastic, estadística, probabilidad, regresión, varianza, muestreo"),
        field(tr("Computer science"), "algorithm, algorithms, data structure, complexity, compiler, operating system, computer science, computation, software, programming, database, distributed system, computer network, cryptography, computer, informática, algoritmo, computación, programación, base de datos, sistema operativo"),
        field(tr("Programming"), "python, javascript, typescript, java, rust, golang, haskell, c++, kotlin, swift, ruby, php, sql, html, css, react, api, function, variable, class, compiler, debugging, git, programming language, source code, código fuente, lenguaje de programación"),
        field(tr("Machine learning"), "machine learning, deep learning, neural network, neural networks, artificial intelligence, reinforcement learning, transformer, gradient descent, classification, training data, dataset, language model, computer vision, aprendizaje automático, aprendizaje profundo, red neuronal, inteligencia artificial"),
        field(tr("Physics"), "physics, quantum, relativity, mechanics, thermodynamics, electromagnetism, particle, momentum, energy, entropy, wave function, hamiltonian, lagrangian, field theory, optics, física, cuántica, relatividad, mecánica, termodinámica, electromagnetismo"),
        field(tr("Astronomy"), "astronomy, astrophysics, galaxy, galaxies, star, stellar, planet, cosmology, telescope, black hole, solar system, astronomía, astrofísica, galaxia, estrella, planeta, cosmología, telescopio"),
        field(tr("Chemistry"), "chemistry, chemical, molecule, molecular, reaction, compound, organic chemistry, inorganic, catalyst, polymer, acid, oxidation, periodic table, química, molécula, reacción, compuesto, catalizador"),
        field(tr("Biology"), "biology, cell, gene, genetic, genome, protein, evolution, organism, species, ecology, enzyme, dna, rna, molecular biology, biología, célula, gen, genética, proteína, evolución, organismo, especie, ecología"),
        field(tr("Medicine"), "medicine, medical, clinical, patient, diagnosis, disease, treatment, therapy, surgery, anatomy, pharmacology, symptom, nursing, cancer, cardiology, medicina, médico, clínico, paciente, diagnóstico, enfermedad, tratamiento, cirugía, anatomía, farmacología"),
        field(tr("Psychology"), "psychology, cognitive, behavior, behaviour, emotion, personality, mental health, therapy, perception, memory, consciousness, psychiatry, psicología, cognitivo, conducta, emoción, personalidad, salud mental"),
        field(tr("Engineering"), "engineering, mechanical engineering, electrical engineering, circuit, signal processing, control system, structural, materials, thermodynamics, robotics, manufacturing, electronics, voltage, ingeniería, circuito, electrónica, robótica"),
        field(tr("Economics"), "economics, economy, economic, market, inflation, monetary, fiscal, macroeconomics, microeconomics, supply, demand, gdp, trade, labor market, economía, económico, mercado, inflación, macroeconomía, microeconomía"),
        field(tr("Finance"), "finance, financial, investment, investing, stock, bond, portfolio, accounting, tax, taxes, budget, bank, banking, interest rate, asset, finanzas, financiero, inversión, contabilidad, impuesto, presupuesto, banco"),
        field(tr("Business"), "business, management, marketing, strategy, startup, entrepreneur, leadership, sales, customer, organization, negocio, negocios, empresa, gestión, estrategia, emprendimiento, liderazgo, ventas, cliente"),
        field(tr("Law"), "law, legal, court, contract, statute, constitution, rights, jurisdiction, plaintiff, defendant, regulation, legislation, attorney, derecho, ley, legal, tribunal, contrato, constitución, jurisprudencia, abogado"),
        field(tr("Politics"), "politics, political, government, democracy, election, policy, state, parliament, sovereignty, geopolitics, política, gobierno, democracia, elección, estado, parlamento"),
        field(tr("History"), "history, historical, century, empire, war, revolution, ancient, medieval, dynasty, colonial, historia, histórico, siglo, imperio, guerra, revolución, antiguo, medieval"),
        field(tr("Philosophy"), "philosophy, philosophical, ethics, metaphysics, epistemology, logic, ontology, moral, existentialism, kant, plato, aristotle, filosofía, ética, metafísica, epistemología, lógica, moral"),
        field(tr("Religion"), "religion, religious, theology, god, bible, church, faith, spiritual, prayer, gospel, buddhism, islam, religión, teología, dios, biblia, iglesia, fe, espiritual, oración"),
        field(tr("Literature"), "literature, literary, novel, poetry, poem, fiction, narrative, author, character, story, stories, literatura, literario, novela, poesía, poema, ficción, narrativa, cuento"),
        field(tr("Linguistics"), "linguistics, linguistic, grammar, syntax, semantics, phonology, morphology, vocabulary, language learning, lingüística, gramática, sintaxis, semántica, fonología, vocabulario"),
        field(tr("Education"), "education, teaching, learning, student, school, curriculum, pedagogy, classroom, teacher, educación, enseñanza, aprendizaje, estudiante, escuela, pedagogía, docente"),
        field(tr("Sociology"), "sociology, social, society, culture, community, inequality, gender, anthropology, sociología, social, sociedad, cultura, comunidad, desigualdad, género, antropología"),
        field(tr("Art and design"), "art, design, painting, drawing, sculpture, typography, graphic design, architecture, photography, illustration, arte, diseño, pintura, dibujo, escultura, tipografía, arquitectura, fotografía"),
        field(tr("Music"), "music, musical, harmony, melody, chord, rhythm, composer, instrument, piano, guitar, música, armonía, melodía, acorde, ritmo, compositor, instrumento"),
        field(tr("Earth sciences"), "geology, geography, climate, ocean, earthquake, volcano, mineral, rock, weather, environment, environmental, geología, geografía, clima, océano, terremoto, volcán, mineral, medio ambiente"),
        field(tr("Cooking"), "recipe, recipes, cooking, baking, bread, kitchen, ingredient, flour, sugar, oven, dish, cuisine, receta, recetas, cocina, horno, ingrediente, harina, pan"),
        field(tr("Health and fitness"), "fitness, exercise, workout, nutrition, diet, training, muscle, health, wellness, yoga, ejercicio, entrenamiento, nutrición, dieta, salud, músculo"),
    ]
}

/// Words too vague to be a topic on their own, whatever the library.
fn vague(term: &str) -> bool {
    let words: Vec<&str> = term.split(' ').collect();
    words.iter().all(|w| VAGUE.contains(w) || STOP.contains(w))
}

const VAGUE: &[&str] = &[
    "intelligence", "system", "theory", "approach", "method", "analysis", "study", "introduction", "management", "development",
    "design", "information", "process", "model", "problem", "research", "science", "practice", "principle", "fundamental",
    "guide", "handbook", "book", "learning", "application", "technology", "concept", "world", "life", "people", "human",
    "new", "modern", "advanced", "essential", "complete", "practical", "applied", "elementary", "beginner", "course", "lecture",
    "work", "use", "user", "study", "review", "report", "paper", "article", "journal", "proceeding", "conference", "university",
    "department", "institute", "school", "press", "publisher", "publishing", "edition", "series", "manual", "tutorial",
    "overview", "survey", "perspective", "foundation", "element", "aspect", "issue", "challenge", "solution", "tool",
    "technique", "framework", "structure", "function", "control", "power", "change", "action", "effect", "role", "way",
    "thing", "idea", "question", "answer", "art", "skill", "experience", "knowledge", "understanding", "thinking", "mind",
    "language", "text", "word", "author", "reader", "chapter", "volume", "part", "unit", "lesson", "exercise", "problem",
    "solution", "page", "copyright", "right", "reserved", "printed", "isbn", "library", "congress", "cataloging", "data",
    "inteligencia", "sistema", "teoría", "teoria", "método", "metodo", "análisis", "analisis", "estudio", "introducción",
    "gestión", "desarrollo", "diseño", "información", "informacion", "proceso", "modelo", "problema", "investigación",
    "ciencia", "práctica", "principio", "guía", "guia", "manual", "libro", "aprendizaje", "aplicación", "tecnología",
    "concepto", "mundo", "vida", "persona", "humano", "nuevo", "moderno", "curso", "tema", "unidad", "lección", "ejercicio",
    "universidad", "editorial", "edición", "edicion", "derechos", "reservados", "impreso",
];

/// Authors with at least `min` documents. A name is matched by its last word
/// and first initial, so "Donald E. Knuth" and "D. Knuth" are one author.
fn by_author(docs: &[Input], min: usize) -> Vec<(String, Vec<usize>)> {
    let mut groups: HashMap<String, (HashMap<String, u32>, Vec<usize>)> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        let mut seen = HashSet::new();
        for name in split_authors(&d.profile.author) {
            let Some(key) = author_key(&name) else { continue };
            if !seen.insert(key.clone()) {
                continue;
            }
            let g = groups.entry(key).or_default();
            *g.0.entry(name).or_default() += 1;
            g.1.push(i);
        }
    }
    let mut out: Vec<(String, Vec<usize>)> = groups
        .into_values()
        .filter(|(_, m)| m.len() >= min)
        .map(|(names, m)| {
            // The fullest spelling seen.
            let name = names.into_iter().max_by(|a, b| a.0.len().cmp(&b.0.len()).then(a.1.cmp(&b.1))).map(|(n, _)| n).unwrap_or_default();
            (name, m)
        })
        .collect();
    out.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    out.truncate(20);
    out
}

/// The people in an author field: "A; B", "A and B", "A, B, C", or
/// "Last, First".
fn split_authors(field: &str) -> Vec<String> {
    let field = field.trim();
    if field.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<String> = Vec::new();
    for chunk in field.split([';', '&', '/', '|']) {
        for p in chunk.split(" and ").flat_map(|x| x.split(" y ")) {
            parts.push(p.trim().to_string());
        }
    }
    // "Knuth, Donald" (one comma, two short sides) is one name, reversed.
    let mut out = Vec::new();
    for p in parts {
        let commas = p.matches(',').count();
        if commas == 1 {
            let (a, b) = p.split_once(',').unwrap_or((&p, ""));
            let (a, b) = (a.trim(), b.trim());
            if !a.contains(' ') && !b.is_empty() && b.split_whitespace().count() <= 3 {
                out.push(format!("{b} {a}"));
                continue;
            }
        }
        out.extend(p.split(',').map(|x| x.trim().to_string()));
    }
    out.into_iter().map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty()).collect()
}

/// "knuth d" for "Donald E. Knuth"; None for what isn't a person's name.
fn author_key(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let junk = ["admin", "user", "unknown", "author", "microsoft", "adobe", "owner", "administrator", "default", "anonymous", "desconocido", "usuario", "www", "http", "@", "office", "scanner", "editor", "staff", "team", "inc", "ltd", "corporation", "university", "universidad"];
    if junk.iter().any(|j| lower.contains(j)) || name.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let words: Vec<String> = name.split(|c: char| !c.is_alphabetic() && c != '\'' && c != '-').filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect();
    if words.len() < 2 || words.len() > 5 {
        return None;
    }
    let last = words.last()?;
    if last.chars().count() < 2 {
        return None;
    }
    let first = words.first()?.chars().next()?;
    Some(format!("{last} {first}"))
}

/// Books, papers, slides and invoices, from the shape, length and marks of
/// each document.
fn by_kind(docs: &[Input], min: usize) -> Vec<(String, Vec<usize>)> {
    let mut groups: Vec<(String, Vec<usize>)> = vec![
        (tr("Books").to_string(), Vec::new()),
        (tr("Papers").to_string(), Vec::new()),
        (tr("Slides").to_string(), Vec::new()),
        (tr("Invoices and receipts").to_string(), Vec::new()),
    ];
    for (i, d) in docs.iter().enumerate() {
        if let Some(k) = kind_of(d.profile) {
            groups[k].1.push(i);
        }
    }
    groups.retain(|(_, m)| m.len() >= min);
    groups
}

/// 0 book, 1 paper, 2 slides, 3 invoice or receipt.
pub(crate) fn kind_of(p: &DocProfile) -> Option<usize> {
    let text = p.text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let pages = p.pages;
    if p.aspect > 1.2 && pages >= 4 {
        return Some(2);
    }
    if pages > 0 && pages <= 3 && has(&["invoice", "receipt", "amount due", "total due", "subtotal", "factura", "recibo", "importe", "iva "]) {
        return Some(3);
    }
    if has(&["isbn"]) || pages >= 150 || (pages >= 60 && has(&["chapter 1", "capítulo 1", "table of contents", "índice general"])) {
        return Some(0);
    }
    let paper_marks = has(&["doi:", "doi.org", "arxiv", "abstract", "keywords:", "resumen", "palabras clave"]);
    if paper_marks && (pages == 0 || pages <= 80) {
        return Some(1);
    }
    None
}

/// Languages, when the library holds more than one.
fn by_language(docs: &[Input], min: usize) -> Vec<(String, Vec<usize>)> {
    let names = [tr("English"), tr("Spanish"), tr("French"), tr("German"), tr("Portuguese"), tr("Italian")];
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); names.len()];
    for (i, d) in docs.iter().enumerate() {
        if let Some(l) = language_of(&format!("{} {}", d.profile.title, d.profile.text)) {
            groups[l].push(i);
        }
    }
    let present = groups.iter().filter(|m| m.len() >= min).count();
    if present < 2 {
        return Vec::new();
    }
    names.iter().zip(groups).filter(|(_, m)| m.len() >= min).map(|(n, m)| (n.to_string(), m)).collect()
}

/// The language most of the text's common words belong to (index into
/// English, Spanish, French, German, Portuguese, Italian).
pub(crate) fn language_of(text: &str) -> Option<usize> {
    const WORDS: [&[&str]; 6] = [
        &["the", "and", "of", "to", "is", "in", "that", "with", "for", "this", "are", "which"],
        &["el", "la", "de", "que", "y", "en", "los", "las", "del", "por", "una", "para", "con", "es"],
        &["le", "la", "les", "et", "des", "est", "une", "dans", "que", "pour", "qui", "sur", "avec"],
        &["der", "die", "und", "das", "ist", "nicht", "mit", "den", "ein", "eine", "zu", "von", "auf"],
        &["o", "a", "os", "as", "de", "que", "e", "do", "da", "em", "um", "uma", "não", "para", "com"],
        &["il", "di", "che", "e", "la", "per", "un", "una", "non", "sono", "della", "nel", "con"],
    ];
    let mut counts = [0usize; 6];
    let mut total = 0;
    for w in text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).take(4000) {
        let w = w.to_lowercase();
        total += 1;
        for (l, list) in WORDS.iter().enumerate() {
            if list.contains(&w.as_str()) {
                counts[l] += 1;
            }
        }
    }
    if total < 40 {
        return None;
    }
    let (best, &n) = counts.iter().enumerate().max_by_key(|(_, c)| **c)?;
    let second = counts.iter().enumerate().filter(|(i, _)| *i != best).map(|(_, c)| *c).max().unwrap_or(0);
    (n * 100 >= total * 8 && n as f32 >= second as f32 * 1.3).then_some(best)
}

/// Decades, from the copyright year (or else when the file was made), when
/// the library spans more than one.
fn by_decade(docs: &[Input], min: usize) -> Vec<(String, Vec<usize>)> {
    let mut groups: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        if let Some(y) = year_of(d.profile) {
            groups.entry(y / 10 * 10).or_default().push(i);
        }
    }
    let mut out: Vec<(u32, Vec<usize>)> = groups.into_iter().filter(|(_, m)| m.len() >= min).collect();
    if out.len() < 2 {
        return Vec::new();
    }
    out.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
    out.into_iter().map(|(d, m)| (crate::trf!("{decade}s", decade = d), m)).collect()
}

/// The year a document is from: a copyright line, else the file's creation
/// date.
pub(crate) fn year_of(p: &DocProfile) -> Option<u32> {
    let now = 2100;
    let text = &p.text;
    let lower = text.to_lowercase();
    for mark in ["©", "copyright", "(c)", "derechos reservados"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(mark) {
            let start = from + at + mark.len();
            let mut end = (start + 40).min(lower.len());
            while !lower.is_char_boundary(end) {
                end -= 1;
            }
            if let Some(y) = first_year(&lower[start..end], now) {
                return Some(y);
            }
            from = start;
        }
    }
    let digits: String = p.created.chars().skip_while(|c| !c.is_ascii_digit()).take(4).collect();
    digits.parse::<u32>().ok().filter(|y| (1900..now).contains(y))
}

fn first_year(s: &str, now: u32) -> Option<u32> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(3)).find_map(|i| {
        let w = &b[i..i + 4];
        let edge_ok = (i == 0 || !b[i - 1].is_ascii_digit()) && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit());
        if edge_ok && w.iter().all(u8::is_ascii_digit) {
            std::str::from_utf8(w).ok()?.parse::<u32>().ok().filter(|y| (1900..now).contains(y))
        } else {
            None
        }
    })
}

fn jaccard(a: &HashSet<usize>, b: &HashSet<usize>) -> f32 {
    let inter = a.intersection(b).count() as f32;
    let union = a.union(b).count() as f32;
    if union == 0.0 { 0.0 } else { inter / union }
}

/// A file name read as words: no extension, separators become spaces.
pub(crate) fn clean_file_name(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.chars().map(|c| if c == '_' || c == '-' || c == '.' { ' ' } else { c }).collect()
}

/// The words of `text` worth sorting by, and the pairs of them that sit
/// side by side, each as `(normalised, as written)`.
pub(crate) fn terms(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // Words, broken at anything that isn't a letter or digit. A line break,
    // stop word or number between two words keeps them from pairing up.
    let mut prev: Option<(String, String)> = None;
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        let lower = raw.to_lowercase();
        let keep = lower.chars().count() >= 3
            && lower.chars().any(char::is_alphabetic)
            && !lower.chars().any(|c| c.is_ascii_digit())
            && !STOP.contains(&lower.as_str());
        if !keep {
            prev = None;
            continue;
        }
        let norm = singular(&lower);
        let shown = raw.to_string();
        out.push((norm.clone(), shown.clone()));
        if let Some((pn, ps)) = prev.take() {
            if pn != norm {
                out.push((format!("{pn} {norm}"), format!("{ps} {shown}")));
            }
        }
        prev = Some((norm, shown));
    }
    out
}

/// A rough singular, so "lattices" and "lattice" count as one word.
pub(crate) fn singular(w: &str) -> String {
    let n = w.chars().count();
    if n > 4 && ["xes", "ches", "shes", "sses", "zes"].iter().any(|e| w.ends_with(e)) {
        w[..w.len() - 2].to_string()
    } else if n > 5 && w.ends_with("ies") {
        format!("{}y", &w[..w.len() - 3])
    } else if n > 4 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

/// How to show a term: its most common spelling, in sentence case unless it
/// was written in capitals (an acronym).
pub(crate) fn display_name(term: &str, seen: Option<&HashMap<String, u32>>) -> String {
    let best = seen
        .and_then(|m| m.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0))).map(|(s, _)| s.clone()))
        .unwrap_or_else(|| term.to_string());
    let words: Vec<String> = best
        .split(' ')
        .map(|w| {
            let caps = w.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase) && w.chars().count() > 1;
            if caps { w.to_string() } else { w.to_lowercase() }
        })
        .collect();
    let joined = words.join(" ");
    let mut chars = joined.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => joined,
    }
}

/// Words that say nothing about what a document is about, in English and
/// Spanish, plus words every paper and form is full of.
pub(crate) const STOP: &[&str] = &[
    // English
    "the", "and", "for", "are", "but", "not", "you", "all", "any", "can", "had", "her", "was", "one", "our", "out", "has", "his",
    "how", "its", "may", "new", "now", "old", "see", "two", "way", "who", "did", "get", "let", "put", "say", "she", "too", "use",
    "that", "this", "with", "from", "they", "will", "would", "there", "their", "what", "about", "which", "when", "make", "like",
    "time", "just", "know", "take", "into", "year", "your", "some", "could", "them", "than", "then", "look", "only", "come",
    "over", "think", "also", "back", "after", "work", "first", "well", "even", "want", "because", "these", "give", "most",
    "very", "were", "been", "have", "more", "such", "here", "where", "each", "other", "those", "both", "being", "does", "done",
    "should", "must", "might", "shall", "upon", "within", "without", "between", "through", "under", "while", "whether",
    "however", "therefore", "thus", "hence", "since", "although", "though", "every", "many", "much", "same", "own", "per",
    "via", "etc", "yet", "nor", "off", "onto", "among", "across", "against", "along", "around", "before", "behind", "below",
    "beyond", "during", "except", "inside", "outside", "toward", "towards", "until", "again", "further", "once", "why",
    "rather", "quite", "still", "already", "always", "never", "often", "less", "least", "few", "several", "another", "either",
    "neither", "something", "anything", "nothing", "everything", "someone", "anyone", "whose", "whom", "itself", "himself",
    "herself", "themselves", "ourselves", "yourself", "myself", "say", "says", "said", "made", "makes", "used", "uses", "using",
    "given", "gives", "taken", "takes", "show", "shows", "shown", "find", "found", "way", "ways", "case", "cases", "point",
    "part", "parts", "thing", "things", "kind", "sort", "form", "fact", "sense", "terms", "term", "place", "number", "example",
    "first", "second", "third", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "end", "start",
    // Words that describe rather than name a subject
    "full", "high", "low", "based", "general", "main", "total", "resolved", "open", "single", "multiple", "different",
    "various", "specific", "simple", "complete", "partial", "large", "small", "following", "important", "possible",
    "available", "related", "standard", "common", "overall", "current", "recent", "early", "late", "last", "next", "whole",
    "basic", "real", "true", "false", "left", "right", "top", "bottom", "good", "best", "better", "great", "little", "long",
    "short", "big", "certain", "clear", "free", "able", "due", "like", "least", "non", "type", "types", "set", "sets", "level",
    "value", "values", "order", "result", "results", "line", "lines", "side", "step", "steps", "item", "items", "list",
    "name", "names", "date", "data sheet",
    // Documents
    "page", "pages", "pdf", "figure", "fig", "table", "chapter", "section", "appendix", "contents", "introduction",
    "conclusion", "abstract", "references", "bibliography", "index", "volume", "vol", "edition", "copyright", "rights",
    "reserved", "http", "https", "www", "com", "org", "doi", "isbn", "issn", "pp", "et", "al", "ibid", "draft", "version",
    "document", "documents", "file", "files", "untitled", "copy", "scan", "final", "notes", "note", "proof", "lemma",
    "theorem", "definition", "proposition", "corollary", "remark", "eq", "equation", "see", "cf",
    // Spanish
    "que", "los", "las", "del", "por", "con", "una", "uno", "unos", "unas", "para", "como", "más", "mas", "pero", "sus",
    "este", "esta", "estos", "estas", "ese", "esa", "esos", "esas", "aquel", "aquella", "entre", "cuando", "muy", "sin",
    "sobre", "también", "tambien", "hasta", "hay", "donde", "quien", "quienes", "desde", "todo", "toda", "todos", "todas",
    "nos", "durante", "uno", "les", "ni", "contra", "otros", "otras", "otro", "otra", "ese", "eso", "ante", "ellos", "ellas",
    "esto", "antes", "algunos", "algunas", "qué", "unos", "porque", "cual", "cuál", "puede", "pueden", "ser", "son", "fue",
    "fueron", "era", "eran", "está", "están", "esta", "han", "has", "hemos", "tiene", "tienen", "tener", "hacer", "cada",
    "según", "segun", "así", "asi", "sólo", "solo", "dos", "tres", "año", "años", "vez", "veces", "parte", "caso", "forma",
    "página", "pagina", "capítulo", "capitulo", "sección", "seccion", "tabla", "figura", "introducción", "introduccion",
    "conclusión", "conclusion", "resumen", "referencias", "bibliografía", "bibliografia", "índice", "indice", "documento",
    "archivo", "copia", "versión", "version", "nombre", "fecha", "firma",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(title: &str, text: &str) -> DocProfile {
        DocProfile { title: title.into(), text: text.into(), ..Default::default() }
    }

    fn run(docs: &[(&str, DocProfile)], existing: &[(String, String)]) -> Vec<Suggestion> {
        let none: Vec<String> = Vec::new();
        let inputs: Vec<Input> = docs.iter().map(|(id, p)| Input { id, file_name: "x.pdf", profile: p, topics: &none }).collect();
        suggest(&inputs, existing)
    }

    #[test]
    fn shared_subjects_become_topics() {
        let docs = [
            ("a", doc("Algebraic geometry notes", "schemes and sheaves in algebraic geometry, algebraic geometry again")),
            ("b", doc("An introduction to algebraic geometry", "varieties; algebraic geometry; algebraic geometry")),
            ("c", doc("Sourdough bread baking", "flour water salt; sourdough starter; bread baking at home")),
            ("d", doc("Bread baking for beginners", "kneading dough, bread baking, sourdough")),
        ];
        let s = run(&docs, &[]);
        let find = |name: &str| s.iter().find(|x| x.name.to_lowercase() == name).map(|x| x.docs.clone());
        let mut geo = find("algebraic geometry").expect("geometry topic");
        geo.sort();
        assert_eq!(geo, vec!["a", "b"]);
        let bread = s.iter().find(|x| x.name.to_lowercase().contains("bread") || x.name.to_lowercase().contains("sourdough")).expect("baking topic");
        assert!(bread.docs.contains(&"c".to_string()) && bread.docs.contains(&"d".to_string()));
        // No topic mixes the two subjects.
        assert!(s.iter().all(|x| !(x.docs.contains(&"a".to_string()) && x.docs.contains(&"c".to_string()))));
    }

    #[test]
    fn a_document_can_join_several_topics() {
        let docs = [
            ("a", doc("Machine learning for medicine", "machine learning, medicine, machine learning")),
            ("b", doc("Machine learning basics", "machine learning machine learning")),
            ("c", doc("Medicine today", "medicine and more medicine")),
        ];
        let s = run(&docs, &[]);
        let with_a = s.iter().filter(|x| x.docs.contains(&"a".to_string())).count();
        assert!(with_a >= 2, "a is in {with_a} topics: {s:?}");
    }

    #[test]
    fn existing_topics_are_reused() {
        let docs = [
            ("a", doc("Tax return 2024", "income tax")),
            ("b", doc("Tax receipts", "tax deductions")),
        ];
        let s = run(&docs, &[("t1".into(), "Taxes".into())]);
        let t = s.iter().find(|x| x.existing.as_deref() == Some("t1")).expect("reuses Taxes");
        assert_eq!(t.docs.len(), 2);
        assert!(!s.iter().any(|x| x.existing.is_none() && x.name.to_lowercase() == "tax"), "no duplicate of Taxes: {s:?}");
    }

    #[test]
    fn nothing_to_suggest_for_unrelated_documents() {
        let docs = [("a", doc("Apples", "orchards")), ("b", doc("Volcanoes", "lava"))];
        assert!(run(&docs, &[]).is_empty());
    }

    #[test]
    fn vague_words_are_not_topics() {
        let docs = [
            ("a", doc("Intelligence in systems", "intelligence system intelligence system")),
            ("b", doc("Systems of intelligence", "intelligence system")),
        ];
        let s = run(&docs, &[]);
        assert!(s.iter().all(|x| !["intelligence", "system"].contains(&x.name.to_lowercase().as_str())), "{s:?}");
    }

    #[test]
    fn subjects_go_inside_their_field() {
        let docs = [
            ("a", doc("Algebraic topology", "homology, manifold, theorem, algebraic topology")),
            ("b", doc("Introduction to algebraic topology", "homology groups, theorem, lemma, algebraic topology")),
            ("c", doc("Number theory", "prime numbers, theorem, lemma, number theory, polynomial")),
        ];
        let none: Vec<String> = Vec::new();
        let inputs: Vec<Input> = docs.iter().map(|(id, p)| Input { id, file_name: "x.pdf", profile: p, topics: &none }).collect();
        let s = suggest_with(&inputs, &[], &Options::default());
        let math = s.iter().position(|x| x.facet == Facet::Field).expect("a field");
        let topo = s.iter().find(|x| x.name.to_lowercase() == "algebraic topology").expect("subject");
        assert_eq!(topo.parent, Some(math), "{s:?}");
        // Parents come first.
        assert!(s.iter().enumerate().all(|(i, x)| x.parent.is_none_or(|p| p < i)));
    }

    #[test]
    fn authors_kinds_and_languages() {
        let p = |author: &str, text: &str, pages: u32| DocProfile { author: author.into(), text: text.into(), pages, ..Default::default() };
        let docs = [
            ("a", p("Knuth, Donald", &"the art of the program and the thing is that the code in this is for the reader with which we are ".repeat(3), 650)),
            ("b", p("Donald E. Knuth", &"the volume of the algorithms and the thing is that the code in this is for the reader with which we are ".repeat(3), 700)),
            ("c", p("Ana Pérez", &"el libro de la casa y los niños que en la escuela por una vez para con el es de la que y en los las ".repeat(3), 12)),
            ("d", p("Luis Gómez; Ana Pérez", &"la historia de los pueblos y la casa que en el campo por una vida para con el es de la que y en ".repeat(3), 9)),
        ];
        let none: Vec<String> = Vec::new();
        let inputs: Vec<Input> = docs.iter().map(|(id, p)| Input { id, file_name: "x.pdf", profile: p, topics: &none }).collect();
        let opts = Options { subject: false, author: true, kind: true, language: true, ..Options::default() };
        let s = suggest_with(&inputs, &[], &opts);
        let names: Vec<String> = s.iter().map(|x| x.name.clone()).collect();
        assert!(names.iter().any(|n| n == "Donald E. Knuth"), "{names:?}");
        assert!(names.iter().any(|n| n == "Ana Pérez"), "{names:?}");
        assert!(names.iter().any(|n| n == "Books"), "{names:?}");
        assert!(names.iter().any(|n| n == "English") && names.iter().any(|n| n == "Spanish"), "{names:?}");
        // Several kinds of topic: each inside its own group.
        assert!(s.iter().filter(|x| x.facet == Facet::Author).all(|x| x.parent.is_some_and(|p| s[p].facet == Facet::Group)));
    }

    #[test]
    fn years_come_from_copyright_lines() {
        let p = DocProfile { text: "Copyright © 2009 by Someone. All rights reserved.".into(), created: "D:20210101".into(), ..Default::default() };
        assert_eq!(year_of(&p), Some(2009));
        let q = DocProfile { created: "D:20210101".into(), ..Default::default() };
        assert_eq!(year_of(&q), Some(2021));
    }

    #[test]
    fn words_are_normalised() {
        assert_eq!(singular("lattices"), "lattice");
        assert_eq!(singular("theories"), "theory");
        assert_eq!(singular("class"), "class");
        assert_eq!(singular("classes"), "class");
        assert_eq!(singular("taxes"), "tax");
        assert_eq!(display_name("pdf tool", None), "Pdf tool");
        let mut seen = HashMap::new();
        seen.insert("NASA".to_string(), 3);
        assert_eq!(display_name("nasa", Some(&seen)), "NASA");
    }
}
