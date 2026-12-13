//! Which models accept image input, and the shared image helpers of the transports.
//!
//! A model pin wins over the provider's declared input modalities, which win over
//! a dialect's fallback. Unknown ids in the shared heuristic are text-only so the
//! user gets a clear pre-send error instead of a provider 400.
//!
//! Images are never stored in messages; transports load the bytes lazily from the
//! content-addressed store (`pled_harness_image::store`) when they build a request.

use std::sync::Mutex;

use pled_harness_types::{ModelConfig, ModelInfo};
use serde_json::Value;

#[cfg(test)]
#[path = "vision_tests.rs"]
mod vision_tests;

/// Id heuristic for vision support. Conservative: `false` for anything unknown.
pub fn heuristic_vision(model: &str) -> bool {
    let id = model.to_ascii_lowercase();
    let base = id.rsplit('/').next().unwrap_or(&id);
    let has = |needles: &[&str]| needles.iter().any(|n| base.contains(n));

    if has(&[
        "gpt-4o",
        "gpt-4.1",
        "gpt-4-turbo",
        "gpt-5",
        "gpt-6",
        "gemini",
        "gemma-3",
        "gemma3",
        "claude",
        "codex",
        "llava",
        "vision",
        "-vl",
        "vl-",
        "pixtral",
        "minicpm-v",
        "llama-4",
        "llama4",
        "kimi-k2.5",
        "kimi-k2.6",
        "kimi-k2.7",
        "kimi-k3",
        "mistral-small-3",
        "mistral-medium-3",
    ]) {
        return true;
    }
    // o-series: o1, o3, o4 families, minus the text-only minis of o1/o3.
    if (base.starts_with("o1") || base.starts_with("o3")) && !base.contains("mini") {
        return !base.contains("preview");
    }
    if base.starts_with("o4") {
        return true;
    }
    // GLM-*V: `glm-4v`, `glm-4.5v`, `glm-4.1v-thinking`.
    if base.starts_with("glm") {
        return base.split('-').skip(1).any(|tok| {
            tok.len() > 1 && tok.ends_with('v') && tok.as_bytes()[tok.len() - 2].is_ascii_digit()
        });
    }
    false
}

/// Never replace a live refresh with an older disk snapshot.
pub(crate) fn restore(cache: &Mutex<Option<Vec<ModelInfo>>>, models: &[ModelInfo]) {
    if let Ok(mut rows) = cache.lock() {
        rows.get_or_insert_with(|| models.to_vec());
    }
}

/// Both the pre-send check and wire encoder consult the same provider snapshot.
pub(crate) fn cached(cache: &Mutex<Option<Vec<ModelInfo>>>, model: &str) -> Option<bool> {
    let rows = cache.lock().ok()?;
    rows.as_ref()?
        .iter()
        .find(|row| row.route.model == model)
        .map(|row| row.supports_vision)
}

pub(crate) fn resolve(
    model: &str,
    pin: Option<&ModelConfig>,
    declared: Option<bool>,
    fallback: fn(&str) -> bool,
) -> bool {
    pin.and_then(|m| m.vision)
        .or(declared)
        .unwrap_or_else(|| fallback(model))
}

/// Vision flag declared by one `/models` catalogue entry, when it declares one.
pub fn catalog_vision(item: &Value) -> Option<bool> {
    if let Some(mods) = item
        .get("input_modalities")
        .or_else(|| item.pointer("/architecture/input_modalities"))
        .or_else(|| item.pointer("/modalities/input"))
        .and_then(Value::as_array)
    {
        return Some(mods.iter().any(|m| m.as_str() == Some("image")));
    }
    let modality = item.pointer("/architecture/modality")?.as_str()?;
    let input = modality.split("->").next().unwrap_or(modality);
    Some(input.contains("image"))
}

/// Replace the payload of `data:<mime>;base64,<payload>` URLs by a size marker so
/// request bodies can be logged without megabytes of base64.
pub fn redact_data_urls(text: &str) -> String {
    const MARK: &str = ";base64,";
    let mut out = String::with_capacity(text.len().min(4096));
    let mut rest = text;
    while let Some(pos) = rest.find(MARK) {
        let (head, tail) = rest.split_at(pos + MARK.len());
        out.push_str(head);
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='))
            .unwrap_or(tail.len());
        out.push_str(&format!("<{end} bytes>"));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}
