//! Rules over the model catalog that the model palette reads: the capability
//! filter, the effort ladder a model accepts, the fuzzy match the search runs,
//! and the short labels a row prints.
//!
//! # Efforts
//!
//! [`ModelInfo::supported_efforts`] of `None` means the catalog said nothing
//! about the model, which is not the same as "no effort works": such a model
//! keeps every level selectable and cycles through the full ladder. Only a
//! catalog that enumerated levels — opencode's `reasoning_options`, the ChatGPT
//! backend's `supported_reasoning_levels`, a providers.toml `efforts` list —
//! narrows the ladder, because an invented "unsupported" list would hide a
//! level that works.
//!
//! The cycle skips the levels a model does not accept: from `low` with
//! `medium` and `xhigh` unsupported the next step is `high`. From the last
//! accepted level it wraps to the first *accepted* one, never to the first
//! rung of the ladder.

use std::collections::HashMap;

use pled_harness_i18n::t;
use pled_harness_types::{
    Effort, ModelFlags, ModelInfo, ModelKind, ModelRoute, PriceKind, Pricing,
};

/// Per-model flags, keyed by `provider/model`.
pub type Flags = HashMap<String, ModelFlags>;

/// Whether `model` is a chat-capable model suitable for sessions, defaults, and subagents.
pub fn is_chat_model(model: &ModelInfo) -> bool {
    model.kind == ModelKind::Chat
}

/// Iterator over chat-capable models in `models`, skipping embeddings and other non-chat kinds.
pub fn chat_models(models: &[ModelInfo]) -> impl Iterator<Item = &ModelInfo> {
    models.iter().filter(|m| is_chat_model(m))
}

/// First chat-capable model in `models`, skipping embeddings and other non-chat kinds.
pub fn first_chat_model(models: &[ModelInfo]) -> Option<&ModelInfo> {
    chat_models(models).next()
}

/// First chat-capable model in `models` matching `predicate`.
pub fn first_chat_model_matching(
    models: &[ModelInfo],
    mut predicate: impl FnMut(&ModelInfo) -> bool,
) -> Option<&ModelInfo> {
    chat_models(models).find(|m| predicate(m))
}

/// Choose a default/initial session route from `models`, skipping non-chat models.
///
/// Precedence:
/// 1. `configured_default` when it matches `matches_provider` and is not known to be non-chat.
/// 2. First chat model in `models` matching `matches_provider`.
/// 3. `configured_default` (any provider) when not known to be non-chat.
/// 4. First chat model in `models`.
pub fn pick_default_chat_route(
    models: &[ModelInfo],
    configured_default: Option<&ModelRoute>,
    mut matches_provider: impl FnMut(&str) -> bool,
) -> Option<ModelRoute> {
    let default_is_chat = |route: &ModelRoute| {
        models
            .iter()
            .find(|m| &m.route == route)
            .is_none_or(is_chat_model)
    };
    if let Some(route) = configured_default
        && matches_provider(&route.provider)
        && default_is_chat(route)
    {
        return Some(route.clone());
    }
    if let Some(info) = first_chat_model_matching(models, |m| matches_provider(&m.route.provider)) {
        return Some(info.route.clone());
    }
    if let Some(route) = configured_default
        && default_is_chat(route)
    {
        return Some(route.clone());
    }
    first_chat_model(models).map(|m| m.route.clone())
}

/// Shown wherever the catalog carries no value: an unknown price is never
/// rendered as a number, and an unknown window is never guessed.
const UNKNOWN: &str = "—";

/// The capability filter. `All` keeps every model; the others keep the ones
/// whose catalog entry claims the capability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Capability {
    #[default]
    All,
    Reasoning,
    Vision,
}

impl Capability {
    pub const ALL: [Capability; 3] = [Capability::All, Capability::Reasoning, Capability::Vision];

    pub fn label(self) -> &'static str {
        match self {
            Capability::All => "all",
            Capability::Reasoning => "reasoning",
            Capability::Vision => "vision",
        }
    }

    /// The next filter, wrapping at the end.
    pub fn next(self) -> Capability {
        let idx = Capability::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Capability::ALL[(idx + 1) % Capability::ALL.len()]
    }

    pub fn keeps(self, model: &ModelInfo) -> bool {
        match self {
            Capability::All => true,
            Capability::Reasoning => model.supports_reasoning,
            Capability::Vision => model.supports_vision,
        }
    }
}

/// The kind tabs: `all`, then every [`ModelKind`].
pub const KIND_TABS: [Option<ModelKind>; 9] = [
    None,
    Some(ModelKind::Chat),
    Some(ModelKind::Image),
    Some(ModelKind::Tts),
    Some(ModelKind::Stt),
    Some(ModelKind::Embedding),
    Some(ModelKind::Rerank),
    Some(ModelKind::Video),
    Some(ModelKind::Other),
];

