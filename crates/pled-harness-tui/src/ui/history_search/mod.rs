//! The `ctrl+r` history search: a fuzzy list over the prompt history
//! (`InputState::history`, `!cmd` entries included), drawn in the Shift Shift
//! search's box (spec §3 look). Enter puts the entry into the prompt.
//!
//! [`HistorySearch`] lives in `Overlay::HistorySearch`. The candidates are
//! taken once on open — the history cannot change while the overlay owns the
//! keyboard — and each holds an index into the history plus a one-line
//! label capped at [`LABEL_MAX_CHARS`]. Matching runs only when the query
//! changes; a frame paints the stored hits; nothing arms a timer.

mod draw;

#[cfg(test)]
#[path = "history_search_tests.rs"]
mod history_search_tests;

use std::cmp::Reverse;
use std::collections::VecDeque;

use nucleo_matcher::pattern::{Atom, CaseMatching, Normalization};
use nucleo_matcher::{Config, Matcher, Utf32Str};

pub use draw::draw;

/// Label characters kept per entry — what the matcher and the row see.
const LABEL_MAX_CHARS: usize = 300;
/// Hits kept after ranking; the counts stay true.
const HITS_CAP: usize = 200;
/// Chars the query holds — same cap as the other filter lines.
const QUERY_MAX_CHARS: usize = crate::paste::FILTER_MAX_CHARS;

/// What an entry is: a prompt, or a `!` shell command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Prompt,
    Bash,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Prompt, Kind::Bash];

    fn index(self) -> usize {
        match self {
            Self::Prompt => 0,
            Self::Bash => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Bash => "bash",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Self::Prompt => "prompts",
            Self::Bash => "bash",
        }
    }

    pub fn localized_name(self) -> String {
        match self {
            Self::Prompt => pled_harness_i18n::t!("tui-history-kind-prompt"),
            Self::Bash => "bash".to_string(),
        }
    }

    pub fn localized_plural(self) -> String {
        match self {
            Self::Prompt => pled_harness_i18n::t!("tui-history-kind-prompts"),
            Self::Bash => "bash".to_string(),
        }
    }
}

/// One history entry as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryHit {
    /// Index into `InputState::history`.
    pub index: usize,
    pub kind: Kind,
    /// The text on one line, without a bash entry's `!`.
    pub label: String,
    /// Logical lines of the full entry.
    pub lines: usize,
    /// Grapheme indices of `label` the query matched.
    pub highlights: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistorySearch {
    query: String,
    kind: Option<Kind>,
    /// Index into the kind-filtered list.
    selected: usize,
    scroll: usize,
    /// Every entry, newest first.
    candidates: Vec<HistoryHit>,
    hits: Vec<HistoryHit>,
    counts: [usize; Kind::ALL.len()],
    /// The key that opens it, for the title's right side.
    key: Option<String>,
}

