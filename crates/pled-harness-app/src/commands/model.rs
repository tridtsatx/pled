//! `/model [route|name]`. `provider/model` is taken as given; a bare name is
//! looked up among the catalog's chat models — exactly first (model id or
//! display name, any case), then fuzzily. One match switches to it; several,
//! or a catalog not loaded yet, open the palette on that query; none names the
//! closest model instead.

use pled_harness_i18n::t;
use pled_harness_types::model::ModelRoute;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{ModelInfo, ModelKind};

use super::{CommandEffect, UiCommand};
use crate::model_catalog::{chat_models, fuzzy_score};
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

#[derive(Debug, PartialEq, Eq)]
enum Resolved {
    One(ModelRoute),
    /// Several candidates, or nothing to look in.
    Ambiguous,
    /// No match; the nearest chat model by edit distance.
    Closest(ModelRoute),
}

pub(super) fn run<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    arg: &str,
) -> Vec<CommandEffect> {
    if arg.is_empty() {
        return vec![CommandEffect::Ui(UiCommand::ModelPicker { query: None })];
    }
    let route = match arg.split_once('/') {
        Some((provider, model)) => ModelRoute::new(provider, model),
        None => match resolve(&state.models, arg) {
            Resolved::One(route) => route,
            Resolved::Ambiguous => {
                return vec![CommandEffect::Ui(UiCommand::ModelPicker {
                    query: Some(arg.to_string()),
                })];
            }
            Resolved::Closest(closest) => {
                state.push_notice_with_level(
                    ToastLevel::Warn,
                    t!(
                        "app-cmd-model-no-match",
                        query = arg,
                        closest = closest.to_string()
                    ),
                );
                return vec![];
            }
        },
    };
    // The palette never offers an embedding or image model as the
    // conversation's; neither does the typed route.
    if let Some(kind) = state
        .models
        .iter()
        .find(|model| model.route == route)
        .map(|model| model.kind)
        .filter(|kind| *kind != ModelKind::Chat)
    {
        state.push_notice_with_level(
            ToastLevel::Warn,
            t!(
                "app-cmd-model-not-chat",
                route = route.to_string(),
                kind = kind.as_str()
            ),
        );
        return vec![];
    }
    // Downgrade the session effort if the new route can't run it
    // (spec §6) — after the switch, and only if it succeeded.
    let effort = state.clamp_effort(&route);
    state
        .model_switch_actions(route, effort, false)
        .into_iter()
        .map(CommandEffect::Action)
        .collect()
}

fn resolve(models: &[ModelInfo], query: &str) -> Resolved {
    let chat: Vec<&ModelInfo> = chat_models(models).collect();
    let pick = |hits: Vec<&&ModelInfo>| match hits.as_slice() {
        [one] => Some(Resolved::One(one.route.clone())),
        [] => None,
        _ => Some(Resolved::Ambiguous),
    };
    let exact = chat
        .iter()
        .filter(|m| {
            m.route.model.eq_ignore_ascii_case(query) || m.display_name.eq_ignore_ascii_case(query)
        })
        .collect();
    if let Some(resolved) = pick(exact) {
        return resolved;
    }
    let fuzzy = chat
        .iter()
        .filter(|m| {
            fuzzy_score(query, &m.route.model).is_some()
                || fuzzy_score(query, &m.display_name).is_some()
        })
        .collect();
    if let Some(resolved) = pick(fuzzy) {
        return resolved;
    }
    let query = query.to_lowercase();
    chat.iter()
        .min_by_key(|m| edit_distance(&query, &m.route.model.to_lowercase()))
        .map_or(Resolved::Ambiguous, |m| Resolved::Closest(m.route.clone()))
}

/// Levenshtein distance over chars.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if ca == *cb {
                diag
            } else {
                1 + diag.min(above).min(row[j])
            };
            diag = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;
