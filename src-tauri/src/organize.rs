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

    // ── Fields, and their branches ──
    let table = fields();
    let doc_grams: Vec<HashMap<String, f32>> = docs.iter().map(|d| grams(d.profile, d.file_name)).collect();
    let mut field_members: Vec<Vec<usize>> = vec![Vec::new(); table.len()];
    for (i, g) in doc_grams.iter().enumerate() {
        for f in best_fields(&table, g, 6.0) {
            field_members[f].push(i);
        }
    }
    // Every curated topic placed, as (suggestion index, members, depth):
    // subjects go inside the deepest one that holds most of their documents.
    let mut nodes: Vec<(usize, Vec<usize>, usize)> = Vec::new();
    let mut field_index: Vec<(usize, Vec<usize>)> = Vec::new(); // (suggestion index, members)
    if opts.detail != Detail::Detailed || opts.nest {
        let mut ranked: Vec<(usize, &Vec<usize>)> = field_members.iter().enumerate().filter(|(_, m)| m.len() >= min).collect();
        // Not a field that is nearly the whole of a larger library: it
        // wouldn't sort anything.
        ranked.retain(|(_, m)| n < 6 || m.len() * 10 < n * 9);
        ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        for (f, members) in ranked.into_iter().take(max_fields) {
            let idx = out.len();
            field_index.push((idx, members.clone()));
            nodes.push((idx, members.clone(), 1));
            out.push(Suggestion { name: table[f].name.to_string(), existing: None, docs: members.iter().map(|&i| docs[i].id.to_string()).collect(), parent: None, also: Vec::new(), facet: Facet::Field });
            // Its branches, among its own documents ("Robotics" →
            // "Mobile robots"), unless only broad fields were asked for.
            if opts.detail == Detail::Broad || !opts.nest || table[f].subs.is_empty() {
                continue;
            }
            let subs = &table[f].subs;
            let mut sub_members: Vec<Vec<usize>> = vec![Vec::new(); subs.len()];
            for &i in members {
                for s in best_fields(subs, &doc_grams[i], 4.0) {
                    sub_members[s].push(i);
                }
            }
            let mut ranked: Vec<(usize, Vec<usize>)> = sub_members.into_iter().enumerate().filter(|(_, m)| m.len() >= min).collect();
            ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
            for (s, m) in ranked.into_iter().take(8) {
                let sidx = out.len();
                nodes.push((sidx, m.clone(), 2));
                out.push(Suggestion { name: subs[s].name.to_string(), existing: None, docs: m.iter().map(|&i| docs[i].id.to_string()).collect(), parent: Some(idx), also: Vec::new(), facet: Facet::Field });
            }
        }
    }
    let in_field: HashSet<usize> = field_index.iter().flat_map(|(_, m)| m.iter().copied()).collect();
    let mut curated_names: HashSet<String> = HashSet::new();
    for f in &table {
        curated_names.insert(f.name.to_lowercase());
        for s in &f.subs {
            curated_names.insert(s.name.to_lowercase());
        }
    }

    // ── Subjects ──
    // Broad: subjects only for what no field took, so nothing is left out.
    let max_subjects = if opts.detail == Detail::Broad { 8 } else { max_subjects };
    let pool: Vec<usize> = if opts.detail == Detail::Broad { (0..n).filter(|i| !in_field.contains(i)).collect() } else { (0..n).collect() };
    if pool.len() < min {
        let ordered = tree_order(std::mem::take(out));
        *out = ordered;
        return;
    }
    let mut words = Words { bags: vec![HashMap::new(); n], heads: vec![HashSet::new(); n], surface: HashMap::new() };
    for &i in &pool {
        let d = &docs[i];
        let bag = &mut words.bags[i];
        let labels = format!("{}\n{}\n{}\n{}", d.profile.title, d.profile.subject, d.profile.keywords, clean_file_name(d.file_name));
        for (term, shown) in terms(&labels) {
            *bag.entry(term.clone()).or_default() += HEAD_WEIGHT;
            *words.surface.entry(term.clone()).or_default().entry(shown).or_default() += 2;
            words.heads[i].insert(term);
        }
        for (term, shown) in terms(&d.profile.outline) {
            *bag.entry(term.clone()).or_default() += OUTLINE_WEIGHT;
            *words.surface.entry(term).or_default().entry(shown).or_default() += 1;
        }
        for (term, shown) in terms(&d.profile.text) {
            *bag.entry(term.clone()).or_default() += 1.0;
            *words.surface.entry(term).or_default().entry(shown).or_default() += 1;
        }
    }
    let stats = Stats::new(&pool, &words);

    let mut taken: Vec<HashSet<usize>> = Vec::new();
    // The user's own topics first: a document about the topic's name goes in.
    for (tid, tname) in existing {
        let key: Vec<String> = terms(tname).into_iter().map(|(t, _)| t).collect();
        let Some(term) = key.iter().max_by_key(|t| t.split(' ').count()) else { continue };
        let members: Vec<usize> = pool.iter().copied().filter(|&i| stats.about(&words, i, term)).collect();
        let add: Vec<String> = members.iter().filter(|&&i| !docs[i].topics.contains(tid)).map(|&i| docs[i].id.to_string()).collect();
        taken.push(members.iter().copied().collect());
        if !add.is_empty() && !out.iter().any(|s| s.name.eq_ignore_ascii_case(tname)) {
            out.push(Suggestion { name: tname.clone(), existing: Some(tid.clone()), docs: add, parent: None, also: Vec::new(), facet: Facet::Subject });
        }
    }
    let mut skip: HashSet<String> = existing.iter().flat_map(|(_, name)| terms(name).into_iter().map(|(t, _)| t)).collect();
    skip.extend(curated_names.iter().cloned());
    let found = pick_subjects(&pool, &words, &stats, min, max_subjects, &skip, &mut taken);

    let field_ids: Vec<usize> = field_index.iter().map(|(i, _)| *i).collect();
    let mut subject_nodes: Vec<usize> = Vec::new();
    for (_, name, members) in found {
        // Inside the deepest curated topic most of its documents are in
        // ("Kinematics" in "Robotics › Kinematics and dynamics"), and shown
        // in any other field that holds a good part of them too
        // ("Planning" in both "Artificial intelligence" and "Robotics").
        let (parent, also) = if opts.nest {
            let cover = |m: &Vec<usize>| members.iter().filter(|i| m.contains(i)).count();
            let parent = nodes.iter().filter(|(_, m, _)| cover(m) * 10 >= members.len() * 6).max_by_key(|(idx, m, depth)| (*depth, cover(m), std::cmp::Reverse(*idx))).map(|(idx, _, _)| *idx);
            let top = parent.map(|p| top_of(out, p));
            let mut by: Vec<(usize, usize)> = field_index.iter().filter(|(idx, _)| Some(*idx) != top).map(|(idx, m)| (*idx, cover(m))).collect();
            by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let also = if parent.is_some() { by.iter().filter(|(_, k)| *k >= min && *k * 10 >= members.len() * 4).map(|(idx, _)| *idx).take(2).collect() } else { Vec::new() };
            (parent, also)
        } else {
            (None, Vec::new())
        };
        subject_nodes.push(out.len());
        out.push(Suggestion { name, existing: None, docs: members.iter().map(|&i| docs[i].id.to_string()).collect(), parent, also, facet: Facet::Subject });
    }

    // ── Deeper: each large topic split by what sets its documents apart ──
    // Counted among that topic's documents only, a word every one of them
    // shares ("robot" in Robotics) says nothing, and the words that tell
    // them apart ("gripper", "quadruped") come up instead.
    let max_depth = match opts.detail {
        Detail::Broad => 0,
        Detail::Balanced => 3,
        Detail::Detailed => 4,
    };
    let per_node = if opts.detail == Detail::Detailed { 7 } else { 4 };
    let split_at = (min * 3).max(6);
    if opts.nest && max_depth > 0 {
        let index: HashMap<&str, usize> = docs.iter().enumerate().map(|(i, d)| (d.id, i)).collect();
        let in_pool: HashSet<usize> = pool.iter().copied().collect();
        let mut queue: Vec<usize> = nodes.iter().map(|(i, _, _)| *i).chain(subject_nodes.iter().copied()).collect();
        let mut q = 0;
        while q < queue.len() {
            let node = queue[q];
            q += 1;
            let depth = depth_of(out, node);
            if depth >= max_depth {
                continue;
            }
            let members: Vec<usize> = out[node].docs.iter().filter_map(|id| index.get(id.as_str()).copied()).filter(|i| in_pool.contains(i)).collect();
            if members.len() < split_at {
                continue;
            }
            let kids: Vec<usize> = (0..out.len()).filter(|&j| out[j].parent == Some(node)).collect();
            if kids.len() >= per_node {
                continue;
            }
            // Not a word of the topic itself or of those it sits in, nor a
            // topic already there.
            let mut skip = skip.clone();
            let mut up = Some(node);
            while let Some(u) = up {
                skip.extend(terms(&out[u].name).into_iter().map(|(t, _)| t));
                up = out[u].parent;
            }
            let mut taken: Vec<HashSet<usize>> = kids.iter().map(|&k| out[k].docs.iter().filter_map(|id| index.get(id.as_str()).copied()).collect()).collect();
            for &k in &kids {
                skip.extend(terms(&out[k].name).into_iter().map(|(t, _)| t));
            }
            let local = Stats::new(&members, &words);
            for (_, name, m) in pick_subjects(&members, &words, &local, min, per_node - kids.len(), &skip, &mut taken) {
                if out.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                queue.push(out.len());
                out.push(Suggestion { name, existing: None, docs: m.iter().map(|&i| docs[i].id.to_string()).collect(), parent: Some(node), also: Vec::new(), facet: Facet::Subject });
            }
        }
    }

    // A field holding a single subject with the same documents is an empty
    // extra level: the subject's name says more, so it stands alone. (A
    // curated branch stays: "Robotics › Manipulators" says where it is.)
    for &idx in &field_ids {
        let kids: Vec<usize> = (0..out.len()).filter(|&j| out[j].parent == Some(idx)).collect();
        if let [only] = kids[..] {
            if out[only].facet != Facet::Subject {
                continue;
            }
            let field_set: HashSet<&String> = out[idx].docs.iter().collect();
            let kid_set: HashSet<&String> = out[only].docs.iter().collect();
            let inter = field_set.intersection(&kid_set).count() as f32;
            let union = field_set.union(&kid_set).count().max(1) as f32;
            if inter / union >= 0.85 {
                out[only].parent = None;
                out[idx].docs.clear();
            }
        }
    }
    let ordered = tree_order(std::mem::take(out));
    *out = ordered;
}

