//! Pure formatting, display-name, effort, tier, context-bar, benchmark lookup,
//! and fuzzy highlight helpers for [`super::ModelPicker`].

use std::collections::HashMap;
use std::ops::Range;

use pled_harness_app::model_catalog::{
    model_price_detail, model_price_label, next_effort, overflows, prev_effort, snap_effort,
    strip_efforts,
};
use pled_harness_i18n::t;
use pled_harness_types::model::{canonical_model_id, prettify_model_name};
use pled_harness_types::{Effort, ModelInfo, ModelTier};

use crate::widgets::EffortLevel;

use super::types::{ModelBenchmarks, ModelProfileSummary};

const LOG_CTX_MIN: f64 = 32_000.0;
const LOG_CTX_MAX: f64 = 1_000_000.0;

/// Returns a bold-ready human-readable model name (e.g. `"Opus 5.5"`).
pub fn pretty_model_name(model: &ModelInfo) -> String {
    let trimmed = model.display_name.trim();
    if trimmed.is_empty() || trimmed == model.route.model {
        prettify_model_name(&model.route.model)
    } else if trimmed.contains('/') {
        prettify_model_name(trimmed)
    } else {
        trimmed.to_string()
    }
}

/// Returns the human-readable bold title for an [`Effort`] level.
pub fn pretty_effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "Low",
        Effort::Medium => "Medium",
        Effort::High => "High",
        Effort::XHigh => "xHigh",
        Effort::Max => "Max",
    }
}

/// Returns the localized display title for an [`Effort`] level.
pub fn localized_effort_name(effort: Effort) -> String {
    match effort {
        Effort::Low => t!("overlay-models-effort-low"),
        Effort::Medium => t!("overlay-models-effort-medium"),
        Effort::High => t!("overlay-models-effort-high"),
        Effort::XHigh => t!("overlay-models-effort-xhigh"),
        Effort::Max => t!("overlay-models-effort-max"),
    }
}

fn effort_short_label(effort: Effort) -> String {
    match effort {
        Effort::Low => t!("overlay-models-effort-short-low"),
        Effort::Medium => t!("overlay-models-effort-short-medium"),
        Effort::High => t!("overlay-models-effort-short-high"),
        Effort::XHigh => t!("overlay-models-effort-short-xhigh"),
        Effort::Max => t!("overlay-models-effort-short-max"),
    }
}

/// Returns the short explanatory note shown beneath the effort slider.
pub fn effort_description(effort: Effort) -> String {
    match effort {
        Effort::Low => t!("overlay-models-effort-low-desc"),
        Effort::Medium => t!("overlay-models-effort-medium-desc"),
        Effort::High => t!("overlay-models-effort-high-desc"),
        Effort::XHigh => t!("overlay-models-effort-xhigh-desc"),
        Effort::Max => t!("overlay-models-effort-max-desc"),
    }
}

/// Builds discrete [`EffortLevel`] entries for `model` using only levels it supports.
pub fn effort_levels_for_model(model: &ModelInfo) -> Vec<EffortLevel> {
    strip_efforts(model)
        .into_iter()
        .map(|effort| {
            EffortLevel::new(effort.as_str(), effort_short_label(effort))
                .description(effort_description(effort))
        })
        .collect()
}

/// Clamps `desired` onto a level `model` supports, returning `None` when the model
/// exposes no reasoning effort control.
pub fn clamp_effort_for_model(model: &ModelInfo, desired: Effort) -> Option<Effort> {
    if strip_efforts(model).is_empty() {
        return None;
    }
    snap_effort(model, desired)
}

/// Steps effort forward (`true`) or backward (`false`) along levels `model` supports.
pub fn step_effort_for_model(model: &ModelInfo, current: Effort, forward: bool) -> Option<Effort> {
    let supported = strip_efforts(model);
    if supported.is_empty() {
        return None;
    }
    let anchor = snap_effort(model, current)?;
    if forward {
        next_effort(model, anchor)
    } else {
        prev_effort(model, anchor)
    }
}

/// Returns concise tier metadata for the detail pane.
pub fn profile_summary(tier: Option<ModelTier>) -> ModelProfileSummary {
    ModelProfileSummary { tier }
}

/// Returns `true` when `model`'s context window fits `context_tokens` (or is unknown).
pub fn fits_context(model: &ModelInfo, context_tokens: u32) -> bool {
    !overflows(model, context_tokens)
}

/// Maps a token count onto a `0.0..=1.0` log scale across `32k..=1M` for context bars.
pub fn context_bar_fraction(tokens: u32) -> f32 {
    if tokens == 0 {
        return 0.0;
    }
    let min_log = LOG_CTX_MIN.log10();
    let max_log = LOG_CTX_MAX.log10();
    let val_log = f64::from(tokens).max(1.0).log10();
    ((val_log - min_log) / (max_log - min_log)).clamp(0.0, 1.0) as f32
}

