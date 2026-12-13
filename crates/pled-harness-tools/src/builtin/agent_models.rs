//! Model and effort choice for `agent spawn`, and the `agent models` listing.
//!
//! The model names a model the way a user does ("step 5 preview"), so a name is
//! matched against the session's catalog rather than parsed as a route. A name
//! that fits more than one model, or none, is refused with the candidates:
//! picking one silently is how a subagent ends up on a model nobody asked for.
//! The route change itself is still authorized by the user in the core host
//! (`agent.route` permission) when it departs from the orchestrator's model.

use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute};

use crate::host::AgentKindDef;
use crate::{ToolCtx, ToolError};

/// Most models one `agent models` call lists.
pub(super) const MAX_LISTED_MODELS: usize = 40;
/// Most candidates a refused model name lists.
const MAX_CANDIDATES: usize = 8;
/// Cap of one route as echoed back (catalog ids are not ours to trust).
const MAX_ROUTE_CHARS: usize = 120;

/// The route and effort a spawn runs with; `None` inherits from the parent.
///
/// Precedence: the call's `model` beats the kind file's; kinds carry no
/// effort, so `effort` comes only from the call. The catalog is fetched only
/// when the call names a model or an effort.
pub(super) async fn choose(
    ctx: &ToolCtx,
    model: Option<&str>,
    effort: Option<&str>,
    kind: Option<&AgentKindDef>,
) -> Result<(Option<ModelRoute>, Option<Effort>), ToolError> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let effort = effort.map(str::trim).filter(|e| !e.is_empty());
    let mut models = if model.is_some() || effort.is_some() {
        ctx.host.list_models().await
    } else {
        Vec::new()
    };
    let (route, info) = match model {
        Some(wanted) => match resolve_model(&models, wanted, |s| ctx.host.parse_model_route(s)) {
            Ok((route, info)) => (Some(route), info),
            Err(err) => {
                // Closest/ambiguous matches may include routes we must not suggest.
                let total = models.len();
                ctx.host.retain_agent_models(&mut models);
                if models.len() == total {
                    return Err(err);
                }
                let routes = route_list(models.iter().filter(|m| m.kind == ModelKind::Chat));
                return Err(ToolError::invalid(format!(
                    "No unique match for '{}'. Use `agent models` or omit `model`. Available routes: {routes}",
                    clip(wanted)
                )));
            }
        },
        None => {
            let route = kind_route(ctx, kind)?;
            let info = route
                .as_ref()
                .and_then(|r| models.iter().find(|m| &m.route == r));
            (route, info)
        }
    };
    let effort = match effort {
        Some(wanted) => Some(resolve_effort(wanted, route.as_ref(), info)?),
        None => None,
    };
    Ok((route, effort))
}

/// The kind file's model, resolved against the provider registry.
fn kind_route(ctx: &ToolCtx, kind: Option<&AgentKindDef>) -> Result<Option<ModelRoute>, ToolError> {
    let Some(def) = kind else {
        return Ok(None);
    };
    let Some(route) = def.model.as_deref() else {
        return Ok(None);
    };
    ctx.host.parse_model_route(route).map(Some).ok_or_else(|| {
        ToolError::invalid(format!(
            "agent kind '{}' sets an unresolvable model route '{route}'",
            def.name
        ))
    })
}

/// Resolve `wanted` against `models`: an exact `provider/model` route first,
/// then one unique match on the name with case, spaces and punctuation
/// ignored (an exact normalized name beats a containing one). An exact route
/// on a provider with no listed models is accepted as is, since its catalog is
/// unknown rather than empty. Everything else is refused.
pub(super) fn resolve_model<'a>(
    models: &'a [ModelInfo],
    wanted: &str,
    parse_route: impl Fn(&str) -> Option<ModelRoute>,
) -> Result<(ModelRoute, Option<&'a ModelInfo>), ToolError> {
    let wanted = wanted.trim();
    let chat: Vec<&ModelInfo> = models
        .iter()
        .filter(|m| m.kind == ModelKind::Chat)
        .collect();
    if let Some(info) = chat
        .iter()
        .find(|m| m.route.to_string().eq_ignore_ascii_case(wanted))
    {
        return Ok((info.route.clone(), Some(info)));
    }
    if let Some(route) = parse_route(wanted).filter(|r| r.to_string() == wanted)
        && !models.iter().any(|m| m.route.provider == route.provider)
    {
        return Ok((route, None));
    }
    let key = normalize(wanted);
    if key.is_empty() {
        return Err(ToolError::invalid("model is empty"));
    }
    let exact: Vec<&ModelInfo> = chat
        .iter()
        .copied()
        .filter(|m| names(m).contains(&key))
        .collect();
    let pool = if exact.is_empty() {
        chat.iter()
            .copied()
            .filter(|m| names(m).iter().any(|n| n.contains(&key)))
            .collect()
    } else {
        exact
    };
    match pool.as_slice() {
        [one] => Ok((one.route.clone(), Some(one))),
        [] => Err(unknown_model(wanted, &chat)),
        many => Err(ToolError::invalid(format!(
            "model '{}' matches {} models: {}. Pass one of these routes.",
            clip(wanted),
            many.len(),
            route_list(many.iter().copied())
        ))),
    }
}

