//! Model catalog discovery (`agy models`), folding, and safe model+effort resolution.
//!
//! Antigravity exposes effort variants as separate ACP model ids
//! (`gemini-4-neon-high`, `claude-opus-5-5-low`, …) while orchestrator models
//! (`gemini-pro-orchestrator`, `gemini-pro-orchestrator-neon`, …) carry no
//! effort suffix. This module folds variants into one [`TransportModel`] per
//! base model and maps Pled Harness `(model, effort)` pairs back to raw agy ids.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use pled_harness_types::Effort;
use serde::Deserialize;
use tokio::io::AsyncReadExt;

use crate::antigravity::AntigravityConfig;
use crate::antigravity::args::cli_prefix_args;
use crate::env::{AGY_STRIP_ENV, AGY_STRIP_PREFIXES};
use crate::process::spawn_tree;
use crate::{TransportError, TransportModel, launcher};

const CLI_MODELS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MODELS_BYTES: u64 = 256 * 1024;

/// One entry in `session/new` `result.models.availableModels` or `agy models` stdout.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpAvailableModel {
    pub model_id: String,
    #[serde(default)]
    pub name: String,
}

/// Parses `agy models` stdout (`<id>  <display name>` per line).
pub(crate) fn parse_cli_models_output(stdout: &str) -> Vec<AcpAvailableModel> {
    let mut out = Vec::new();
    for raw in stdout.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (id, name) = match trimmed.find(char::is_whitespace) {
            Some(pos) => (&trimmed[..pos], trimmed[pos..].trim()),
            None => (trimmed, ""),
        };
        if id.is_empty()
            || id.starts_with('-')
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
        {
            continue;
        }
        out.push(AcpAvailableModel {
            model_id: id.to_string(),
            name: name.to_string(),
        });
    }
    out
}

/// Runs `<command> <prefix...> models` and folds the discovered list.
/// Returns `Ok(None)` when the command fails, times out, or yields no models so
/// callers can fall back to the ACP `session/new` probe.
pub(crate) async fn fetch_cli_models(
    config: &AntigravityConfig,
) -> Result<Option<Vec<TransportModel>>, TransportError> {
    let mut args = cli_prefix_args(&config.args).to_vec();
    args.push("models".to_string());

    let mut cmd = launcher::command_with_prefixes(
        &config.command,
        AGY_STRIP_ENV,
        AGY_STRIP_PREFIXES,
        &[("NO_COLOR", "1")],
        &config.extra_env,
    );
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let (mut child, tree) = match spawn_tree(&mut cmd) {
        Ok(spawned) => spawned,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(TransportError::NotInstalled(format!(
                "{} not found; install Antigravity CLI (`agy`)",
                config.command.display()
            )));
        }
        Err(_) => return Ok(None),
    };

    let stdout_pipe = child.stdout.take();
    let wait_res = tokio::time::timeout(CLI_MODELS_TIMEOUT, async {
        let mut buf = Vec::new();
        if let Some(stdout) = stdout_pipe {
            let _ = stdout.take(MAX_MODELS_BYTES).read_to_end(&mut buf).await;
        }
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((status, buf))
    })
    .await;

    let (status, stdout_bytes) = match wait_res {
        Ok(Ok(out)) => out,
        Ok(Err(_)) => return Ok(None),
        Err(_) => {
            tree.kill();
            let _ = child.start_kill();
            return Ok(None);
        }
    };
    if !status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&stdout_bytes);
    let raw = parse_cli_models_output(&text);
    if raw.is_empty() {
        return Ok(None);
    }
    Ok(Some(fold_models(&raw, None)))
}

/// Split a trailing `-<effort>` suffix (`low`, `medium`, `high`, `xhigh`, `max`).
///
/// Models without a recognized trailing effort token (e.g.
/// `gemini-pro-orchestrator-neon`) return `None`.
pub(crate) fn split_effort_suffix(id: &str) -> Option<(&str, Effort)> {
    const SUFFIXES: [(&str, Effort); 5] = [
        ("-xhigh", Effort::XHigh),
        ("-medium", Effort::Medium),
        ("-high", Effort::High),
        ("-low", Effort::Low),
        ("-max", Effort::Max),
    ];
    for (suffix, effort) in SUFFIXES {
        if let Some(base) = id.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some((base, effort));
        }
    }
    None
}

