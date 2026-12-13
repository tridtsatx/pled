//! Scoring with `nucleo-matcher`, word by word: each query word scores
//! against the label (minus its `skip` prefix) and, separately, against the
//! category's own name, and the better of the two counts — so `theme` lists
//! the themes, while no word matches partly in the label and partly in the
//! category name. Highlights come only from the label.
//!
//! The project file index (`file_index`, up to 50k paths) is scored straight
//! from its paths: only the [`PER_CATEGORY_CAP`] best become [`Hit`]s.

use std::cmp::Reverse;

use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use unicode_segmentation::UnicodeSegmentation;

use super::{Category, Hit, Recents, Target};
use crate::file_index::FileIndex;

/// Hits kept per category. The chip counts stay true; the list is what a
/// person scrolls, and nobody scrolls past fifty of one kind.
pub(super) const PER_CATEGORY_CAP: usize = 50;

pub(super) type Counts = [usize; Category::ALL.len()];

/// One query word, matched two ways.
struct Word {
    /// Fuzzy (or the `^`/`'`/`!`/`$` syntax) against the label.
    label: Atom,
    /// The whole word against each category's name, singular or plural, by
    /// [`Category::index`]: `theme` and `themes` name the themes, `them`
    /// names nothing. Scored once per query, not once per candidate.
    named: [Option<u16>; Category::ALL.len()],
}

/// The matcher with its scratch buffers. ~135 KB, built per query change and
/// dropped with it, so an open-but-idle search holds none of it.
struct Scorer {
    words: Vec<Word>,
    matcher: Matcher,
    buf: Vec<char>,
    hay: String,
}

impl Scorer {
    fn new(query: &str) -> Self {
        let mut matcher = Matcher::new(Config::DEFAULT);
        let mut buf = Vec::new();
        let words = query
            .split_whitespace()
            .map(|word| {
                let category = Atom::new(
                    word,
                    CaseMatching::Ignore,
                    Normalization::Smart,
                    AtomKind::Exact,
                    false,
                );
                let named = Category::ALL.map(|c| {
                    [
                        c.name().to_string(),
                        c.plural().to_string(),
                        c.localized_name(),
                        c.localized_plural(),
                    ]
                    .into_iter()
                    .filter_map(|name| category.score(Utf32Str::new(&name, &mut buf), &mut matcher))
                    .max()
                });
                Word {
                    label: Atom::parse(word, CaseMatching::Smart, Normalization::Smart),
                    named,
                }
            })
            .collect();
        Self {
            words,
            matcher,
            buf,
            hay: String::new(),
        }
    }

    /// The hit's score, or `None` when a word matches neither its label nor
    /// its category. With `indices`, the label positions every word matched
    /// there (haystack graphemes, before the `skip` shift) are appended.
    fn score(&mut self, hit: &Hit, indices: Option<&mut Vec<u32>>) -> Option<u32> {
        let mut hay = std::mem::take(&mut self.hay);
        hay.clear();
        hay.extend(hit.label.graphemes(true).skip(hit.skip));
        let score = self.score_text(&hay, hit.target.category(), indices);
        self.hay = hay;
        score
    }

    /// [`Self::score`] for a label with nothing to skip.
    fn score_text(
        &mut self,
        label: &str,
        category: Category,
        mut indices: Option<&mut Vec<u32>>,
    ) -> Option<u32> {
        let mut total = 0;
        for word in &self.words {
            let hay = Utf32Str::new(label, &mut self.buf);
            let matched = match indices.as_deref_mut() {
                Some(out) => {
                    let kept = out.len();
                    let score = word.label.indices(hay, &mut self.matcher, out);
                    // A word the label does not match leaves no positions.
                    if score.is_none() {
                        out.truncate(kept);
                    }
                    score
                }
                None => word.label.score(hay, &mut self.matcher),
            };
            total += u32::from(matched.max(word.named[category.index()])?);
        }
        Some(total)
    }
}

/// Rank `candidates` and the paths of `files` for `query`: score
/// descending, then category order, then source order (the sort is
/// stable). Only the hits kept are cloned or built.
pub(super) fn rank(
    query: &str,
    candidates: &[Hit],
    files: Option<&FileIndex>,
) -> (Vec<Hit>, Counts) {
    let mut scorer = Scorer::new(query);
    // ponytail: each query change scores the whole index on the UI thread
    // (linear in its size, up to `file_index::MAX_ENTRIES`); narrowing the
    // previous query's matches when the query only grew is the upgrade if a
    // large tree makes typing lag.
    let (indexed, indexed_total) = match files {
        Some(index) => {
            let (top, total) = index.top(PER_CATEGORY_CAP, |path| {
                scorer.score_text(path, Category::File, None)
            });
            let top: Vec<(u32, Hit)> = top
                .into_iter()
                .map(|(score, path)| (score, super::sources::file_hit(path.to_string())))
                .collect();
            (top, total)
        }
        None => (Vec::new(), 0),
    };
    let mut scored: Vec<(u32, &Hit)> = candidates
        .iter()
        .filter_map(|hit| Some((scorer.score(hit, None)?, hit)))
        .chain(indexed.iter().map(|(score, hit)| (*score, hit)))
        .collect();
    scored.sort_by_key(|(score, hit)| (Reverse(*score), hit.target.category().index()));

    let mut counts: Counts = [0; Category::ALL.len()];
    let mut hits = Vec::with_capacity(scored.len().min(PER_CATEGORY_CAP * counts.len()));
    let mut indices = Vec::new();
    for (_, hit) in scored {
        let slot = &mut counts[hit.target.category().index()];
        *slot += 1;
        if *slot > PER_CATEGORY_CAP {
            continue;
        }
        indices.clear();
        scorer.score(hit, Some(&mut indices));
        let mut hit = hit.clone();
        hit.highlights = label_highlights(&hit, &mut indices);
        hits.push(hit);
    }
    // The index's matches past its best few never became hits; the chip
    // count stays the true one.
    counts[Category::File.index()] += indexed_total - indexed.len();
    (hits, counts)
}

/// The empty-query list: recents (most recent first) that still resolve,
/// then the hub sections not already shown (spec §3).
pub(super) fn empty(
    candidates: &[Hit],
    recents: &Recents,
    files: Option<&FileIndex>,
) -> (Vec<Hit>, Counts) {
    let mut hits: Vec<Hit> = recents
        .iter()
        .filter_map(|target| {
            candidates
                .iter()
                .find(|c| &c.target == target)
                .cloned()
                .or_else(|| match target {
                    // A path of the index is no candidate of its own.
                    Target::File(path) if files.is_some_and(|f| f.contains(path)) => {
                        Some(super::sources::file_hit(path.clone()))
                    }
                    _ => None,
                })
        })
        .collect();
    let hub: Vec<Hit> = candidates
        .iter()
        .filter(|c| c.target.category() == Category::Menu && !hits.contains(c))
        .cloned()
        .collect();
    hits.extend(hub);
    let mut counts: Counts = [0; Category::ALL.len()];
    for hit in &hits {
        counts[hit.target.category().index()] += 1;
    }
    (hits, counts)
}

/// Matcher indices (graphemes of the label after `skip`) mapped back onto
/// the label.
fn label_highlights(hit: &Hit, indices: &mut [u32]) -> Vec<usize> {
    indices.sort_unstable();
    let mut out: Vec<usize> = indices.iter().map(|&i| i as usize + hit.skip).collect();
    out.dedup();
    out
}