/// The tab `delta` steps from `current`, wrapping.
pub fn step_kind(current: Option<ModelKind>, delta: isize) -> Option<ModelKind> {
    let len = KIND_TABS.len() as isize;
    let at = KIND_TABS
        .iter()
        .position(|tab| *tab == current)
        .unwrap_or(0) as isize;
    KIND_TABS[(at + delta).rem_euclid(len) as usize]
}

pub fn kind_label(kind: Option<ModelKind>) -> &'static str {
    kind.map_or("all", ModelKind::as_str)
}

/// Whether `effort` may be selected on `model`. `None` in the catalog is
/// "unknown", never "nothing works": every level stays selectable.
pub fn is_effort_available(model: &ModelInfo, effort: Effort) -> bool {
    model
        .supported_efforts
        .as_ref()
        .is_none_or(|list| list.contains(&effort))
}

/// The levels `model` accepts, in ladder order.
pub fn accepted_efforts(model: &ModelInfo) -> Vec<Effort> {
    Effort::ALL
        .into_iter()
        .filter(|effort| is_effort_available(model, *effort))
        .collect()
}

/// The level above `current` in the ladder that `model` accepts, skipping
/// unsupported rungs and wrapping to the first *accepted* one. `None` only
/// when the model accepts nothing at all.
pub fn next_effort(model: &ModelInfo, current: Effort) -> Option<Effort> {
    step_effort(model, current, 1)
}

/// The level below `current`; see [`next_effort`].
pub fn prev_effort(model: &ModelInfo, current: Effort) -> Option<Effort> {
    step_effort(model, current, -1)
}

/// One rung along the ladder in `step` direction, taken only if the model
/// accepts it. The walk is bounded by the ladder, not by the data, so a model
/// that accepts nothing terminates on the first lap instead of spinning.
fn step_effort(model: &ModelInfo, current: Effort, step: isize) -> Option<Effort> {
    let len = Effort::ALL.len() as isize;
    let start = Effort::ALL.iter().position(|e| *e == current)? as isize;
    let mut idx = (start + step).rem_euclid(len);
    for _ in 0..len {
        if is_effort_available(model, Effort::ALL[idx as usize]) {
            return Some(Effort::ALL[idx as usize]);
        }
        idx = (idx + step).rem_euclid(len);
    }
    None
}

/// The level to show for `model` when the user arrives with `current`:
/// `current` itself when the model accepts it, else the nearest accepted level
/// below it, else the lowest accepted one — the same chain the client's
/// post-switch downgrade uses. `None` only when the model accepts nothing.
pub fn snap_effort(model: &ModelInfo, current: Effort) -> Option<Effort> {
    if is_effort_available(model, current) {
        return Some(current);
    }
    let start = Effort::ALL.iter().position(|e| *e == current)?;
    Effort::ALL[..start]
        .iter()
        .rev()
        .copied()
        .find(|effort| is_effort_available(model, *effort))
        .or_else(|| {
            Effort::ALL
                .iter()
                .copied()
                .find(|effort| is_effort_available(model, *effort))
        })
}

/// Where a query landed in a text: the score (higher is better) and the matched
/// positions as **char** indices into `text.chars()`, ascending and deduplicated.
/// Callers that render highlights convert them to whatever their text API wants
/// (UTF-8 bytes for GPUI, columns for a terminal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub chars: Vec<usize>,
}

/// [`fuzzy_match`] without the positions.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    fuzzy_match(query, text).map(|m| m.score)
}

/// Case-insensitive match of `query` (its whitespace ignored) against `text`.
/// `None` when a query character is missing.
///
/// A whole substring wins over any scattered match (word starts preferred,
/// then the earliest); otherwise the best-scoring subsequence alignment is
/// found, not the leftmost one. Consecutive runs and word starts earn, gaps
/// cost (at most 3 each), so a long text never drowns a good match.
pub fn fuzzy_match(query: &str, text: &str) -> Option<FuzzyMatch> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            chars: Vec::new(),
        });
    }
    // Lowercasing can expand one char into several; `src` maps back to the original index.
    let mut lowered: Vec<char> = Vec::new();
    let mut src: Vec<usize> = Vec::new();
    for (index, ch) in text.chars().enumerate() {
        for lower in ch.to_lowercase() {
            lowered.push(lower);
            src.push(index);
        }
    }
    let positions =
        substring_positions(&query, &lowered).or_else(|| best_alignment(&query, &lowered))?;
    let score = alignment_score(&positions, &lowered);
    let mut chars: Vec<usize> = positions.iter().map(|&p| src[p]).collect();
    chars.dedup();
    Some(FuzzyMatch { score, chars })
}

