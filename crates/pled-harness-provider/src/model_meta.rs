//! Catalog metadata for the model picker: reasoning levels, kind, price, output
//! limit. Read from a provider's `/models` entry where it states them, otherwise
//! derived from the endpoint's reasoning convention ([`ReasoningWire`]) and a few
//! well-known id patterns. Unknown stays unknown: empty / `None`, never a guess.

use pled_harness_types::{Effort, ModelInfo, ModelKind, Pricing};
use serde_json::Value;

use crate::compat::ReasoningWire;

#[cfg(test)]
#[path = "model_meta_tests.rs"]
mod model_meta_tests;

/// Models whose vendor API documents a restricted effort ladder: `(id substrings
/// that must all match, levels)`. Facts about the model, not guesses about a
/// gateway, so they hold on every effort-carrying wire.
///
/// - OpenAI `gpt-5*-pro`: `reasoning_effort` accepts only `high`.
/// - Gemini 3 Pro: `thinking_level` is `low` or `high`; the OpenAI-compatible
///   endpoint maps `reasoning_effort` onto those two.
/// - `gpt-oss` (OpenAI's open-weight models, served by Groq, Cerebras, Together,
///   Fireworks and others): `low`, `medium` or `high`; Groq answers 400 to anything else.
const KNOWN_LADDERS: &[(&[&str], &[Effort])] = &[
    (&["gpt-5", "-pro"], &[Effort::High]),
    (&["gpt-oss"], &[Effort::Low, Effort::Medium, Effort::High]),
    (&["gemini-3", "pro"], &[Effort::Low, Effort::High]),
];

/// Reasoning levels `model` accepts on `wire`, weakest first, when they are known
/// without a catalog statement. Callers pass a model already known to reason.
///
/// `None` is "unknown": the picker keeps the whole ladder selectable and a level
/// the endpoint rejects is stepped down at request time (see `effort_fallback`).
/// A wire without effort control, or with a fixed scale of its own, is a fact
/// about the endpoint and answers for every model on it.
pub fn efforts_for(wire: ReasoningWire, model: &str) -> Option<Vec<Effort>> {
    match wire {
        // No effort control: nothing to choose (Z.AI / Kimi K2.x only toggle thinking).
        ReasoningWire::Unsupported | ReasoningWire::ThinkingToggle => Some(Vec::new()),
        // Kimi K3's three-step scale; `effort_str` folds the other rungs onto it.
        ReasoningWire::ReasoningEffortTiered => Some(vec![Effort::Low, Effort::High, Effort::Max]),
        ReasoningWire::ReasoningEffort | ReasoningWire::ReasoningObject => {
            let lower = model.to_ascii_lowercase();
            KNOWN_LADDERS
                .iter()
                .find(|(needles, _)| needles.iter().all(|n| lower.contains(n)))
                .map(|(_, levels)| levels.to_vec())
        }
    }
}

/// Kind guessed from the model id alone.
pub fn kind_from_id(model: &str) -> ModelKind {
    let lower = model.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&["embed"]) {
        ModelKind::Embedding
    } else if has(&[
        "dall-e",
        "gpt-image",
        "qwen-image",
        "wan2.7-image",
        "grok-imagine-image",
        "imagen",
        "stable-diffusion",
        "flux",
        "image-preview",
        "-image",
    ]) && !has(&["vision"])
    {
        ModelKind::Image
    } else if has(&[
        "wan3",
        "happywan",
        "happyhorse",
        "grok-imagine-video",
        "-video",
        "video-",
        "sora",
        "veo",
        "kling",
        "hailuo",
        "-t2v",
        "-i2v",
        "-r2v",
    ]) {
        ModelKind::Video
    } else if has(&[
        "whisper",
        "transcribe",
        "voxtral",
        "sensevoice",
        "glm-asr",
        "qwen3-asr",
        "-asr",
        "paraformer",
        "scribe_",
        "nova-2",
        "nova-3",
    ]) {
        ModelKind::Stt
    } else if has(&["tts"]) {
        ModelKind::Tts
    } else if has(&["rerank"]) {
        ModelKind::Rerank
    } else if has(&["moderation", "realtime"]) {
        ModelKind::Other
    } else {
        ModelKind::Chat
    }
}