/// What was read from each document for finding subjects: weighted terms,
/// the terms of its labels, and how each term was written.
struct Words {
    bags: Vec<HashMap<String, f32>>,
    heads: Vec<HashSet<String>>,
    surface: HashMap<String, HashMap<String, u32>>,
}

/// Term weights among a set of documents (tf-idf counted within the set).
struct Stats {
    df: HashMap<String, usize>,
    np: usize,
    weights: Vec<HashMap<String, f32>>,
    strongest: Vec<HashSet<String>>,
}

impl Stats {
    fn new(pool: &[usize], w: &Words) -> Self {
        let n = w.bags.len();
        let mut df: HashMap<String, usize> = HashMap::new();
        for &i in pool {
            for t in w.bags[i].keys() {
                *df.entry(t.clone()).or_default() += 1;
            }
        }
        let np = pool.len();
        let idf = |t: &str| ((np as f32 + 1.0) / (df.get(t).copied().unwrap_or(1) as f32 + 0.5)).ln();
        let mut weights: Vec<HashMap<String, f32>> = vec![HashMap::new(); n];
        let mut strongest: Vec<HashSet<String>> = vec![HashSet::new(); n];
        for &i in pool {
            let wt: HashMap<String, f32> = w.bags[i].iter().filter(|(t, _)| !vague(t)).map(|(t, c)| (t.clone(), (1.0 + c).ln() * idf(t))).collect();
            let mut ranked: Vec<(&String, &f32)> = wt.iter().collect();
            ranked.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
            strongest[i] = ranked.iter().take(TOP_TERMS).map(|(t, _)| (*t).clone()).collect();
            weights[i] = wt;
        }
        Self { df, np, weights, strongest }
    }

    /// Whether document `i` is about `term`: in its labels, or among its
    /// strongest terms and more than met in passing.
    fn about(&self, w: &Words, i: usize, term: &str) -> bool {
        w.heads[i].contains(term) || (self.strongest[i].contains(term) && w.bags[i].get(term).copied().unwrap_or(0.0) >= 3.0)
    }
}