/// Looks up optional benchmarks by `provider/model`, raw `model`, or canonical model id.
///
/// Returns `None` when no entry exists or all quantitative metrics are absent.
pub fn lookup_benchmarks<'a>(
    benchmarks: &'a HashMap<String, ModelBenchmarks>,
    model: &ModelInfo,
) -> Option<&'a ModelBenchmarks> {
    let route_key = model.route.to_string();
    let canonical = canonical_model_id(&model.route.model);
    benchmarks
        .get(&route_key)
        .or_else(|| benchmarks.get(&model.route.model))
        .or_else(|| benchmarks.get(&canonical))
        .filter(|entry| !entry.is_empty())
}

/// Shared palette matcher (byte ranges in `text`).
pub fn fuzzy_match_ranges(query: &str, text: &str) -> Option<(i32, Vec<Range<usize>>)> {
    crate::overlays::common::fuzzy_match_ranges(query, text)
}

/// Returns the intelligence index from benchmarks or `ModelInfo::intelligence`.
pub fn effective_intelligence(
    model: &ModelInfo,
    benchmarks: Option<&ModelBenchmarks>,
) -> Option<f32> {
    benchmarks
        .and_then(|bm| bm.intelligence_index)
        .or(model.intelligence)
        .filter(|v| v.is_finite())
}

/// Returns output speed in tok/s from benchmarks or `ModelInfo::tokens_per_sec`.
pub fn effective_speed(model: &ModelInfo, benchmarks: Option<&ModelBenchmarks>) -> Option<f32> {
    // What Pled Harness measured on this machine beats any published figure.
    let valid = |v: &f32| v.is_finite() && *v > 0.0;
    model.measured_tps.filter(valid).or_else(|| {
        benchmarks
            .and_then(|bm| bm.output_tps)
            .or(model.tokens_per_sec)
            .filter(valid)
    })
}

/// Returns blended price per 1M tokens (3:1 input/output fallback when unbenchmarked).
pub fn effective_blended_price(
    model: &ModelInfo,
    benchmarks: Option<&ModelBenchmarks>,
    is_local: bool,
) -> Option<f64> {
    if let Some(price) = benchmarks.and_then(|bm| bm.blended_price)
        && price.is_finite()
    {
        return Some(price);
    }
    if let Some(pricing) = model.pricing {
        let blended = (pricing.input_per_m * 3.0 + pricing.output_per_m) / 4.0;
        if blended.is_finite() {
            return Some(blended);
        }
    }
    is_local.then_some(0.0)
}

/// Formats compact in/out price for list rows (`$3/15`, `free`, `local`, or `—`).
pub fn format_price_short(model: &ModelInfo, is_local: bool) -> String {
    if model.pricing.is_none() && is_local {
        return t!("overlay-models-price-local");
    }
    model_price_label(model)
}

/// Formats compact in/out price for list rows, returning `None` when the model
/// is remote and carries no pricing (so rows omit empty `· —` separators).
pub fn format_price_short_opt(model: &ModelInfo, is_local: bool) -> Option<String> {
    if model.pricing.is_none() && !is_local {
        None
    } else {
        Some(format_price_short(model, is_local))
    }
}

/// Formats detailed in/out price for the detail pane (`$3 / $15 per M`, `free`, `local`, or `—`).
pub fn format_price_detail(model: &ModelInfo, is_local: bool) -> String {
    if model.pricing.is_none() && is_local {
        return t!("overlay-models-price-local");
    }
    model_price_detail(model)
}

/// Formats an Artificial Analysis blended price (`$10.00` or `free`).
pub fn format_blended_price(price: f64) -> String {
    if !price.is_finite() {
        return "—".to_string();
    }
    if price <= 0.0 {
        return t!("overlay-models-price-free");
    }
    format!("${price:.2}")
}

/// Formats output throughput in tokens/second.
pub fn format_tps(tps: f32) -> String {
    if !tps.is_finite() || tps <= 0.0 {
        return "—".to_string();
    }
    let value = if tps >= 10.0 {
        let rounded = tps.round();
        format!("{rounded:.0}")
    } else {
        format!("{tps:.1}")
    };
    t!("overlay-models-unit-tps", value = value)
}

/// Formats time-to-first-token latency in seconds.
pub fn format_ttft(ttft: f32) -> String {
    if !ttft.is_finite() || ttft < 0.0 {
        return "—".to_string();
    }
    let value = if ttft >= 10.0 {
        format!("{ttft:.0}")
    } else {
        format!("{ttft:.1}")
    };
    t!("overlay-models-unit-seconds", value = value)
}

/// Formats the source and date attribution header for Artificial Analysis benchmarks.
pub fn format_source_attribution(source_date: Option<&str>) -> String {
    match source_date.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) if text.to_ascii_lowercase().contains("artificial analysis") => text.to_string(),
        Some(date) => format!("Artificial Analysis · {date}"),
        None => "Artificial Analysis".to_string(),
    }
}

/// Formats the compact window label using the unified GUI token formatter (`"200K"`, `"1M"`, `"—"`).
pub fn format_context_window(window: Option<u32>) -> String {
    crate::format::format_context_window_label(window)
}

/// A row's context window label. The Fusion entry has none of its own (the
/// session runs on the lead's window), whatever default the catalog filled in.
pub fn row_window_label(model: &ModelInfo) -> String {
    if pled_harness_types::is_fusion_route(&model.route) {
        String::new()
    } else {
        format_context_window(model.context_window)
    }
}