/// Score of one alignment: `1` per char, `+5` when adjacent to the previous
/// match, `+3` at a word start, minus the gap to the previous match (max 3).
fn alignment_score(positions: &[usize], text: &[char]) -> i32 {
    let mut score = 0;
    let mut prev: Option<usize> = None;
    for &pos in positions {
        score += step_score(prev, pos, text);
        prev = Some(pos);
    }
    score
}

fn step_score(prev: Option<usize>, pos: usize, text: &[char]) -> i32 {
    let mut score = 1;
    if prev.is_some_and(|p| p + 1 == pos) {
        score += 5;
    }
    if pos == 0 || !text[pos - 1].is_alphanumeric() {
        score += 3;
    }
    let gap = pos - prev.map_or(0, |p| p + 1);
    score - gap.min(3) as i32
}

/// The contiguous occurrence of `query` to highlight: word starts first, then
/// the higher score, then the earliest.
fn substring_positions(query: &[char], text: &[char]) -> Option<Vec<usize>> {
    let mut best: Option<(bool, i32, Vec<usize>)> = None;
    for start in 0..=text.len().checked_sub(query.len())? {
        if text[start..start + query.len()] != *query {
            continue;
        }
        let positions: Vec<usize> = (start..start + query.len()).collect();
        let word_start = start == 0 || !text[start - 1].is_alphanumeric();
        let score = alignment_score(&positions, text);
        // Strict `>`: on a full tie the earlier occurrence stays.
        if best
            .as_ref()
            .is_none_or(|(w, s, _)| (word_start, score) > (*w, *s))
        {
            best = Some((word_start, score, positions));
        }
    }
    best.map(|(_, _, positions)| positions)
}

/// Highest-scoring subsequence alignment, O(query x text): a gap of three or
/// more costs the same flat 3, so only the previous three text positions are
/// scored one by one and everything further back is a running prefix maximum.
fn best_alignment(query: &[char], text: &[char]) -> Option<Vec<usize>> {
    const NONE: i32 = i32::MIN;
    let n = text.len();
    // `best[i][j]`: top score with query[i] matched at text[j]; `from[i][j]`: where query[i-1] was.
    let mut best = vec![vec![NONE; n]; query.len()];
    let mut from = vec![vec![usize::MAX; n]; query.len()];
    for (i, &qc) in query.iter().enumerate() {
        // (score, position) of the best alignment of query[..i] ending at or before `j - 4`.
        let mut far: Option<(i32, usize)> = None;
        for j in 0..n {
            if j >= 4
                && i > 0
                && best[i - 1][j - 4] != NONE
                && far.is_none_or(|(s, _)| best[i - 1][j - 4] > s)
            {
                far = Some((best[i - 1][j - 4], j - 4));
            }
            if text[j] != qc {
                continue;
            }
            if i == 0 {
                best[0][j] = step_score(None, j, text);
                continue;
            }
            let mut top: Option<(i32, usize)> =
                far.map(|(s, k)| (s + step_score(Some(k), j, text), k));
            let near = j.saturating_sub(3);
            for (k, &prev) in best[i - 1].iter().enumerate().take(j).skip(near) {
                if prev == NONE {
                    continue;
                }
                let total = prev + step_score(Some(k), j, text);
                if top.is_none_or(|(s, _)| total > s) {
                    top = Some((total, k));
                }
            }
            if let Some((total, k)) = top {
                best[i][j] = total;
                from[i][j] = k;
            }
        }
    }
    let last = query.len() - 1;
    let (mut pos, _) = (0..n)
        .filter(|&j| best[last][j] != NONE)
        .map(|j| (j, best[last][j]))
        .reduce(|a, b| if b.1 > a.1 { b } else { a })?;
    let mut positions = vec![pos];
    for i in (1..query.len()).rev() {
        pos = from[i][pos];
        positions.push(pos);
    }
    positions.reverse();
    Some(positions)
}

/// `200k` for a known window, `1M` from a million up, [`UNKNOWN`] when the
/// catalog said nothing.
pub fn ctx_label(window: Option<u32>) -> String {
    match window {
        Some(tokens) if tokens >= 1_000_000 => format!("{}M", (tokens + 500_000) / 1_000_000),
        Some(tokens) if tokens >= 1000 => format!("{}k", tokens / 1000),
        Some(tokens) => tokens.to_string(),
        None => UNKNOWN.to_string(),
    }
}

/// `$3/15` per million input/output tokens (the row's column), `free` when
/// both are zero, [`UNKNOWN`] when the catalog carries no price at all.
pub fn price_label(pricing: Option<Pricing>) -> String {
    price_with(pricing, "/", "")
}