/// The refusal for a name nothing matches: the closest routes by how many of
/// the name's words they contain.
fn unknown_model(wanted: &str, chat: &[&ModelInfo]) -> ToolError {
    if chat.is_empty() {
        return ToolError::invalid(format!(
            "unknown model '{}': this session lists no models; pass an exact `provider/model` route",
            clip(wanted)
        ));
    }
    let words = words(wanted);
    let mut scored: Vec<(usize, &ModelInfo)> = chat
        .iter()
        .map(|m| {
            (
                words
                    .iter()
                    .filter(|w| haystack(m).contains(w.as_str()))
                    .count(),
                *m,
            )
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.route.to_string().cmp(&b.1.route.to_string()))
    });
    let mut msg = format!("unknown model '{}'.", clip(wanted));
    if !scored.is_empty() {
        msg.push_str(&format!(
            " Closest: {}.",
            route_list(scored.into_iter().map(|(_, m)| m))
        ));
    }
    msg.push_str(" Run `agent models` to list them.");
    ToolError::invalid(msg)
}

/// `wanted` as an effort `route` supports. With nothing known about the model
/// only the spelling is checked; the session still fits it to the model.
pub(super) fn resolve_effort(
    wanted: &str,
    route: Option<&ModelRoute>,
    info: Option<&ModelInfo>,
) -> Result<Effort, ToolError> {
    let parsed = Effort::parse(wanted);
    let Some(info) = info else {
        return parsed.ok_or_else(|| {
            ToolError::invalid(format!(
                "unknown effort '{}'; one of: {}",
                clip(wanted),
                effort_list(&Effort::ALL)
            ))
        });
    };
    let levels = supported_efforts(info);
    let model = route.map_or_else(|| info.route.to_string(), ToString::to_string);
    if levels.is_empty() {
        return Err(ToolError::invalid(format!(
            "{} has no reasoning-effort control; omit effort",
            clip(&model)
        )));
    }
    match parsed {
        Some(effort) if levels.contains(&effort) => Ok(effort),
        Some(_) | None => Err(ToolError::invalid(format!(
            "effort '{}' is not supported by {}; supported: {}",
            clip(wanted),
            clip(&model),
            effort_list(&levels)
        ))),
    }
}

/// The levels `info` accepts: none without reasoning, all when unlisted
/// (the semantics of [`ModelInfo::clamp_effort`]).
fn supported_efforts(info: &ModelInfo) -> Vec<Effort> {
    if !info.supports_reasoning {
        return Vec::new();
    }
    info.supported_efforts
        .clone()
        .unwrap_or_else(|| Effort::ALL.to_vec())
}

/// `agent models`: one line per chat model whose route or name contains every
/// word of `query`, at most [`MAX_LISTED_MODELS`] lines.
pub(super) fn render_models(models: &[ModelInfo], query: Option<&str>) -> String {
    let words = query.map(words).unwrap_or_default();
    let matched: Vec<&ModelInfo> = models
        .iter()
        .filter(|m| m.kind == ModelKind::Chat)
        .filter(|m| {
            let hay = haystack(m);
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    if matched.is_empty() {
        return match query.map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) => format!("No models match '{}'.", clip(q)),
            None => "This session lists no models.".to_string(),
        };
    }
    let mut lines: Vec<String> = matched
        .iter()
        .copied()
        .take(MAX_LISTED_MODELS)
        .map(model_line)
        .collect();
    if matched.len() > MAX_LISTED_MODELS {
        let more = matched.len() - MAX_LISTED_MODELS;
        lines.push(format!("{more} more — narrow with query"));
    }
    lines.join("\n")
}

/// `route · ctx 200k · effort low/high · int 52 · 140 tps`.
fn model_line(m: &ModelInfo) -> String {
    let mut line = clip(&m.route.to_string());
    if let Some(ctx) = m.context_window {
        line.push_str(&format!(" · ctx {}", tokens(ctx)));
    }
    let levels = supported_efforts(m);
    if levels.is_empty() {
        line.push_str(" · no effort");
    } else {
        line.push_str(&format!(" · effort {}", effort_list(&levels)));
    }
    if let Some(score) = m.intelligence {
        line.push_str(&format!(" · int {score:.0}"));
    }
    if let Some(tps) = m.tokens_per_sec {
        line.push_str(&format!(" · {tps:.0} tps"));
    }
    line
}

fn tokens(n: u32) -> String {
    if n >= 1_000_000 && n.is_multiple_of(1_000_000) {
        format!("{}M", n / 1_000_000)
    } else if n >= 1000 {
        format!("{}k", n / 1000)
    } else {
        n.to_string()
    }
}

/// Lowercase alphanumerics only: "Step 5 Preview" and `step-5-preview` meet.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The normalized names a model answers to: full route, bare id, display name.
fn names(m: &ModelInfo) -> [String; 3] {
    [
        normalize(&m.route.to_string()),
        normalize(&m.route.model),
        normalize(&m.display_name),
    ]
}

fn haystack(m: &ModelInfo) -> String {
    normalize(&format!("{} {}", m.route, m.display_name))
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn route_list<'a>(models: impl Iterator<Item = &'a ModelInfo>) -> String {
    let all: Vec<&ModelInfo> = models.collect();
    let mut out = all
        .iter()
        .take(MAX_CANDIDATES)
        .map(|m| clip(&m.route.to_string()))
        .collect::<Vec<_>>()
        .join(", ");
    if all.len() > MAX_CANDIDATES {
        out.push_str(&format!(" (+{} more)", all.len() - MAX_CANDIDATES));
    }
    out
}

fn effort_list(levels: &[Effort]) -> String {
    levels
        .iter()
        .map(|e| e.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_ROUTE_CHARS).collect()
}

#[cfg(test)]
#[path = "agent_models_tests.rs"]
mod agent_models_tests;
