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

use std::collections::{HashMap, HashSet};

/// What Folio could read about a document.
#[derive(Clone, Debug, Default)]
pub struct DocProfile {
    pub title: String,
    /// Shown by search; not used for topics (a name isn't a subject).
    pub author: String,
    pub subject: String,
    pub keywords: String,
    /// Text from the first pages.
    pub text: String,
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
/// Most topics to suggest at once.
const MAX_TOPICS: usize = 12;
/// A document joins a topic when the term is among its strongest this many.
const TOP_TERMS: usize = 12;

/// Suggest topics for `docs`. `existing` is the user's topics as
/// `(id, name)`. Suggestions come strongest first; ones that would add no
/// document are left out.
pub fn suggest(docs: &[Input], existing: &[(String, String)]) -> Vec<Suggestion> {
    let n = docs.len();
    if n == 0 {
        return Vec::new();
    }
    // Weighted terms per document, plus whether a term is in its labels.
    let mut bags: Vec<HashMap<String, f32>> = Vec::with_capacity(n);
    let mut heads: Vec<HashSet<String>> = Vec::with_capacity(n);
    // The most common spelling seen for each normalised term, for display.
    let mut surface: HashMap<String, HashMap<String, u32>> = HashMap::new();
    for d in docs {
        let mut bag: HashMap<String, f32> = HashMap::new();
        let mut head: HashSet<String> = HashSet::new();
        let labels = format!("{}\n{}\n{}\n{}", d.profile.title, d.profile.subject, d.profile.keywords, clean_file_name(d.file_name));
        for (term, shown) in terms(&labels) {
            *bag.entry(term.clone()).or_default() += HEAD_WEIGHT;
            *surface.entry(term.clone()).or_default().entry(shown).or_default() += 1;
            head.insert(term);
        }
        for (term, shown) in terms(&d.profile.text) {
            *bag.entry(term.clone()).or_default() += 1.0;
            *surface.entry(term).or_default().entry(shown).or_default() += 1;
        }
        bags.push(bag);
        heads.push(head);
    }
    // Document frequency of each term.
    let mut df: HashMap<&str, usize> = HashMap::new();
    for bag in &bags {
        for t in bag.keys() {
            *df.entry(t.as_str()).or_default() += 1;
        }
    }
    // tf-idf per document (idf smoothed so a term in every document still
    // weighs a little), and each document's strongest terms.
    let idf = |t: &str| ((n as f32 + 1.0) / (df.get(t).copied().unwrap_or(1) as f32 + 0.5)).ln();
    let mut weights: Vec<HashMap<String, f32>> = Vec::with_capacity(n);
    let mut strongest: Vec<HashSet<String>> = Vec::with_capacity(n);
    for bag in &bags {
        let w: HashMap<String, f32> = bag.iter().map(|(t, c)| (t.clone(), (1.0 + c).ln() * idf(t))).collect();
        let mut ranked: Vec<(&String, &f32)> = w.iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        strongest.push(ranked.iter().take(TOP_TERMS).map(|(t, _)| (*t).clone()).collect());
        weights.push(w);
    }
    // Is document `i` about `term`? In its labels, or among its strongest
    // terms and mentioned more than in passing.
    let about = |i: usize, term: &str| -> bool {
        heads[i].contains(term) || (strongest[i].contains(term) && bags[i].get(term).copied().unwrap_or(0.0) >= 3.0)
    };

    let mut out: Vec<Suggestion> = Vec::new();
    let mut taken_docs: Vec<HashSet<usize>> = Vec::new();

    // The user's own topics first: a document whose labels or text are
    // about the topic's name goes in.
    for (tid, tname) in existing {
        let key: Vec<String> = terms(tname).into_iter().map(|(t, _)| t).collect();
        let Some(term) = key.iter().max_by_key(|t| t.split(' ').count()) else { continue };
        let members: Vec<usize> = (0..n).filter(|&i| about(i, term) || heads[i].contains(term.as_str())).collect();
        let add: Vec<String> = members.iter().filter(|&&i| !docs[i].topics.contains(tid)).map(|&i| docs[i].id.to_string()).collect();
        taken_docs.push(members.iter().copied().collect());
        if !add.is_empty() {
            out.push(Suggestion { name: tname.clone(), existing: Some(tid.clone()), docs: add });
        }
    }
    let existing_terms: HashSet<String> = existing.iter().flat_map(|(_, name)| terms(name).into_iter().map(|(t, _)| t)).collect();

    // New topics: terms shared by two or more documents (but not almost all
    // of a larger library), scored by how strongly their documents are about them.
    let max_df = if n <= 3 { n } else { ((n as f32) * 0.7).ceil() as usize };
    let mut candidates: Vec<(String, f32, Vec<usize>)> = df
        .iter()
        .filter(|(t, &c)| c >= 2 && c <= max_df && !existing_terms.contains(**t))
        .filter_map(|(t, _)| {
            let members: Vec<usize> = (0..n).filter(|&i| about(i, t)).collect();
            if members.len() < 2 {
                return None;
            }
            // A word in a document's title, keywords or file name says more
            // about it than one met in passing in the text. A topic named
            // only by body text needs more documents behind it.
            let in_labels = members.iter().filter(|&&i| heads[i].contains(*t)).count();
            if in_labels == 0 && members.len() < 3 {
                return None;
            }
            let mut score: f32 = members
                .iter()
                .map(|&i| weights[i].get(*t).copied().unwrap_or(0.0) * if heads[i].contains(*t) { 2.0 } else { 1.0 })
                .sum();
            if in_labels == 0 {
                score *= 0.5;
            }
            // A topic that gathers more documents is the more useful one.
            score *= (members.len() as f32).sqrt();
            if t.contains(' ') {
                score *= 1.35; // "algebraic geometry" says more than "geometry"
            }
            Some((t.to_string(), score, members))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut chosen_terms: Vec<String> = Vec::new();
    for (term, _, members) in candidates {
        if chosen_terms.len() + out.len() >= MAX_TOPICS {
            break;
        }
        let set: HashSet<usize> = members.iter().copied().collect();
        // Skip a topic that mostly repeats one already chosen, or a word
        // inside a chosen phrase ("geometry" once "algebraic geometry" is in).
        let repeats = taken_docs.iter().any(|other| jaccard(&set, other) >= 0.6);
        let part_of = chosen_terms.iter().any(|c| c.split(' ').any(|w| w == term) || term.split(' ').any(|w| w == c));
        if repeats || part_of {
            continue;
        }
        let name = display_name(&term, surface.get(&term));
        let add: Vec<String> = members.iter().map(|&i| docs[i].id.to_string()).collect();
        chosen_terms.push(term);
        taken_docs.push(set);
        out.push(Suggestion { name, existing: None, docs: add });
    }
    out
}

fn jaccard(a: &HashSet<usize>, b: &HashSet<usize>) -> f32 {
    let inter = a.intersection(b).count() as f32;
    let union = a.union(b).count() as f32;
    if union == 0.0 { 0.0 } else { inter / union }
}

/// A file name read as words: no extension, separators become spaces.
fn clean_file_name(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.chars().map(|c| if c == '_' || c == '-' || c == '.' { ' ' } else { c }).collect()
}

/// The words of `text` worth sorting by, and the pairs of them that sit
/// side by side, each as `(normalised, as written)`.
fn terms(text: &str) -> Vec<(String, String)> {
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
fn singular(w: &str) -> String {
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
fn display_name(term: &str, seen: Option<&HashMap<String, u32>>) -> String {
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
const STOP: &[&str] = &[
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