/// USD per token as the catalogs print it (`"0.0000005"` or a bare number) →
/// USD per million tokens. Negative or unparsable values (OpenRouter prints `-1`
/// for routers with no fixed price) are unknown.
fn per_million(v: &Value) -> Option<f64> {
    let per_token = match v {
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (per_token.is_finite() && per_token >= 0.0).then(|| round6(per_token * 1e6))
}

fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

fn u32_of(v: &Value) -> Option<u32> {
    let n = v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())?;
    u32::try_from(n).ok().filter(|n| *n > 0)
}

fn first_u32(item: &Value, paths: &[&[&str]]) -> Option<u32> {
    paths.iter().find_map(|path| {
        let mut cur = item;
        for key in *path {
            cur = cur.get(*key)?;
        }
        u32_of(cur)
    })
}

fn modalities(arch: &Value, key: &str) -> Option<Vec<String>> {
    let arr = arch.get(key)?.as_array()?;
    Some(
        arr.iter()
            .filter_map(|m| m.as_str().map(str::to_ascii_lowercase))
            .collect(),
    )
}

/// Kind declared by a catalog entry's `architecture` or type fields, when it declares one.
fn kind_from_catalog(item: &Value) -> Option<ModelKind> {
    if let Some(arch) = item.get("architecture") {
        if let Some(out) = modalities(arch, "output_modalities") {
            if out.iter().any(|m| m.contains("embed")) {
                return Some(ModelKind::Embedding);
            }
            if out.iter().any(|m| m == "text") {
                return Some(ModelKind::Chat);
            }
            if out.iter().any(|m| m == "image") {
                return Some(ModelKind::Image);
            }
            if out.iter().any(|m| m == "video") {
                return Some(ModelKind::Video);
            }
            if !out.is_empty() {
                return Some(ModelKind::Other);
            }
        }
        if let Some(modality) = arch.get("modality").and_then(Value::as_str) {
            let output = modality.rsplit("->").next().unwrap_or(modality);
            if output.contains("embed") {
                return Some(ModelKind::Embedding);
            } else if output.contains("text") {
                return Some(ModelKind::Chat);
            } else if output.contains("image") {
                return Some(ModelKind::Image);
            } else if output.contains("video") {
                return Some(ModelKind::Video);
            }
        }
    }
    let tag = item
        .get("type")
        .or_else(|| item.get("model_type"))
        .or_else(|| item.get("pipeline_tag"))
        .and_then(Value::as_str)?
        .to_ascii_lowercase();
    if tag.contains("embed") || tag == "feature-extraction" {
        Some(ModelKind::Embedding)
    } else if tag.contains("rerank") {
        Some(ModelKind::Rerank)
    } else if tag.contains("tts") || tag.contains("text-to-speech") {
        Some(ModelKind::Tts)
    } else if tag.contains("stt")
        || tag.contains("speech-to-text")
        || tag.contains("automatic-speech-recognition")
        || tag.contains("whisper")
    {
        Some(ModelKind::Stt)
    } else if tag.contains("text-to-image") || tag.contains("image-generation") {
        Some(ModelKind::Image)
    } else if tag.contains("text-to-video")
        || tag.contains("image-to-video")
        || tag.contains("reference-to-video")
        || tag.contains("video-generation")
    {
        Some(ModelKind::Video)
    } else {
        None
    }
}

/// Fold one `/models` entry (OpenRouter shape, partly shared by other gateways)
/// into `info`. Values the entry does not state are left as they were.
///
/// `trust_reasoning` lets the entry's `supported_parameters` decide the reasoning
/// flag; pass `false` when the user's config pinned it. An effort list the entry
/// left unset is filled from [`efforts_for`] only where that knows the answer.
pub fn apply_catalog_item(
    info: &mut ModelInfo,
    item: &Value,
    wire: ReasoningWire,
    trust_reasoning: bool,
) {
    // A window the user configured wins over the catalog's.
    if info.context_window.is_none()
        && let Some(ctx) = first_u32(
            item,
            &[
                &["context_length"],
                &["context_window"],
                &["max_context_length"],
            ],
        )
    {
        info.context_window = Some(ctx);
    }
    if let Some(out) = first_u32(
        item,
        &[
            &["top_provider", "max_completion_tokens"],
            &["max_completion_tokens"],
            &["max_output_tokens"],
        ],
    ) {
        info.max_output = Some(out);
    }
    apply_pricing(info, item);
    if let Some(kind) = kind_from_catalog(item)
        && !(info.kind == ModelKind::Stt && kind == ModelKind::Chat)
    {
        info.kind = kind;
    }
    if catalog_audio_input(item) {
        info.supports_audio = true;
    }
    if trust_reasoning
        && let Some(params) = item.get("supported_parameters").and_then(Value::as_array)
    {
        info.supports_reasoning = params
            .iter()
            .filter_map(Value::as_str)
            .any(|p| p == "reasoning" || p == "include_reasoning");
    }
    apply_go(info, item);
    finish(info);
    // Levels the entry did not state come only from facts about the wire or the
    // model; anything else stays `None` (unknown, every level selectable).
    if info.supports_reasoning && info.supported_efforts.is_none() {
        info.supported_efforts = efforts_for(wire, &info.route.model);
    }
}

