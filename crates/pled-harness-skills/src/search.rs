//! `skill_search`: BM25 over each skill's name, description and headings.
//!
//! In memory and per call: the corpus is the registry's skills (hundreds at
//! most), tokenised on the fly, so there is no index to size, invalidate or
//! free. No embeddings.

use std::collections::{BTreeSet, HashMap};

use crate::{Skill, SkillRegistry};

/// Hits one search may return.
pub const SEARCH_MAX_LIMIT: usize = 10;
/// Query terms used; the rest of a long query is ignored.
const QUERY_MAX_TERMS: usize = 16;

const K1: f64 = 1.2;
const B: f64 = 0.75;
/// A name match outweighs a heading match, which outweighs a description one.
const NAME_WEIGHT: f64 = 3.0;
const HEADING_WEIGHT: f64 = 1.5;
const DESCRIPTION_WEIGHT: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SkillHit {
    pub name: String,
    pub description: String,
    /// Which query terms matched where, e.g. `name: git; description: commit`.
    pub why: String,
    pub score: f64,
}

/// Lowercase alphanumeric words of `text` with a light stem, so `reviews` and
/// `reviewing` meet `review`. Words under two characters are dropped.
pub(crate) fn terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| stem(&w.to_lowercase()))
        .collect()
}

fn stem(word: &str) -> String {
    let n = word.chars().count();
    for suffix in ["ing", "ed", "es", "s"] {
        let min = match suffix {
            "ing" => 6,
            "ed" | "es" => 5,
            _ => 4,
        };
        if n >= min && word.ends_with(suffix) && !word.ends_with("ss") {
            let mut stem = &word[..word.len() - suffix.len()];
            // `debugging` -> `debug`, but `pressing` -> `press`.
            if matches!(suffix, "ing" | "ed")
                && let [.., a, b] = stem.as_bytes()
                && a == b
                && !matches!(b, b'l' | b's' | b'z')
            {
                stem = &stem[..stem.len() - 1];
            }
            return stem.to_owned();
        }
    }
    word.to_owned()
}

struct Doc<'a> {
    skill: &'a Skill,
    /// Weighted term frequencies.
    tf: HashMap<String, f64>,
    len: f64,
    name: BTreeSet<String>,
    heading: BTreeSet<String>,
    description: BTreeSet<String>,
}

fn doc(skill: &Skill) -> Doc<'_> {
    let mut tf: HashMap<String, f64> = HashMap::new();
    let mut len = 0.0;
    let mut field = |text: &str, weight: f64| {
        let words = terms(text);
        let mut set = BTreeSet::new();
        for w in words {
            *tf.entry(w.clone()).or_default() += weight;
            len += weight;
            set.insert(w);
        }
        set
    };
    let name = field(&skill.name, NAME_WEIGHT);
    let description = field(&skill.description, DESCRIPTION_WEIGHT);
    let heading = field(&skill.headings.join(" "), HEADING_WEIGHT);
    Doc {
        skill,
        tf,
        len,
        name,
        heading,
        description,
    }
}

impl SkillRegistry {
    /// The best `limit` skills for `query`, best first, ties by name. Skills
    /// sharing no term with the query are never returned.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SkillHit> {
        let mut query_terms = terms(query);
        query_terms.sort();
        query_terms.dedup();
        query_terms.truncate(QUERY_MAX_TERMS);
        if query_terms.is_empty() || self.skills().is_empty() {
            return Vec::new();
        }
        let docs: Vec<Doc<'_>> = self.skills().iter().map(doc).collect();
        let n = docs.len() as f64;
        let avg_len = (docs.iter().map(|d| d.len).sum::<f64>() / n).max(1.0);

        let mut hits: Vec<SkillHit> = Vec::new();
        for d in &docs {
            let mut score = 0.0;
            for term in &query_terms {
                let Some(tf) = d.tf.get(term) else { continue };
                let df = docs.iter().filter(|o| o.tf.contains_key(term)).count() as f64;
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                score += idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * d.len / avg_len));
            }
            if score > 0.0 {
                hits.push(SkillHit {
                    name: d.skill.name.clone(),
                    description: d.skill.description.clone(),
                    why: why(d, &query_terms),
                    score,
                });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.name.cmp(&b.name))
        });
        hits.truncate(limit.clamp(1, SEARCH_MAX_LIMIT));
        hits
    }
}

fn why(d: &Doc<'_>, query: &[String]) -> String {
    let mut parts = Vec::new();
    for (label, set) in [
        ("name", &d.name),
        ("description", &d.description),
        ("section", &d.heading),
    ] {
        let hit: Vec<&str> = query
            .iter()
            .filter(|t| set.contains(*t))
            .map(String::as_str)
            .collect();
        if !hit.is_empty() {
            parts.push(format!("{label}: {}", hit.join(", ")));
        }
    }
    parts.join("; ")
}