/// Remove a trailing effort parenthetical like `" (High)"` or `" (XHigh)"`
/// from a folded model's display name.
pub(crate) fn strip_effort_label(name: &str, effort: Effort) -> String {
    let trimmed = name.trim();
    let Some(open) = trimmed.rfind(" (") else {
        return trimmed.to_string();
    };
    if !trimmed.ends_with(')') {
        return trimmed.to_string();
    }
    let inside = &trimmed[open + 2..trimmed.len() - 1];
    let matches_effort = match effort {
        Effort::Low => inside.eq_ignore_ascii_case("low"),
        Effort::Medium => {
            inside.eq_ignore_ascii_case("medium") || inside.eq_ignore_ascii_case("med")
        }
        Effort::High => inside.eq_ignore_ascii_case("high"),
        Effort::XHigh => {
            inside.eq_ignore_ascii_case("xhigh")
                || inside.eq_ignore_ascii_case("x-high")
                || inside.eq_ignore_ascii_case("extra")
                || inside.eq_ignore_ascii_case("extra-high")
        }
        Effort::Max => inside.eq_ignore_ascii_case("max"),
    };
    if matches_effort {
        trimmed[..open].trim_end().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Fold agy's raw `availableModels` list into Pled Harness [`TransportModel`] entries.
pub(crate) fn fold_models(
    raw: &[AcpAvailableModel],
    current_model_id: Option<&str>,
) -> Vec<TransportModel> {
    let current_split = current_model_id.and_then(split_effort_suffix);

    let mut order: Vec<String> = Vec::new();
    let mut entries: HashMap<String, FoldEntry> = HashMap::new();

    for item in raw {
        if let Some((base, effort)) = split_effort_suffix(&item.model_id) {
            let base_key = base.to_string();
            let display = if item.name.is_empty() {
                pled_harness_types::prettify_model_name(base)
            } else {
                strip_effort_label(&item.name, effort)
            };
            let entry = entries.entry(base_key.clone()).or_insert_with(|| {
                order.push(base_key);
                FoldEntry {
                    display_name: display,
                    efforts: Vec::new(),
                }
            });
            if !entry.efforts.contains(&effort) {
                entry.efforts.push(effort);
            }
        } else {
            let key = item.model_id.clone();
            let display = if item.name.is_empty() {
                pled_harness_types::prettify_model_name(&item.model_id)
            } else {
                item.name.clone()
            };
            entries.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                FoldEntry {
                    display_name: display,
                    efforts: Vec::new(),
                }
            });
        }
    }

    order
        .into_iter()
        .filter_map(|id| {
            let mut entry = entries.remove(&id)?;
            entry.efforts.sort_by_key(|e| e.rank());
            let default_effort = if entry.efforts.is_empty() {
                None
            } else if let Some((cur_base, cur_effort)) = current_split
                && cur_base == id
                && entry.efforts.contains(&cur_effort)
            {
                Some(cur_effort)
            } else {
                Effort::Medium.clamp_to(&entry.efforts)
            };
            Some(TransportModel {
                id,
                display_name: entry.display_name,
                efforts: entry.efforts,
                default_effort,
                context_window: None,
            })
        })
        .collect()
}

struct FoldEntry {
    display_name: String,
    efforts: Vec<Effort>,
}

/// Resolve a Pled Harness `(model, effort)` selection into the raw agy `modelId`
/// sent to `session/set_model`.
///
/// When `catalog` is unavailable (cold cache) or omits `model`, never appends
/// `-{effort}` blindly: non-effort models such as `gemini-pro-orchestrator` stay
/// intact, and callers fall back to `thought_level` config option when available.
pub(crate) fn resolve_model_id(
    model: &str,
    effort: Option<Effort>,
    catalog: Option<&[TransportModel]>,
) -> String {
    if let Some(models) = catalog {
        if let Some(found) = models.iter().find(|m| m.id == model) {
            if found.efforts.is_empty() {
                return model.to_string();
            }
            let chosen = effort
                .and_then(|e| e.clamp_to(&found.efforts))
                .or(found.default_effort)
                .or_else(|| found.efforts.first().copied());
            return match chosen {
                Some(e) => format!("{model}-{}", e.as_str()),
                None => model.to_string(),
            };
        }
        // Caller may have passed an already-suffixed id (e.g. `gemini-4-neon-high`).
        if let Some((base, existing)) = split_effort_suffix(model)
            && let Some(found) = models
                .iter()
                .find(|m| m.id == base && !m.efforts.is_empty())
        {
            let chosen = effort
                .unwrap_or(existing)
                .clamp_to(&found.efforts)
                .or(found.default_effort)
                .unwrap_or(existing);
            return format!("{base}-{}", chosen.as_str());
        }
    }

    // Cold cache or unknown model: never synthesize an unverified `-{effort}` suffix.
    model.to_string()
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod models_tests;