impl HistorySearch {
    pub fn open(history: &VecDeque<String>, key: Option<String>) -> Self {
        let candidates = history
            .iter()
            .enumerate()
            .rev()
            .map(|(index, text)| candidate(index, text))
            .collect();
        let mut search = Self {
            query: String::new(),
            kind: None,
            selected: 0,
            scroll: 0,
            candidates,
            hits: Vec::new(),
            counts: [0; Kind::ALL.len()],
            key,
        };
        search.refresh();
        search
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    pub fn count(&self, kind: Kind) -> usize {
        self.counts[kind.index()]
    }

    /// Matches in the active kind, or all.
    pub fn total(&self) -> usize {
        match self.kind {
            Some(k) => self.count(k),
            None => self.counts.iter().sum(),
        }
    }

    /// Whether there is any history at all (the empty-state wording).
    pub fn has_history(&self) -> bool {
        !self.candidates.is_empty()
    }

    pub fn visible(&self) -> impl Iterator<Item = &HistoryHit> {
        let kind = self.kind;
        self.hits
            .iter()
            .filter(move |h| kind.is_none_or(|k| h.kind == k))
    }

    pub fn visible_len(&self) -> usize {
        self.visible().count()
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn selected_hit(&self) -> Option<&HistoryHit> {
        self.visible().nth(self.selected)
    }

    pub fn push_str(&mut self, text: &str) {
        let room = QUERY_MAX_CHARS.saturating_sub(self.query.chars().count());
        let before = self.query.len();
        self.query.extend(text.chars().take(room));
        if self.query.len() != before {
            self.refresh();
        }
    }

    pub fn pop(&mut self) {
        if self.query.pop().is_some() {
            self.refresh();
        }
    }

    pub fn clear(&mut self) {
        if !self.query.is_empty() {
            self.query.clear();
            self.refresh();
        }
    }

    /// Move the selection by `delta` rows, clamped; the window of `rows`
    /// follows it.
    pub fn move_by(&mut self, delta: isize, rows: usize) {
        let len = self.visible_len();
        if len == 0 {
            return;
        }
        let last = len as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
        let rows = rows.max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }

    /// Tab / shift+Tab: `all` → prompts → bash → `all`, skipping empty kinds.
    pub fn cycle_kind(&mut self, dir: isize) {
        let mut ring: Vec<Option<Kind>> = vec![None];
        ring.extend(
            Kind::ALL
                .into_iter()
                .filter(|k| self.count(*k) > 0 || self.kind == Some(*k))
                .map(Some),
        );
        let at = ring.iter().position(|k| *k == self.kind).unwrap_or(0) as isize;
        let next = (at + dir).rem_euclid(ring.len() as isize) as usize;
        self.kind = ring[next];
        self.selected = 0;
        self.scroll = 0;
    }

    /// Re-rank for the query: newest first when empty, else score
    /// descending with recency breaking ties (the sort is stable). At most
    /// [`HITS_CAP`] hits per kind are kept; the counts stay true.
    fn refresh(&mut self) {
        let mut scorer = Scorer::new(&self.query);
        let ordered: Vec<&HistoryHit> = if scorer.words.is_empty() {
            self.candidates.iter().collect()
        } else {
            let mut scored: Vec<(u32, &HistoryHit)> = self
                .candidates
                .iter()
                .filter_map(|hit| Some((scorer.score(&hit.label)?, hit)))
                .collect();
            scored.sort_by_key(|(score, _)| Reverse(*score));
            scored.into_iter().map(|(_, hit)| hit).collect()
        };
        let mut counts = [0; Kind::ALL.len()];
        let mut hits = Vec::new();
        for hit in ordered {
            let slot = &mut counts[hit.kind.index()];
            *slot += 1;
            if *slot <= HITS_CAP {
                let mut hit = hit.clone();
                hit.highlights = scorer.highlights(&hit.label);
                hits.push(hit);
            }
        }
        self.hits = hits;
        self.counts = counts;
        self.selected = 0;
        self.scroll = 0;
    }
}

fn candidate(index: usize, text: &str) -> HistoryHit {
    let (kind, body) = match text.strip_prefix('!') {
        Some(cmd) => (Kind::Bash, cmd.trim_start()),
        None => (Kind::Prompt, text),
    };
    let label = body
        .chars()
        .take(LABEL_MAX_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    HistoryHit {
        index,
        kind,
        label,
        lines: text.lines().count().max(1),
        highlights: Vec::new(),
    }
}

/// The query's words with the matcher and its scratch (~135 KB), built per
/// query change and dropped with it. Every word must match the label (fuzzy,
/// or the `^`/`'`/`!`/`$` syntax).
struct Scorer {
    words: Vec<Atom>,
    matcher: Matcher,
    buf: Vec<char>,
    indices: Vec<u32>,
}

impl Scorer {
    fn new(query: &str) -> Self {
        Self {
            words: query
                .split_whitespace()
                .map(|w| Atom::parse(w, CaseMatching::Smart, Normalization::Smart))
                .collect(),
            matcher: Matcher::new(Config::DEFAULT),
            buf: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn score(&mut self, label: &str) -> Option<u32> {
        let mut total = 0u32;
        for word in &self.words {
            let hay = Utf32Str::new(label, &mut self.buf);
            total += u32::from(word.score(hay, &mut self.matcher)?);
        }
        Some(total)
    }

    /// Grapheme indices of `label` the words matched.
    fn highlights(&mut self, label: &str) -> Vec<usize> {
        self.indices.clear();
        for word in &self.words {
            let hay = Utf32Str::new(label, &mut self.buf);
            word.indices(hay, &mut self.matcher, &mut self.indices);
        }
        self.indices.sort_unstable();
        self.indices.dedup();
        self.indices.iter().map(|&i| i as usize).collect()
    }
}