/// The best subjects among `pool`: terms several of its documents are
/// about, but not nearly all, as (term, name shown, members), at most
/// `max`. Skips the terms in `skip`, and any whose documents mostly repeat
/// a set in `taken` (which grows with each one chosen).
fn pick_subjects(pool: &[usize], w: &Words, st: &Stats, min: usize, max: usize, skip: &HashSet<String>, taken: &mut Vec<HashSet<usize>>) -> Vec<(String, String, Vec<usize>)> {
    let np = st.np;
    let max_df = if np <= 3 { np } else { ((np as f32) * 0.7).ceil() as usize };
    let mut candidates: Vec<(String, f32, Vec<usize>)> = st
        .df
        .iter()
        .filter(|(t, &c)| c >= min && c <= max_df && !skip.contains(t.as_str()) && !vague(t))
        .filter_map(|(t, _)| {
            let members: Vec<usize> = pool.iter().copied().filter(|&i| st.about(w, i, t)).collect();
            if members.len() < min || members.len() > max_df {
                return None;
            }
            // A word in titles or keywords says more than one met in passing.
            // One word alone must name the subject of two of its documents;
            // a phrase named only by body text needs more documents behind it.
            let in_labels = members.iter().filter(|&&i| w.heads[i].contains(t.as_str())).count();
            let phrase = t.contains(' ');
            if !phrase && in_labels < 2 {
                return None;
            }
            if phrase && in_labels == 0 && members.len() < min.max(3) {
                return None;
            }
            let mut score: f32 = members.iter().map(|&i| st.weights[i].get(t.as_str()).copied().unwrap_or(0.0) * if w.heads[i].contains(t.as_str()) { 2.0 } else { 1.0 }).sum();
            if in_labels == 0 {
                score *= 0.5;
            }
            score *= (members.len() as f32).sqrt();
            if phrase {
                score *= 1.5; // "algebraic geometry" says more than "geometry"
            }
            Some((t.clone(), score, members))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut chosen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (term, _, members) in candidates {
        if out.len() >= max {
            break;
        }
        let set: HashSet<usize> = members.iter().copied().collect();
        // Skip one that mostly repeats a topic already chosen, or a word
        // inside a chosen phrase ("geometry" once "algebraic geometry" is in).
        let repeats = taken.iter().any(|other| jaccard(&set, other) >= 0.6);
        let part_of = chosen.iter().any(|c| c.split(' ').any(|x| x == term) || term.split(' ').any(|x| x == c));
        if repeats || part_of {
            continue;
        }
        let name = display_name(&term, w.surface.get(&term));
        chosen.push(term.clone());
        taken.push(set);
        out.push((term, name, members));
    }
    out
}

/// How many levels down suggestion `i` sits (1 at the top).
fn depth_of(out: &[Suggestion], i: usize) -> usize {
    let mut d = 1;
    let mut p = out[i].parent;
    while let Some(q) = p {
        d += 1;
        p = out[q].parent;
        if d > 16 {
            break;
        }
    }
    d
}

/// The topmost suggestion `i` sits inside (itself at the top).
fn top_of(out: &[Suggestion], mut i: usize) -> usize {
    for _ in 0..16 {
        match out[i].parent {
            Some(p) => i = p,
            None => break,
        }
    }
    i
}

/// The suggestions as a tree read top to bottom: each right after its
/// parent and its parent's earlier children (and all they hold), in the
/// order they were found otherwise. Parents and cross references are
/// renumbered to match.
fn tree_order(out: Vec<Suggestion>) -> Vec<Suggestion> {
    let n = out.len();
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (i, s) in out.iter().enumerate() {
        match s.parent.filter(|&p| p < n && p != i) {
            Some(p) => kids[p].push(i),
            None => roots.push(i),
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        order.push(i);
        stack.extend(kids[i].iter().rev());
    }
    // Anything caught in a loop of parents goes last, at the top.
    for i in 0..n {
        if !seen[i] {
            order.push(i);
        }
    }
    let mut at = vec![0; n];
    for (new, &old) in order.iter().enumerate() {
        at[old] = new;
    }
    let mut slots: Vec<Option<Suggestion>> = out.into_iter().map(Some).collect();
    order
        .iter()
        .map(|&old| {
            let mut s = slots[old].take().expect("each once");
            s.parent = s.parent.filter(|&p| p < n && at[p] < at[old]).map(|p| at[p]);
            s.also = s.also.iter().filter(|&&a| a < n).map(|&a| at[a]).collect();
            s
        })
        .collect()
}

/// The fields a document belongs to (indices into `table`), by its
/// weighted words: the one it is most about, and a second when nearly as
/// strong. `floor` is the least score that counts.
fn best_fields(table: &[Field], grams: &HashMap<String, f32>, floor: f32) -> Vec<usize> {
    let mut scores: Vec<(usize, f32)> = table
        .iter()
        .enumerate()
        .map(|(f, field)| (f, field.words.iter().map(|w| grams.get(w.as_str()).copied().unwrap_or(0.0).min(10.0)).sum::<f32>()))
        .filter(|(_, s)| *s >= floor)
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

/// The fields a document belongs to (indices into `fields()`): the one it
/// is most about, and a second when nearly as strong.
pub(crate) fn doc_fields(table: &[Field], profile: &DocProfile, file_name: &str) -> Vec<usize> {
    best_fields(table, &grams(profile, file_name), 6.0)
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
    /// Its branches ("Robotics" → "Mobile robots"), matched the same way
    /// among the field's own documents.
    pub(crate) subs: Vec<Field>,
}

impl Field {
    fn with(mut self, subs: Vec<Field>) -> Self {
        self.subs = subs;
        self
    }
}

fn field(name: &'static str, words: &str) -> Field {
    let words = words
        .split(',')
        .map(|w| w.split_whitespace().map(|x| singular(&x.to_lowercase())).collect::<Vec<_>>().join(" "))
        .filter(|w| !w.is_empty())
        .collect();
    Field { name, words, subs: Vec::new() }
}

/// The fields Folio knows, in English and Spanish words. Each list holds
/// words specific enough that a few of them together settle the field.
pub(crate) fn fields() -> Vec<Field> {
    vec![
        field(tr("Mathematics"), "mathematics, algebra, calculus, topology, geometry, theorem, lemma, corollary, integral, derivative, polynomial, matrix, matrices, manifold, homology, number theory, linear algebra, differential equation, eigenvalue, combinatorics, analysis real, real analysis, complex analysis, group theory, field extension, vector space, matemáticas, matemática, álgebra, cálculo, topología, geometría, teorema, ecuación diferencial, proof, conjecture, axiom, convergence, topological, algebraic, combinatorial, inequality, polynomial ring, prime number, modular arithmetic, abstract algebra, galois theory, category theory, measure theory, functional analysis, probability theory, numerical analysis, optimization, convex, graph theory, demostración, conjetura, desigualdad, análisis numérico, optimización, prova, função, sequência, desigualdade, álgebra linear, cálculo diferencial")
        .with(vec![
            field(tr("Algebra"), "abstract algebra, galois, homomorphism, field extension, group theory, ring theory, álgebra abstracta, grupo, anillo, homomorfismo"),
            field(tr("Linear algebra"), "linear algebra, matrix, matrices, eigenvalue, eigenvector, vector space, linear map, determinant, álgebra lineal, matriz, autovalor, espacio vectorial"),
            field(tr("Analysis"), "real analysis, complex analysis, measure theory, lebesgue, functional analysis, banach, hilbert space, convergence, continuity, análisis real, análisis complejo, teoría de la medida, convergencia"),
            field(tr("Calculus"), "calculus, derivative, integral, differentiation, integration, multivariable, cálculo, derivada, límite"),
            field(tr("Geometry and topology"), "geometry, topology, manifold, homology, homotopy, differential geometry, curvature, riemannian, topological space, geometría, topología, variedad, homología"),
            field(tr("Number theory"), "number theory, prime, modular form, diophantine, congruence, arithmetic, teoría de números, primo, congruencia"),
            field(tr("Combinatorics and graphs"), "combinatorics, graph theory, permutation, enumeration, discrete mathematics, combinatoria, teoría de grafos, grafo, matemática discreta"),
            field(tr("Differential equations"), "differential equation, ode, pde, partial differential, boundary value, dynamical system, ecuación diferencial, sistema dinámico"),
            field(tr("Logic and set theory"), "set theory, model theory, proof theory, axiom, godel, computability, teoría de conjuntos, axioma, lógica matemática"),
        ]),
        field(tr("Statistics"), "statistics, statistical, probability, regression, variance, bayesian, estimator, hypothesis test, distribution, random variable, stochastic, estadística, probabilidad, regresión, varianza, muestreo, statistic, mean, median, standard deviation, correlation, confidence interval, likelihood, bootstrap, anova, chi square, sample, survey, data analysis, histogram, percentile, media, mediana, desviación estándar, correlación, intervalo de confianza, muestra, inferencia, análisis de datos, estatística, média, desvio padrão, correlação, amostra, inferência")
        .with(vec![
            field(tr("Probability"), "probability, random variable, expectation, markov chain, stochastic process, martingale, probabilidad, variable aleatoria, proceso estocástico"),
            field(tr("Statistical inference"), "estimator, hypothesis test, confidence interval, likelihood, p value, maximum likelihood, inferencia, estimador, contraste de hipótesis, intervalo de confianza"),
            field(tr("Regression and time series"), "regression, linear model, anova, time series, forecasting, glm, regresión, series de tiempo, series temporales"),
            field(tr("Bayesian statistics"), "bayesian, prior, posterior, mcmc, bayes, bayesiano, inferencia bayesiana"),
        ]),
        field(tr("Computer science"), "algorithm, algorithms, data structure, complexity, compiler, operating system, computer science, computation, software, programming, database, distributed system, computer network, cryptography, computer, informática, algoritmo, computación, programación, base de datos, sistema operativo, turing, automata, computability, theory of computation, kernel, concurrency, parallel computing, cloud computing, networking, encryption, security, compiler design, information theory, graphics, human computer interaction, ciencia de la computación, ciencias de la computación, concurrencia, computación paralela, criptografía, seguridad informática, redes de computadoras, ciência da computação, computação, algoritmos, segurança, redes")
        .with(vec![
            field(tr("Algorithms and data structures"), "algorithm, data structure, sorting, dynamic programming, graph algorithm, hash table, algoritmo, estructura de datos, programación dinámica"),
            field(tr("Theory of computation"), "automata, turing machine, computability, formal language, np complete, complexity theory, autómata, máquina de turing, computabilidad"),
            field(tr("Operating systems"), "operating system, kernel, scheduling, memory management, file system, process, thread, sistema operativo, núcleo, planificación"),
            field(tr("Networks"), "computer network, tcp, protocol, routing, internet, packet, wireless, red, redes, protocolo, enrutamiento"),
            field(tr("Databases"), "database, sql, query, relational, transaction, nosql, base de datos, consulta, relacional"),
            field(tr("Security and cryptography"), "security, cryptography, encryption, attack, vulnerability, malware, authentication, cipher, seguridad, criptografía, cifrado, vulnerabilidad"),
            field(tr("Distributed systems"), "distributed system, consensus, cloud, cluster, replication, fault tolerance, sistema distribuido, nube, replicación"),
            field(tr("Software engineering"), "software engineering, design pattern, testing, agile, requirement, software architecture, ingeniería de software, patrón de diseño, pruebas"),
        ]),
        field(tr("Programming"), "python, javascript, typescript, java, rust, golang, haskell, c++, kotlin, swift, ruby, php, sql, html, css, react, api, variable, compiler, debugging, git, programming language, source code, código fuente, lenguaje de programación, programming, programmer, coding, object oriented, functional programming, refactoring, unit test, backend, frontend, web development, shell, bash, linux, docker, kubernetes, devops, programar, programador, código, desarrollo de software, desarrollo web, pruebas, programação, código fonte")
        .with(vec![
            field(tr("Python"), "python, numpy, pandas, django, flask, pip"),
            field(tr("Web development"), "javascript, typescript, html, css, react, node, frontend, browser, web development, desarrollo web"),
            field(tr("C and C++"), "cpp, pointer, malloc, c programming, c language, stl, lenguaje c"),
            field(tr("Rust"), "rust, cargo, borrow checker, ownership, crate"),
            field(tr("Java and Kotlin"), "java, kotlin, jvm, spring"),
            field(tr("Functional programming"), "haskell, functional programming, lambda calculus, monad, ocaml, lisp, scheme, clojure, programación funcional"),
        ]),
        field(tr("Machine learning"), "machine learning, deep learning, neural network, neural networks, artificial intelligence, reinforcement learning, transformer, gradient descent, classification, training data, dataset, language model, computer vision, aprendizaje automático, aprendizaje profundo, red neuronal, inteligencia artificial, supervised learning, unsupervised learning, clustering, model training, overfitting, cross validation, embedding, attention, convolutional, recurrent, generative, diffusion, large language model, llm, gpt, bert, pytorch, tensorflow, scikit, aprendizaje supervisado, aprendizaje no supervisado, agrupamiento, entrenamiento, modelo de lenguaje, aprendizado de máquina, aprendizado profundo, rede neural, inteligência artificial")
        .with(vec![
            field(tr("Deep learning"), "deep learning, neural network, convolutional, backpropagation, cnn, rnn, lstm, aprendizaje profundo, red neuronal"),
            field(tr("Reinforcement learning"), "reinforcement learning, policy gradient, reward, markov decision, q learning, aprendizaje por refuerzo, recompensa"),
            field(tr("Natural language processing"), "natural language processing, nlp, language model, transformer, tokenization, text classification, machine translation, word embedding, procesamiento de lenguaje natural"),
            field(tr("Computer vision"), "computer vision, image recognition, object detection, segmentation, image classification, visión por computadora, visión artificial, detección de objetos"),
            field(tr("Statistical learning"), "support vector, svm, decision tree, random forest, clustering, kernel method, boosting, aprendizaje estadístico, árbol de decisión"),
            field(tr("Generative models"), "generative model, gan, diffusion model, variational autoencoder, vae, generative adversarial, modelo generativo"),
        ]),
        field(tr("Physics"), "physics, quantum, relativity, mechanics, thermodynamics, electromagnetism, particle, momentum, energy, entropy, wave function, hamiltonian, lagrangian, field theory, optics, física, cuántica, relatividad, mecánica, termodinámica, electromagnetismo, force, mass, velocity, acceleration, gravity, gravitation, electron, photon, atom, nuclear, quantum field, spin, magnetism, electricity, oscillation, wave, plasma, condensed matter, solid state, fuerza, velocidad, aceleración, gravedad, electrón, fotón, átomo, magnetismo, electricidad, onda, força, velocidade, aceleração, gravidade, elétron, eletricidade")
        .with(vec![
            field(tr("Quantum mechanics"), "quantum mechanics, wave function, schrodinger, spin, qubit, quantum, mecánica cuántica, función de onda"),
            field(tr("Classical mechanics"), "classical mechanics, newton, lagrangian, hamiltonian, oscillation, rigid body, mecánica clásica, oscilación"),
            field(tr("Electromagnetism"), "electromagnetism, maxwell, electric field, magnetic field, electrodynamics, electromagnetismo, campo eléctrico, campo magnético"),
            field(tr("Thermodynamics and statistical physics"), "thermodynamics, entropy, statistical mechanics, heat, partition function, termodinámica, entropía, mecánica estadística"),
            field(tr("Relativity and cosmology"), "relativity, spacetime, general relativity, lorentz, gravitation, cosmology, relatividad, espacio tiempo, gravitación"),
            field(tr("Particle physics"), "particle physics, quark, boson, standard model, hadron, collider, física de partículas"),
            field(tr("Condensed matter"), "condensed matter, solid state, crystal, semiconductor, superconductivity, lattice, materia condensada, estado sólido"),
            field(tr("Optics"), "optics, laser, lens, diffraction, photon, óptica, láser, lente, difracción"),
        ]),
        field(tr("Astronomy"), "astronomy, astrophysics, galaxy, galaxies, star, stellar, planet, cosmology, telescope, black hole, solar system, astronomía, astrofísica, galaxia, estrella, planeta, cosmología, telescopio, nebula, supernova, exoplanet, cosmic, universe, orbit, comet, asteroid, moon, sun, observatory, dark matter, big bang, nebulosa, exoplaneta, universo, órbita, cometa, asteroide, luna, sol, observatorio, materia oscura, lua, observatório"),
        field(tr("Chemistry"), "chemistry, chemical, molecule, molecular, reaction, compound, organic chemistry, inorganic, catalyst, polymer, acid, oxidation, periodic table, química, molécula, reacción, compuesto, catalizador, atom, bond, electron, ion, solution, solvent, synthesis, spectroscopy, chromatography, element, isotope, ph, titration, organic, biochemistry, átomo, enlace, disolución, solvente, síntesis, espectroscopia, elemento, isótopo, orgánica, bioquímica, ligação, solução, síntese, química orgânica")
        .with(vec![
            field(tr("Organic chemistry"), "organic chemistry, carbon, synthesis, functional group, química orgánica, síntesis"),
            field(tr("Inorganic chemistry"), "inorganic, metal, coordination, química inorgánica"),
            field(tr("Physical chemistry"), "physical chemistry, kinetics, spectroscopy, quantum chemistry, química física, fisicoquímica, espectroscopia"),
            field(tr("Biochemistry"), "biochemistry, metabolism, enzyme, bioquímica, metabolismo"),
        ]),
        field(tr("Biology"), "biology, cell, gene, genetic, genome, protein, evolution, organism, species, ecology, enzyme, dna, rna, molecular biology, biología, célula, gen, genética, proteína, evolución, organismo, especie, ecología, botany, zoology, microbiology, bacteria, virus, plant, animal, physiology, anatomy, neuron, immune, metabolism, photosynthesis, mitosis, chromosome, botánica, zoología, microbiología, planta, tejido, fisiología, neurona, inmune, metabolismo, fotosíntesis, cromosoma, botânica, zoologia, microbiologia, tecido, fisiologia, cromossomo")
        .with(vec![
            field(tr("Genetics"), "gene, genetic, genome, dna, heredity, mutation, genética, genoma, mutación"),
            field(tr("Molecular and cell biology"), "cell, protein, molecular biology, enzyme, membrane, rna, célula, proteína, biología molecular"),
            field(tr("Ecology"), "ecology, ecosystem, population, biodiversity, habitat, ecología, ecosistema, biodiversidad"),
            field(tr("Evolution"), "evolution, natural selection, phylogeny, darwin, adaptation, evolución, selección natural, filogenia"),
            field(tr("Microbiology"), "microbiology, bacteria, virus, microorganism, microbiología, microorganismo"),
            field(tr("Neuroscience"), "neuroscience, neuron, brain, synapse, nervous system, neurociencia, neurona, cerebro, sinapsis"),
        ]),
        field(tr("Medicine"), "medicine, medical, clinical, patient, diagnosis, disease, treatment, therapy, surgery, anatomy, pharmacology, symptom, nursing, cancer, cardiology, medicina, médico, clínico, paciente, diagnóstico, enfermedad, tratamiento, cirugía, anatomía, farmacología, hospital, physician, doctor, nurse, health care, healthcare, epidemiology, infection, vaccine, drug, dose, chronic, acute, pathology, radiology, pediatric, psychiatry, emergency, enfermera, enfermería, salud pública, epidemiología, infección, vacuna, fármaco, dosis, crónico, patología, radiología, pediatría, psiquiatria, enfermagem, saúde, doença, tratamento, infecção, vacina")
        .with(vec![
            field(tr("Cardiology"), "heart, cardiac, cardiology, cardiovascular, corazón, cardiología"),
            field(tr("Neurology"), "neurology, stroke, epilepsy, dementia, neurología, epilepsia, demencia"),
            field(tr("Oncology"), "cancer, tumor, oncology, chemotherapy, cáncer, oncología, quimioterapia"),
            field(tr("Pharmacology"), "drug, pharmacology, dose, pharmacokinetic, fármaco, farmacología, dosis"),
            field(tr("Surgery"), "surgery, surgical, operative, cirugía, quirúrgico"),
            field(tr("Anatomy and physiology"), "anatomy, physiology, organ, tissue, anatomía, fisiología, órgano, tejido"),
            field(tr("Infectious diseases"), "infection, infectious, vaccine, antibiotic, infección, vacuna, antibiótico"),
        ]),
        field(tr("Psychology"), "psychology, cognitive, behavior, behaviour, emotion, personality, mental health, therapy, consciousness, psychiatry, psicología, conducta, emoción, personalidad, salud mental, cognition, motivation, child development, social psychology, clinical psychology, anxiety, depression, trauma, intelligence test, neuroscience, cognición, motivación, ansiedad, depresión, estrés, psicólogo, psicoterapia, cognição, motivação, ansiedade, depressão, estresse")
        .with(vec![
            field(tr("Cognitive psychology"), "cognitive, memory, attention, perception, decision making, cognitivo, memoria, atención"),
            field(tr("Clinical psychology"), "clinical, disorder, depression, anxiety, psychotherapy, clínico, trastorno, depresión, ansiedad"),
            field(tr("Developmental psychology"), "developmental, child development, adolescence, infant, desarrollo infantil, adolescencia"),
            field(tr("Social psychology"), "social psychology, attitude, group behavior, prejudice, psicología social, actitud"),
        ]),
        field(tr("Engineering"), "engineering, mechanical engineering, electrical engineering, circuit, signal processing, control system, structural, materials, thermodynamics, manufacturing, electronics, voltage, ingeniería, circuito, electrónica, mechanical, electrical, civil engineering, chemical engineering, industrial engineering, prototype, cad, finite element, fluid mechanics, heat transfer, motor, sensor, actuator, embedded system, microcontroller, arduino, pcb, mecánica, eléctrica, ingeniería civil, ingeniería industrial, prototipo, elemento finito, mecánica de fluidos, sistema embebido, microcontrolador, engenharia, elétrica, mecânica, sistema embarcado")
        .with(vec![
            field(tr("Electrical and electronics"), "circuit, voltage, transistor, amplifier, electronics, electrical engineering, power system, circuito, electrónica, amplificador"),
            field(tr("Mechanical engineering"), "mechanical engineering, machine design, fluid mechanics, heat transfer, gear, mechanism, ingeniería mecánica, mecánica de fluidos, engranaje"),
            field(tr("Control systems"), "control system, control theory, transfer function, feedback, stability, state space, sistema de control, teoría de control, función de transferencia"),
            field(tr("Signal processing"), "signal processing, fourier, filter, sampling, frequency, spectrum, dsp, procesamiento de señales, transformada de fourier, filtro"),
            field(tr("Civil and structural"), "civil engineering, structural, concrete, beam, bridge, ingeniería civil, estructura, hormigón, viga"),
            field(tr("Materials"), "materials science, alloy, composite, stress, strain, fatigue, ciencia de materiales, aleación, compuesto"),
        ]),
        field(tr("Robotics"), "robot, robotics, robotic, manipulator, kinematics, actuator, end effector, gripper, mobile robot, humanoid, slam, ros, servo, autonomous robot, motion planning, robótica, manipulador, cinemática, actuador, robot arm, robotic arm, degree of freedom, degrees of freedom, trajectory, path planning, localization, mapping, odometry, lidar, point cloud, autonomous, autonomy, drone, uav, quadrotor, legged, quadruped, wheeled, locomotion, grasping, grasp, pid, inverse kinematics, forward kinematics, jacobian, denavit, ros2, gazebo, brazo robótico, articulación, trayectoria, localización, mapeo, autónomo, dron, locomoción, agarre, cinemática inversa, robô, braço robótico, autônomo, trajetória")
        .with(vec![
            field(tr("Manipulators and arms"), "manipulator, robot arm, robotic arm, end effector, gripper, grasping, grasp, articulated, serial manipulator, parallel manipulator, industrial robot, pick and place, manipulador, brazo robótico, pinza, efector final"),
            field(tr("Kinematics and dynamics"), "kinematics, inverse kinematics, forward kinematics, jacobian, denavit, hartenberg, dynamics, newton euler, workspace, singularity, degrees of freedom, cinemática, cinemática inversa, dinámica, grados de libertad"),
            field(tr("Mobile robots"), "mobile robot, wheeled, legged, locomotion, quadruped, humanoid, biped, drone, uav, quadrotor, autonomous vehicle, rover, robot móvil, dron, vehículo autónomo, cuadrúpedo, humanoide"),
            field(tr("Localization and mapping"), "slam, localization, mapping, odometry, kalman filter, particle filter, occupancy grid, pose estimation, visual odometry, localización, mapeo, odometría, filtro de kalman"),
            field(tr("Motion planning"), "motion planning, path planning, trajectory, trajectory planning, rrt, obstacle avoidance, configuration space, collision avoidance, planificación de trayectorias, planificación de movimiento, trayectoria"),
            field(tr("Robot control"), "pid, feedback control, impedance control, force control, servo, actuator, torque control, adaptive control, control de robots, controlador, actuador, servomotor"),
            field(tr("Robot perception"), "point cloud, depth camera, stereo vision, lidar, tactile, sensor fusion, object detection, nube de puntos, visión estéreo, fusión de sensores, percepción"),
        ]),
        field(tr("Economics"), "economics, economy, economic, market, inflation, monetary, fiscal, macroeconomics, microeconomics, supply, demand, gdp, trade, labor market, economía, económico, mercado, inflación, macroeconomía, microeconomía, price, prices, labor, labour, wage, unemployment, development economics, game theory, equilibrium, elasticity, monetary policy, central bank, econometrics, recession, capitalism, salario, desempleo, teoría de juegos, equilibrio, política monetaria, banco central, econometría, recesión, capitalismo, salário, desemprego, crescimento, economia")
        .with(vec![
            field(tr("Macroeconomics"), "macroeconomics, inflation, monetary policy, gdp, unemployment, macroeconomía, inflación, política monetaria"),
            field(tr("Microeconomics"), "microeconomics, consumer, firm, game theory, equilibrium, microeconomía, teoría de juegos, equilibrio"),
            field(tr("Econometrics"), "econometrics, panel data, instrumental variable, regression, econometría"),
        ]),
        field(tr("Finance"), "finance, financial, investment, investing, stock, portfolio, accounting, tax, taxes, budget, bank, banking, interest rate, asset, finanzas, financiero, inversión, contabilidad, impuesto, presupuesto, banco, equity, dividend, hedge, derivative, trading, trader, mutual fund, etf, retirement, saving, savings, loan, credit, debt, mortgage, valuation, cash flow, crypto, bitcoin, acciones, dividendo, rendimiento, riesgo, fondo, jubilación, ahorro, préstamo, crédito, deuda, hipoteca, valoración, flujo de caja, ações, investimento, risco, fundo, aposentadoria, poupança, empréstimo, dívida")
        .with(vec![
            field(tr("Investing"), "investment, investing, stock, portfolio, trading, dividend, inversión, bolsa, acciones, cartera"),
            field(tr("Accounting"), "accounting, balance sheet, audit, bookkeeping, contabilidad, auditoría, balance"),
            field(tr("Personal finance"), "personal finance, budget, saving, retirement, debt, finanzas personales, ahorro, jubilación, deuda"),
            field(tr("Corporate finance"), "corporate finance, valuation, cash flow, capital structure, finanzas corporativas, valoración, flujo de caja"),
        ]),
        field(tr("Business"), "business, management, marketing, strategy, startup, entrepreneur, leadership, sales, negocio, negocios, empresa, gestión, estrategia, emprendimiento, liderazgo, ventas, cliente, corporate, advertising, negotiation, project management, operations, supply chain, human resources, productivity, innovation, consulting, compañía, corporativo, marca, publicidad, negociación, gestión de proyectos, operaciones, cadena de suministro, recursos humanos, productividad, innovación, produto, publicidade, gestão, produtividade, inovação")
        .with(vec![
            field(tr("Marketing"), "marketing, brand, advertising, customer, mercadotecnia, marca, publicidad"),
            field(tr("Management and leadership"), "management, leadership, team, organization, gestión, liderazgo, equipo"),
            field(tr("Entrepreneurship"), "startup, entrepreneur, venture, founder, emprendimiento, emprendedor"),
        ]),
        field(tr("Law"), "law, legal, court, contract, statute, constitution, rights, jurisdiction, plaintiff, defendant, regulation, legislation, attorney, derecho, ley, tribunal, contrato, constitución, jurisprudencia, abogado, lawyer, judge, judgment, case law, criminal, civil, penal, procedure, litigation, tort, property, intellectual property, copyright law, patent, trademark, compliance, abogada, juez, sentencia, procedimiento, litigio, propiedad, propiedad intelectual, patente, marca registrada, advogado, juiz, sentença, processo, propriedade, direito")
        .with(vec![
            field(tr("Constitutional law"), "constitution, constitutional, fundamental rights, constitución, constitucional, derechos fundamentales"),
            field(tr("Criminal law"), "criminal, crime, penal, prosecution, delito"),
            field(tr("Civil and contract law"), "contract, civil law, obligation, property, tort, contrato, derecho civil, obligación, propiedad"),
            field(tr("International law"), "international law, treaty, human rights, derecho internacional, tratado, derechos humanos"),
        ]),
        field(tr("Politics"), "politics, political, government, democracy, election, state, parliament, sovereignty, geopolitics, política, gobierno, democracia, elección, estado, parlamento, political science, vote, voting, campaign, president, congress, senate, citizen, citizenship, ideology, liberal, conservative, socialism, international relations, diplomacy, ciencia política, partido, voto, campaña, presidente, congreso, senado, ciudadano, ideología, relaciones internacionales, diplomacia, ciência política, eleição, cidadão, ideologia, relações internacionais"),
        field(tr("History"), "history, historical, century, empire, war, revolution, ancient, medieval, dynasty, colonial, historia, histórico, siglo, imperio, guerra, revolución, antiguo, king, queen, kingdom, battle, civilization, archaeology, ancient rome, greece, middle ages, renaissance, colonialism, independence, world war, cold war, biography, chronicle, rey, reina, reino, batalla, civilización, arqueología, edad media, renacimiento, colonialismo, independencia, guerra mundial, biografía, crónica, rei, rainha, batalha, civilização, arqueologia, idade média, independência")
        .with(vec![
            field(tr("Ancient history"), "ancient, rome, roman, greece, greek, egypt, antiquity, antigua, roma, grecia, egipto"),
            field(tr("Medieval history"), "medieval, middle age, feudal, crusade, edad media, cruzada"),
            field(tr("Modern history"), "renaissance, enlightenment, industrial revolution, colonial, renacimiento, ilustración, revolución industrial"),
            field(tr("Contemporary history"), "world war, cold war, twentieth century, guerra mundial, guerra fría, siglo xx"),
        ]),
        field(tr("Philosophy"), "philosophy, philosophical, ethics, metaphysics, epistemology, logic, ontology, moral, existentialism, kant, plato, aristotle, filosofía, ética, metafísica, epistemología, lógica, philosopher, consciousness, phenomenology, aesthetics, political philosophy, philosophy of mind, analytic, continental, nietzsche, hegel, descartes, hume, wittgenstein, heidegger, filósofo, existencia, conciencia, fenomenología, estética, filosofia, razão, verdade, existência, consciência, fenomenologia")
        .with(vec![
            field(tr("Ethics"), "ethics, moral, virtue, utilitarianism, deontology, ética, virtud"),
            field(tr("Logic"), "logic, modal logic, propositional, predicate, inference, lógica, lógica modal"),
            field(tr("Metaphysics"), "metaphysics, ontology, being, existence, causation, metafísica, ontología"),
            field(tr("Epistemology"), "epistemology, knowledge, justification, belief, skepticism, epistemología, conocimiento, creencia"),
            field(tr("Political philosophy"), "political philosophy, justice, liberty, social contract, filosofía política, justicia, libertad"),
            field(tr("Philosophy of mind"), "philosophy of mind, consciousness, mental state, qualia, filosofía de la mente, conciencia"),
        ]),
        field(tr("Religion"), "religion, religious, theology, god, bible, church, faith, spiritual, prayer, gospel, buddhism, islam, religión, teología, dios, biblia, iglesia, fe, espiritual, oración, christianity, christian, catholic, protestant, judaism, jewish, hinduism, scripture, prophet, saint, worship, mysticism, meditation, cristianismo, cristiano, católico, protestante, judaísmo, escritura, profeta, santo, culto, misticismo, meditación, meditação"),
        field(tr("Literature"), "literature, literary, novel, poetry, poem, fiction, narrative, author, character, story, stories, literatura, literario, novela, poesía, poema, ficción, narrativa, cuento, writer, prose, essay, short story, plot, protagonist, narrator, fantasy, science fiction, mystery, romance, drama, theatre, tragedy, comedy, escritor, prosa, ensayo, trama, protagonista, narrador, clásico, fantasía, ciencia ficción, misterio, teatro, tragedia, comedia, conto, ensaio, enredo, ficção científica")
        .with(vec![
            field(tr("Novels"), "novel, novela"),
            field(tr("Poetry"), "poetry, poem, verse, poesía, poema, verso"),
            field(tr("Drama"), "drama, play, theatre, theater, teatro, obra"),
            field(tr("Literary criticism"), "literary criticism, literary theory, crítica literaria, teoría literaria"),
        ]),
        field(tr("Linguistics"), "linguistics, linguistic, grammar, syntax, semantics, phonology, morphology, vocabulary, language learning, lingüística, gramática, sintaxis, semántica, fonología, vocabulario, phonetics, pragmatics, sociolinguistics, dictionary, lexicon, verb, noun, pronunciation, english grammar, spanish grammar, second language, fonética, pragmática, sociolingüística, traducción, diccionario, léxico, verbo, sustantivo, pronunciación, tradução, dicionário, pronúncia"),
        field(tr("Education"), "education, teaching, student, school, curriculum, pedagogy, classroom, teacher, educación, enseñanza, estudiante, escuela, pedagogía, docente, assessment, exam, homework, college, syllabus, lesson plan, literacy, didactic, e learning, evaluación, examen, tarea, plan de estudios, didáctica, alfabetización, avaliação, exame, didática, alfabetização"),
        field(tr("Sociology"), "sociology, social, society, culture, community, inequality, gender, anthropology, sociología, sociedad, cultura, comunidad, desigualdad, género, antropología, race, ethnicity, migration, urban, poverty, social movement, religion, demography, clase social, raza, etnicidad, migración, urbano, pobreza, movimiento social, demografía, classe social, migração, família, identidade, demografia"),
        field(tr("Art and design"), "art, painting, drawing, sculpture, typography, graphic design, architecture, photography, illustration, arte, pintura, dibujo, escultura, tipografía, arquitectura, fotografía, artist, museum, gallery, color, colour, composition, sketch, user interface, user experience, ux, ui, logo, branding, animation, film, cinema, artista, museo, galería, composición, boceto, interfaz, animación, cine, museu, galeria, cor, composição, esboço"),
        field(tr("Music"), "music, musical, harmony, melody, chord, rhythm, composer, instrument, piano, guitar, música, armonía, melodía, acorde, ritmo, compositor, instrumento, song, songs, score, sheet music, scale, tempo, jazz, classical music, orchestra, symphony, opera, band, singer, guitar chord, music theory, canción, partitura, escala, orquesta, sinfonía, ópera, banda, cantante, teoría musical, canção, orquestra, sinfonia, teoria musical"),
        field(tr("Earth sciences"), "geology, geography, climate, ocean, earthquake, volcano, mineral, rock, weather, environment, environmental, geología, geografía, clima, océano, terremoto, volcán, medio ambiente, plate tectonics, sediment, soil, atmosphere, meteorology, hydrology, glacier, fossil, erosion, climate change, global warming, ecology, tectónica, sedimento, suelo, atmósfera, meteorología, hidrología, glaciar, fósil, erosión, cambio climático, calentamiento global, solo, atmosfera, meteorologia, hidrologia, fóssil, mudança climática"),
        field(tr("Cooking"), "recipe, recipes, cooking, baking, bread, kitchen, ingredient, flour, sugar, oven, dish, cuisine, receta, recetas, cocina, horno, ingrediente, harina, pan, cookbook, cook, chef, meal, dinner, breakfast, lunch, dessert, cake, pastry, dough, sourdough, yeast, pasta, sauce, soup, salad, meat, fish, vegetable, vegetarian, vegan, spice, grill, roast, fry, bake, levain, sourdough starter, libro de cocina, cocinar, cocinero, comida, cena, desayuno, almuerzo, postre, pastel, levadura, salsa, sopa, ensalada, carne, pescado, verdura, vegetariano, especia, asar, hornear, receita, cozinha, cozinhar, sobremesa, bolo, fermento, molho"),
        field(tr("Health and fitness"), "fitness, exercise, workout, nutrition, diet, training, muscle, health, wellness, yoga, ejercicio, entrenamiento, nutrición, dieta, salud, músculo, cardio, weight loss, calorie, protein, sleep, meditation, mindfulness, stretching, bodybuilding, marathon, correr, fuerza, pérdida de peso, caloría, proteína, sueño, meditación, estiramiento, maratón, corrida, força, perda de peso, caloria, sono, alongamento"),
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
        let topo = s.iter().position(|x| x.name.to_lowercase() == "algebraic topology").expect("subject");
        // Inside mathematics, through its branch when one fits.
        assert_eq!(top_of(&s, topo), math, "{s:?}");
        assert!(s[topo].parent.is_some());
        // Parents come first.
        assert!(s.iter().enumerate().all(|(i, x)| x.parent.is_none_or(|p| p < i)));
    }

    fn nested(docs: &[(&str, DocProfile)], detail: Detail) -> Vec<Suggestion> {
        let none: Vec<String> = Vec::new();
        let inputs: Vec<Input> = docs.iter().map(|(id, p)| Input { id, file_name: "x.pdf", profile: p, topics: &none }).collect();
        suggest_with(&inputs, &[], &Options { detail, ..Options::default() })
    }

    fn path(s: &[Suggestion], i: usize) -> String {
        let mut names = vec![s[i].name.clone()];
        let mut p = s[i].parent;
        while let Some(q) = p {
            names.push(s[q].name.clone());
            p = s[q].parent;
        }
        names.reverse();
        names.join(" › ")
    }

    #[test]
    fn robotics_has_its_branches() {
        let docs = [
            ("arm1", doc("Robot manipulators: modelling and control", "robot arm, manipulator, end effector, gripper, grasping, robot, kinematics of the manipulator")),
            ("arm2", doc("Grasping with robotic arms", "gripper design, grasp planning, robot arm, manipulator, end effector, robot")),
            ("arm3", doc("Industrial manipulators", "pick and place with an industrial robot, manipulator, gripper, robot arm")),
            ("mob1", doc("Legged locomotion for mobile robots", "quadruped, legged robot, locomotion, mobile robot, humanoid, robot")),
            ("mob2", doc("Wheeled mobile robots", "wheeled robot, mobile robot, locomotion, rover, robot navigation")),
            ("math1", doc("Linear algebra done right", "matrix, eigenvalue, vector space, linear map, theorem, linear algebra")),
            ("math2", doc("Matrix analysis", "matrix, matrices, eigenvalue, determinant, linear algebra, theorem")),
        ];
        let s = nested(&docs, Detail::Balanced);
        let paths: Vec<String> = (0..s.len()).map(|i| path(&s, i)).collect();
        let find = |p: &str| s.iter().enumerate().find(|(i, _)| paths[*i] == p).map(|(_, x)| { let mut d = x.docs.clone(); d.sort(); d });
        assert_eq!(find("Robotics › Manipulators and arms"), Some(vec!["arm1".to_string(), "arm2".into(), "arm3".into()]), "{paths:?}");
        assert_eq!(find("Robotics › Mobile robots"), Some(vec!["mob1".to_string(), "mob2".into()]), "{paths:?}");
        // Robotics documents stay out of mathematics.
        assert!(s.iter().filter(|x| x.name == "Mathematics").all(|x| !x.docs.iter().any(|d| d.starts_with("arm") || d.starts_with("mob"))), "{paths:?}");
        // Parents come first.
        assert!(s.iter().enumerate().all(|(i, x)| x.parent.is_none_or(|p| p < i)));
    }

    #[test]
    fn a_large_topic_is_split_by_what_sets_its_documents_apart() {
        let docs = [
            ("b1", doc("Sourdough at home", "recipe, sourdough starter, flour, oven, baking, kitchen, sourdough")),
            ("b2", doc("The sourdough book", "sourdough, starter, flour, baking, recipe, kitchen, oven")),
            ("b3", doc("Sourdough loaves", "sourdough, levain, flour, oven, recipe, kitchen, baking")),
            ("p1", doc("Fresh pasta", "pasta, semolina, egg dough, recipe, kitchen, cooking, ingredient")),
            ("p2", doc("Pasta sauces", "pasta, tomato sauce, recipe, kitchen, cooking, ingredient")),
            ("p3", doc("The pasta cookbook", "pasta, ravioli, recipe, kitchen, cooking, ingredient")),
            ("m1", doc("Linear algebra done right", "matrix, eigenvalue, vector space, linear map, theorem, linear algebra")),
            ("m2", doc("Matrix analysis", "matrix, matrices, eigenvalue, determinant, linear algebra, theorem")),
        ];
        let s = nested(&docs, Detail::Balanced);
        let paths: Vec<String> = (0..s.len()).map(|i| path(&s, i)).collect();
        let cooking = s.iter().position(|x| x.name == "Cooking").expect("cooking field");
        let kids: Vec<&Suggestion> = s.iter().filter(|x| x.parent == Some(cooking)).collect();
        assert!(kids.iter().any(|k| k.name.to_lowercase().contains("sourdough") && k.docs.len() == 3), "{paths:?}");
        assert!(kids.iter().any(|k| k.name.to_lowercase().contains("pasta") && k.docs.len() == 3), "{paths:?}");
    }

    #[test]
    fn the_tree_reads_top_down() {
        let sug = |name: &str, parent: Option<usize>| Suggestion { name: name.into(), existing: None, docs: vec!["x".into()], parent, also: Vec::new(), facet: Facet::Subject };
        // Found in this order: A, B, A1 (in A), B1 (in B), A1a (in A1), A2 (in A).
        let s = tree_order(vec![sug("A", None), sug("B", None), sug("A1", Some(0)), sug("B1", Some(1)), sug("A1a", Some(2)), sug("A2", Some(0))]);
        let names: Vec<&str> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["A", "A1", "A1a", "A2", "B", "B1"]);
        assert_eq!(s[2].parent, Some(1));
        assert_eq!(s[5].parent, Some(4));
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
