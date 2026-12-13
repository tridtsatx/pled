//! Canonical GUI formatters for token counts, topbar meter summaries, model/effort
//! display names, and GUI-specific slash command metadata.

use pled_harness_app::state::stats::session_cost_label;
use pled_harness_app::state::wait::PendingWait;
use pled_harness_i18n::{key, t, tr};
use pled_harness_types::model::prettify_model_name;
use pled_harness_types::{AgentInfo, Effort, ModelInfo, ModelRoute, UsageTotals};

use crate::overlays::models::pretty_model_name;

#[cfg(test)]
#[path = "format_tests.rs"]
mod format_tests;

/// Formats a token count consistently across topbar meter, model picker, and context view:
/// `34`, `9.4K`, `68K`, `182K`, `1M`, `1.5M`.
pub fn format_tokens_compact(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        let m = tokens as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 {
            format!("{}M", m.round() as u64)
        } else {
            format!("{m:.1}M")
        }
    } else if tokens >= 100_000 {
        format!("{}K", (tokens as f64 / 1_000.0).round() as u64)
    } else if tokens >= 1_000 {
        let k = tokens as f64 / 1_000.0;
        let rounded = (k * 10.0).round() / 10.0;
        if (rounded - rounded.round()).abs() < 0.05 {
            format!("{}K", rounded.round() as u64)
        } else {
            format!("{rounded:.1}K")
        }
    } else {
        format!("{tokens}")
    }
}

/// Formats an optional context window token capacity (`"200K"`, `"1M"`, or `"—"`).
pub fn format_context_window_label(window: Option<u32>) -> String {
    match window {
        Some(tokens) => format_tokens_compact(u64::from(tokens)),
        None => "—".to_owned(),
    }
}

/// Computes a whole integer percentage (`0..=100`) without decimals.
pub fn format_percent_whole(numerator: u64, denominator: u64) -> Option<u32> {
    if denominator == 0 {
        return None;
    }
    let pct = ((numerator as f64 / denominator as f64) * 100.0).round();
    Some(pct.clamp(0.0, 100.0) as u32)
}

/// Formats `used / window` concisely (e.g. `"182K / 1M"` or `"182K"` when window is unknown).
pub fn format_context_usage_ratio(used: u64, window: Option<u64>) -> String {
    let used_text = format_tokens_compact(used);
    match window {
        Some(win) if win > 0 => format!("{used_text} / {}", format_tokens_compact(win)),
        _ => used_text,
    }
}

/// Formats an elapsed duration in compact topbar style (`45s`, `14m`, `1h 02m`).
pub fn format_elapsed_compact(ms: u64) -> String {
    let secs = ms / 1_000;
    if secs < 60 {
        t!("transcript-duration-s", secs = secs)
    } else if secs < 3_600 {
        t!("transcript-duration-m", mins = secs / 60)
    } else {
        let hours = secs / 3_600;
        let mins = (secs % 3_600) / 60;
        if mins == 0 {
            t!("transcript-duration-h", hours = hours)
        } else {
            t!(
                "transcript-duration-h-m",
                hours = hours,
                mins = format!("{mins:02}")
            )
        }
    }
}

/// Structured segments for the borderless mockup-style topbar meter:
/// `182K / 1M | 94% | $0.84 | 14m`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeterSummaryParts {
    pub context: String,
    pub cache_percent: Option<String>,
    pub cost: Option<String>,
    pub elapsed: Option<String>,
}

impl MeterSummaryParts {
    /// Builds structured meter segments from `usage` and optional session `elapsed_ms`.
    pub fn from_usage(usage: &UsageTotals, elapsed_ms: Option<u64>, compact: bool) -> Option<Self> {
        if usage.context_window.is_none()
            && usage.context_tokens == 0
            && usage.turns == 0
            && usage.unpriced_requests == 0
        {
            return None;
        }
        let context = if compact {
            usage
                .context_percent()
                .map(|pct| format!("{pct}%"))
                .unwrap_or_else(|| format_tokens_compact(u64::from(usage.context_tokens)))
        } else {
            format_context_usage_ratio(
                u64::from(usage.context_tokens),
                usage.context_window.map(u64::from),
            )
        };
        let cache_percent = (!compact)
            .then(|| {
                usage
                    .cache_hit_percent()
                    .map(|p| format!("{:.0}%", p.round()))
            })
            .flatten();
        let cost = session_cost_label(
            usage
                .cost_usd
                .filter(|usd| *usd > 0.0 || usage.unpriced_requests > 0),
            usage.unpriced_requests,
            2,
        );
        let elapsed = (!compact)
            .then(|| {
                elapsed_ms
                    .filter(|ms| *ms >= 1_000)
                    .map(format_elapsed_compact)
            })
            .flatten();

        Some(Self {
            context,
            cache_percent,
            cost,
            elapsed,
        })
    }

