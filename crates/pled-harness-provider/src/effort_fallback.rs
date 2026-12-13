//! A reasoning level the endpoint rejects, stepped down once.
//!
//! Most catalogs never say which effort values a model takes, so the picker
//! offers the whole ladder and the request carries the level the user chose. A
//! gateway that does not take it answers 400 naming the parameter and the value
//! (OpenAI: "Unsupported value: 'reasoning_effort' does not support 'max' with
//! this model. Supported values are: 'low', 'medium', and 'high'."). The adapter
//! then retries once a rung lower — the highest level the error lists as
//! supported, else the next one down — and remembers the level that worked, so
//! later requests to that model go out at it straight away.

use std::collections::HashMap;
use std::sync::Mutex;

use pled_harness_types::Effort;

use crate::ProviderError;

#[cfg(test)]
#[path = "effort_fallback_tests.rs"]
mod effort_fallback_tests;

/// Models remembered per provider; the map is cleared when a new one overflows.
const CEILINGS_CAP: usize = 64;

/// Phrases after which an error lists the values it accepts.
const SUPPORTED_MARKERS: &[&str] = &[
    "supported values",
    "allowed values",
    "valid values",
    "one of",
    "must be",
];

/// Lower-cased words of `text`; `_` and `-` stay inside a word, so
/// `reasoning_effort` and `max_tokens` never read as the level `max`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| !w.is_empty())
}

/// The level to retry with when `err` rejects the effort value `sent` that
/// `effort` went out as; `None` when `err` is about something else or there is
/// no lower level.
pub(crate) fn step_down(err: &ProviderError, sent: &str, effort: Effort) -> Option<Effort> {
    let ProviderError::Http {
        status: 400,
        message,
    } = err
    else {
        return None;
    };
    let lower = message.to_ascii_lowercase();
    let sent = sent.to_ascii_lowercase();
    if !lower.contains("effort") || !words(&lower).any(|w| w == sent) {
        return None;
    }
    let listed = SUPPORTED_MARKERS
        .iter()
        .filter_map(|m| lower.find(m).map(|at| at + m.len()))
        .min()
        .and_then(|from| {
            words(&lower[from..])
                .filter_map(Effort::parse)
                .filter(|e| *e < effort)
                .max()
        });
    listed.or_else(|| Effort::ALL.into_iter().take_while(|e| *e < effort).last())
}

/// The whole ladder `err` says the endpoint accepts, when it rejects the effort
/// value `sent` and lists the allowed ones (`'reasoning_effort' must be one of:
/// 'low', 'high', 'max'`). Unlike [`step_down`] the message need not repeat `sent`
/// — a gateway that lists its values rarely does. `None` for any other error, or
/// a list that contains `sent` (the complaint is about something else).
pub(crate) fn accepted_levels(err: &ProviderError, sent: &str) -> Option<Vec<Effort>> {
    let ProviderError::Http {
        status: 400,
        message,
    } = err
    else {
        return None;
    };
    let lower = message.to_ascii_lowercase();
    if !lower.contains("effort") {
        return None;
    }
    let from = SUPPORTED_MARKERS
        .iter()
        .filter_map(|m| lower.find(m).map(|at| at + m.len()))
        .min()?;
    let mut levels: Vec<Effort> = words(&lower[from..]).filter_map(Effort::parse).collect();
    levels.sort();
    levels.dedup();
    let sent = sent.to_ascii_lowercase();
    (!levels.is_empty() && !words(&lower[from..]).any(|w| w == sent)).then_some(levels)
}

/// Highest level each model accepted after a rejection, for the provider's
/// lifetime. Cap: [`CEILINGS_CAP`] models, cleared on overflow. Owner: the
/// provider adapter; a config reload builds a new one and forgets them.
#[derive(Default)]
pub(crate) struct EffortCeilings(Mutex<HashMap<String, Effort>>);

impl EffortCeilings {
    /// `effort` lowered to what `model` is known to accept.
    pub(crate) fn cap(&self, model: &str, effort: Effort) -> Effort {
        let map = self.0.lock().unwrap_or_else(|p| p.into_inner());
        map.get(model)
            .map_or(effort, |ceiling| effort.min(*ceiling))
    }

    pub(crate) fn remember(&self, model: &str, accepted: Effort) {
        let mut map = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() >= CEILINGS_CAP && !map.contains_key(model) {
            map.clear();
        }
        map.insert(model.to_string(), accepted);
    }
}