/// `$3 / $15 per M`, the detail line's spelling of [`price_label`]. A model
/// that prices by prompt length gets each step after it:
/// `$2 / $10 per M → $4 / $15 above 272k`. The step's rates apply to the whole
/// request, which is why the size is the prompt's, not a split point.
pub fn price_detail(pricing: Option<Pricing>) -> String {
    let mut text = price_with(pricing, " / $", " per M");
    if let Some(pricing) = pricing.filter(|p| p.input_per_m > 0.0 || p.output_per_m > 0.0) {
        for step in pricing.steps.as_slice() {
            text.push(' ');
            text.push_str(&t!(
                "app-price-step",
                prices = format!("${} / ${}", usd(step.input_per_m), usd(step.output_per_m)),
                size = ctx_label(Some(step.above_input_tokens)),
            ));
        }
    }
    text
}

/// [`price_label`] of `model`'s price. A plan's reference price
/// ([`PriceKind::PlanReference`]) gets a leading `~`: it is the model's API
/// price, not what the plan's user pays.
pub fn model_price_label(model: &ModelInfo) -> String {
    plan_marked(model, price_label(model.pricing))
}

/// [`price_detail`] of `model`'s price, marked like [`model_price_label`].
pub fn model_price_detail(model: &ModelInfo) -> String {
    plan_marked(model, price_detail(model.pricing))
}

fn plan_marked(model: &ModelInfo, text: String) -> String {
    if model.pricing.is_some() && model.price_kind == PriceKind::PlanReference {
        format!("~{text}")
    } else {
        text
    }
}

fn price_with(pricing: Option<Pricing>, sep: &str, suffix: &str) -> String {
    let Some(pricing) = pricing else {
        return UNKNOWN.to_string();
    };
    if pricing.input_per_m == 0.0 && pricing.output_per_m == 0.0 {
        return "free".to_string();
    }
    format!(
        "${}{sep}{}{suffix}",
        usd(pricing.input_per_m),
        usd(pricing.output_per_m)
    )
}

/// Cents only where they matter: `0.25`, `1.5`, `3`, `15` (no `$`).
fn usd(amount: f64) -> String {
    if amount >= 10.0 {
        return format!("{amount:.0}");
    }
    let cents = format!("{amount:.2}");
    cents
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

/// `~93t/s`: the reference catalog's output speed (an estimate, hence the
/// tilde); one decimal below 10. Empty when it carries none.
pub fn speed_label(model: &ModelInfo) -> String {
    match model
        .tokens_per_sec
        .filter(|tps| tps.is_finite() && *tps > 0.0)
    {
        Some(tps) if tps >= 10.0 => format!("~{:.0}t/s", tps.round()),
        Some(tps) => format!("~{tps:.1}t/s"),
        None => String::new(),
    }
}

/// `✦ 58`: the reference catalog's intelligence score, rounded (`iq 58`
/// under `ascii_only`). Empty when it rates none.
pub fn intelligence_label(model: &ModelInfo, ascii: bool) -> String {
    match model.intelligence.filter(|score| score.is_finite()) {
        Some(score) => {
            let mark = if ascii { "iq" } else { "✦" };
            format!("{mark} {:.0}", score.round())
        }
        None => String::new(),
    }
}

/// The thinking levels the strip offers for `model`: none for a model
/// without reasoning control, else the levels it accepts.
pub fn strip_efforts(model: &ModelInfo) -> Vec<Effort> {
    if model.supports_reasoning {
        accepted_efforts(model)
    } else {
        Vec::new()
    }
}

/// A level's strip label: glyph and short name (`◑ med`), name only under
/// `ascii_only`.
pub fn effort_chip(effort: Effort, ascii: bool) -> &'static str {
    match (effort, ascii) {
        (Effort::Low, false) => "◔ low",
        (Effort::Medium, false) => "◑ med",
        (Effort::High, false) => "◒ high",
        (Effort::XHigh, false) => "◕ xhigh",
        (Effort::Max, false) => "◉ max",
        (Effort::Low, true) => "low",
        (Effort::Medium, true) => "med",
        (Effort::High, true) => "high",
        (Effort::XHigh, true) => "xhigh",
        (Effort::Max, true) => "max",
    }
}

/// The model's window is smaller than the context the session already
/// holds: it stays listed (and pickable), marked `context > N`. An unknown
/// window never overflows.
pub fn overflows(model: &ModelInfo, context_tokens: u32) -> bool {
    model
        .context_window
        .is_some_and(|window| context_tokens > window)
}

#[cfg(test)]
#[path = "model_catalog_tests.rs"]
mod model_catalog_tests;