    /// Joins present segments with `" | "` for single-string callers.
    pub fn joined(&self) -> String {
        let mut parts = vec![self.context.clone()];
        if let Some(cache) = &self.cache_percent {
            parts.push(cache.clone());
        }
        if let Some(cost) = &self.cost {
            parts.push(cost.clone());
        }
        if let Some(elapsed) = &self.elapsed {
            parts.push(elapsed.clone());
        }
        parts.join(" | ")
    }
}

/// Formats the topbar meter summary text using the canonical mockup layout
/// (`"182K / 1M | 94% | $0.84 | 14m"`).
pub fn format_meter_summary(
    usage: &UsageTotals,
    elapsed_ms: Option<u64>,
    compact: bool,
) -> Option<String> {
    MeterSummaryParts::from_usage(usage, elapsed_ms, compact).map(|parts| parts.joined())
}

/// Resolves the composer model chip label using the same `pretty_model_name` formatting as
/// the model picker (`"GLM-5 Free"`, `"DeepSeek V4.1 Flash"`, `"Opus 5.5"`).
pub fn format_composer_model_label(route: Option<&ModelRoute>, catalog: &[ModelInfo]) -> String {
    let Some(route) = route else {
        return t!("transcript-select-model");
    };
    if let Some(info) = catalog.iter().find(|m| &m.route == route) {
        return pretty_model_name(info);
    }
    prettify_model_name(&route.model)
}

/// What the composer's model chip shows besides the name: the brand icon key of the
/// model's provider (`None`: the neutral icon) and the model's promo window, if any.
pub fn composer_model_badge(
    route: Option<&ModelRoute>,
    catalog: &[ModelInfo],
    providers: &std::collections::BTreeMap<String, pled_harness_types::ProviderConfig>,
) -> (Option<&'static str>, Option<pled_harness_types::Promo>) {
    let Some(route) = route else {
        return (None, None);
    };
    let base_url = providers
        .get(&route.provider)
        .map(|provider| provider.base_url.as_str());
    let promo = catalog
        .iter()
        .find(|model| &model.route == route)
        .and_then(|model| model.promo.clone());
    (
        pled_harness_types::brand::icon_key(&route.provider, base_url),
        promo,
    )
}

/// Formats the composer effort chip label in the active language (`"High"`, `"Высокий"`).
pub fn format_composer_effort_label(effort: Effort) -> String {
    crate::overlays::models::localized_effort_name(effort)
}

/// Resolves the Activity panel's agent subtitle so the main agent displays its live
/// provider wait reason (retry backoff or queued slot) instead of stale `"thinking"`.
pub fn main_agent_activity_label(
    agent: &AgentInfo,
    wait: Option<&PendingWait>,
    phase_elapsed_ms: u64,
) -> Option<String> {
    if agent.id.is_main()
        && let Some(wait) = wait
    {
        return Some(wait.label(phase_elapsed_ms));
    }
    agent.activity.clone()
}

/// GUI-specific metadata override for a built-in slash command (from `pled-mockup/src/data/catalog.js`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuiSlashMeta {
    pub description: &'static str,
    pub keys: &'static [&'static str],
    pub hidden: bool,
}