pub(crate) fn apply_pricing(info: &mut ModelInfo, item: &Value) {
    if info.pricing.is_none()
        && let Some(p) = item.get("pricing")
        && let (Some(input), Some(output)) = (
            p.get("prompt").and_then(per_million),
            p.get("completion").and_then(per_million),
        )
    {
        info.pricing = Some(Pricing {
            input_per_m: input,
            output_per_m: output,
            cache_read_per_m: p.get("input_cache_read").and_then(per_million),
            cache_write_per_m: p.get("input_cache_write").and_then(per_million),
            ..Pricing::default()
        });
    }
}

/// Most plans one entry's `monthly_usage` may name.
const MAX_PLANS: usize = 8;

/// opencode's `/models` rows carry a `go` object: whether the host retains or
/// trains on requests and which plans include how much usage a month
/// (`{"zdr": true, "training": false, "limited_regions": false,
/// "monthly_usage": {"go": 100, "go-plus": 200}}`). Fields it does not state stay
/// unknown.
pub(crate) fn apply_go(info: &mut ModelInfo, item: &Value) {
    let Some(go) = item.get("go").and_then(Value::as_object) else {
        return;
    };
    if let Some(zdr) = go.get("zdr").and_then(Value::as_bool) {
        info.privacy.zdr = Some(zdr);
    }
    if let Some(training) = go.get("training").and_then(Value::as_bool) {
        info.privacy.trains_on_data = training;
    }
    if let Some(limited) = go.get("limited_regions").and_then(Value::as_bool) {
        info.privacy.limited_regions = limited;
    }
    if let Some(usage) = go.get("monthly_usage").and_then(Value::as_object) {
        info.privacy.plan_usage = usage
            .iter()
            .filter(|(plan, _)| !plan.is_empty() && plan.len() <= 32)
            .filter_map(|(plan, n)| Some((plan.clone(), u32_of(n)?)))
            .take(MAX_PLANS)
            .collect();
    }
}

/// Whether a `/models` entry declares audio input in `architecture.input_modalities`
/// or `architecture.modality` (e.g. `"text+audio->text"`).
fn catalog_audio_input(item: &Value) -> bool {
    let Some(arch) = item.get("architecture") else {
        return false;
    };
    if let Some(inputs) = modalities(arch, "input_modalities")
        && inputs.iter().any(|m| m == "audio")
    {
        return true;
    }
    arch.get("modality")
        .and_then(Value::as_str)
        .and_then(|m| m.split_once("->").map(|(lhs, _)| lhs))
        .is_some_and(|lhs| lhs.to_ascii_lowercase().contains("audio"))
}

/// Derive the fields that follow from the others: no reasoning for models that are
/// not chat models, and dedicated STT models always accept audio.
pub fn finish(info: &mut ModelInfo) {
    match info.kind {
        ModelKind::Stt => info.supports_audio = true,
        ModelKind::Chat => {}
        ModelKind::Tts
        | ModelKind::Image
        | ModelKind::Video
        | ModelKind::Embedding
        | ModelKind::Rerank
        | ModelKind::Other => info.supports_audio = false,
    }
    if info.kind != ModelKind::Chat {
        info.supports_reasoning = false;
    }
    // Pinned levels stay, and `None` stays "unknown, every level selectable":
    // `clamp_effort` ignores the list for a model without reasoning.
}