/// Returns GUI-specific description, shortcut keys, and visibility for a slash command name.
pub fn gui_slash_command_meta(name: &str) -> Option<GuiSlashMeta> {
    let meta = match name {
        "model" => GuiSlashMeta {
            description: key!("transcript-slash-model"),
            keys: &["Alt", "M"],
            hidden: false,
        },
        "effort" => GuiSlashMeta {
            description: key!("transcript-slash-effort"),
            keys: &["Alt", "E"],
            hidden: false,
        },
        "mode" => GuiSlashMeta {
            description: key!("transcript-slash-mode"),
            keys: &["Shift", "Tab"],
            hidden: false,
        },
        "theme" => GuiSlashMeta {
            description: key!("transcript-slash-theme"),
            keys: &[],
            hidden: false,
        },
        "compact" => GuiSlashMeta {
            description: key!("transcript-slash-compact"),
            keys: &[],
            hidden: false,
        },
        "prune" => GuiSlashMeta {
            description: key!("transcript-slash-prune"),
            keys: &[],
            hidden: false,
        },
        "undo" => GuiSlashMeta {
            description: key!("transcript-slash-undo"),
            keys: &["Ctrl", "Alt", "Z"],
            hidden: false,
        },
        "review" => GuiSlashMeta {
            description: key!("transcript-slash-review"),
            keys: &["Ctrl", "Alt", "R"],
            hidden: false,
        },
        "context" => GuiSlashMeta {
            description: key!("transcript-slash-context"),
            keys: &["Ctrl", "Alt", "C"],
            hidden: false,
        },
        "sessions" => GuiSlashMeta {
            description: key!("transcript-slash-sessions"),
            keys: &["Ctrl", "P"],
            hidden: false,
        },
        "new" => GuiSlashMeta {
            description: key!("transcript-slash-new"),
            keys: &["Ctrl", "N"],
            hidden: false,
        },
        "export" => GuiSlashMeta {
            description: key!("transcript-slash-export"),
            keys: &[],
            hidden: false,
        },
        "import" => GuiSlashMeta {
            description: key!("transcript-slash-import"),
            keys: &[],
            hidden: false,
        },
        "settings" | "config" => GuiSlashMeta {
            description: key!("transcript-slash-settings"),
            keys: &["Ctrl", ","],
            hidden: false,
        },
        "help" | "keys" => GuiSlashMeta {
            description: key!("transcript-slash-help"),
            keys: &["Ctrl", "/"],
            hidden: false,
        },
        "remote" => GuiSlashMeta {
            description: key!("transcript-slash-remote"),
            keys: &[],
            hidden: false,
        },
        "clear" => GuiSlashMeta {
            description: key!("transcript-slash-clear"),
            keys: &[],
            hidden: false,
        },
        "login" => GuiSlashMeta {
            description: key!("transcript-slash-login"),
            keys: &[],
            hidden: false,
        },
        "mcp" => GuiSlashMeta {
            description: key!("transcript-slash-mcp"),
            keys: &[],
            hidden: false,
        },
        "plugins" => GuiSlashMeta {
            description: key!("transcript-slash-plugins"),
            keys: &[],
            hidden: false,
        },
        "copy" => GuiSlashMeta {
            description: key!("transcript-slash-copy"),
            keys: &[],
            hidden: false,
        },
        "init" => GuiSlashMeta {
            description: key!("transcript-slash-init"),
            keys: &[],
            hidden: false,
        },
        "analyze" => GuiSlashMeta {
            description: key!("transcript-slash-analyze"),
            keys: &[],
            hidden: false,
        },
        "quit" => GuiSlashMeta {
            description: key!("transcript-slash-quit"),
            keys: &[],
            hidden: false,
        },
        // TUI-only hub/editor commands have no desktop counterpart.
        "menu" | "editor" => GuiSlashMeta {
            description: "",
            keys: &[],
            hidden: true,
        },
        _ => return None,
    };
    Some(meta)
}

/// Formats a GUI-ready capitalized slash-command description with no em dashes.
pub fn format_slash_description(
    name: &str,
    fallback_help: &str,
    arg_hint: &str,
    is_skill: bool,
) -> String {
    if let Some(meta) = gui_slash_command_meta(name) {
        return if meta.description.is_empty() {
            String::new()
        } else {
            tr(meta.description)
        };
    }
    let cleaned = clean_latin_punctuation(fallback_help);
    let body = if is_skill {
        cleaned
            .strip_prefix("skill:")
            .map(str::trim)
            .map(capitalize_first)
            .unwrap_or_else(|| capitalize_first(&cleaned))
    } else {
        capitalize_first(&cleaned)
    };
    if arg_hint.is_empty() {
        body
    } else {
        format!("{arg_hint} · {body}")
    }
}

fn clean_latin_punctuation(text: &str) -> String {
    text.replace(" — ", ": ").replace('—', "-")
}

fn capitalize_first(text: &str) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(trimmed.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}
