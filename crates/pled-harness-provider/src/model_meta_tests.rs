use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute};
use serde_json::json;

use super::*;

fn base(model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("openrouter", model),
        display_name: model.to_string(),
        ..ModelInfo::default()
    }
}

fn fixture() -> serde_json::Value {
    json!({
        "data": [
            {
                "id": "anthropic/claude-sonnet",
                "context_length": 1000000,
                "architecture": {
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"]
                },
                "pricing": {"prompt": "0.000003", "completion": "0.000015", "input_cache_read": "0.0000003"},
                "top_provider": {"max_completion_tokens": 64000},
                "supported_parameters": ["tools", "reasoning", "include_reasoning"]
            },
            {
                "id": "vendor/free-model:free",
                "context_length": 131072,
                "architecture": {"modality": "text->text"},
                "pricing": {"prompt": "0", "completion": "0"},
                "top_provider": {"max_completion_tokens": null},
                "supported_parameters": ["tools"]
            },
            {
                "id": "openrouter/auto",
                "pricing": {"prompt": "-1", "completion": "-1"}
            },
            {
                "id": "google/imagen-4",
                "architecture": {"output_modalities": ["image"]}
            }
        ]
    })
}

fn item(i: usize) -> serde_json::Value {
    fixture()["data"][i].clone()
}

#[test]
fn openrouter_pricing_is_scaled_to_per_million() {
    let mut info = base("anthropic/claude-sonnet");
    apply_catalog_item(&mut info, &item(0), ReasoningWire::ReasoningObject, true);
    let p = info.pricing.expect("priced");
    assert!((p.input_per_m - 3.0).abs() < 1e-9);
    assert!((p.output_per_m - 15.0).abs() < 1e-9);
    assert!((p.cache_read_per_m.unwrap_or(0.0) - 0.3).abs() < 1e-9);
    assert_eq!(info.context_window, Some(1_000_000));
    assert_eq!(info.max_output, Some(64_000));
}

#[test]
fn reasoning_flag_and_efforts_come_from_supported_parameters() {
    let mut info = base("anthropic/claude-sonnet");
    apply_catalog_item(&mut info, &item(0), ReasoningWire::ReasoningObject, true);
    assert!(info.supports_reasoning);
    // `supported_parameters` names the parameter, not its values: unknown.
    assert_eq!(info.supported_efforts, None);

    let mut free = base("vendor/free-model:free");
    free.supports_reasoning = true; // the id heuristic guessed wrong
    apply_catalog_item(&mut free, &item(1), ReasoningWire::ReasoningObject, true);
    assert!(!free.supports_reasoning);
    assert!(free.supported_efforts.is_none());
}

#[test]
fn pinned_reasoning_is_not_overridden() {
    let mut free = base("vendor/free-model:free");
    free.supports_reasoning = true;
    apply_catalog_item(&mut free, &item(1), ReasoningWire::ReasoningObject, false);
    assert!(free.supports_reasoning);
    assert_eq!(free.supported_efforts, None);
}

#[test]
fn free_models_are_zero_priced_and_negative_is_unknown() {
    let mut free = base("vendor/free-model:free");
    apply_catalog_item(&mut free, &item(1), ReasoningWire::ReasoningObject, true);
    let p = free.pricing.expect("free is priced at zero");
    assert_eq!((p.input_per_m, p.output_per_m), (0.0, 0.0));
    assert_eq!(free.max_output, None);

    let mut auto = base("openrouter/auto");
    apply_catalog_item(&mut auto, &item(2), ReasoningWire::ReasoningObject, true);
    assert!(auto.pricing.is_none());
}

#[test]
fn modalities_decide_the_kind() {
    let mut chat = base("anthropic/claude-sonnet");
    apply_catalog_item(&mut chat, &item(0), ReasoningWire::ReasoningObject, true);
    assert_eq!(chat.kind, ModelKind::Chat);
    let mut img = base("google/imagen-4");
    img.supports_reasoning = true;
    apply_catalog_item(&mut img, &item(3), ReasoningWire::ReasoningObject, true);
    assert_eq!(img.kind, ModelKind::Image);
    assert!(!img.supports_reasoning);
    assert!(img.supported_efforts.is_none());
}

#[test]
fn config_pricing_wins_over_the_catalog() {
    let mut info = base("anthropic/claude-sonnet");
    info.pricing = Some(Pricing {
        input_per_m: 1.0,
        output_per_m: 2.0,
        cache_read_per_m: None,
        cache_write_per_m: None,
        ..Pricing::default()
    });
    apply_catalog_item(&mut info, &item(0), ReasoningWire::ReasoningObject, true);
    assert_eq!(info.pricing.map(|p| p.input_per_m), Some(1.0));
}

#[test]
fn efforts_follow_the_wire_convention() {
    assert_eq!(
        efforts_for(ReasoningWire::ThinkingToggle, "glm-5"),
        Some(vec![])
    );
    assert_eq!(efforts_for(ReasoningWire::Unsupported, "x"), Some(vec![]));
    assert_eq!(
        efforts_for(ReasoningWire::ReasoningEffortTiered, "kimi-k3"),
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
}

#[test]
fn known_ladders_hold_on_every_effort_wire() {
    for wire in [
        ReasoningWire::ReasoningEffort,
        ReasoningWire::ReasoningObject,
    ] {
        assert_eq!(
            efforts_for(wire, "google/gemini-3-pro-preview"),
            Some(vec![Effort::Low, Effort::High])
        );
        assert_eq!(efforts_for(wire, "gpt-5.2-pro"), Some(vec![Effort::High]));
    }
}

#[test]
fn unknown_models_stay_unknown() {
    for wire in [
        ReasoningWire::ReasoningEffort,
        ReasoningWire::ReasoningObject,
    ] {
        assert_eq!(efforts_for(wire, "o3"), None);
        assert_eq!(efforts_for(wire, "anthropic/claude-opus-5-5"), None);
    }
    let mut info = base("anthropic/claude-opus-5-5");
    apply_catalog_item(&mut info, &item(0), ReasoningWire::ReasoningEffort, true);
    assert!(info.supports_reasoning);
    assert_eq!(info.supported_efforts, None, "no blanket low/med/high");
}

#[test]
fn a_stated_ladder_is_kept() {
    let mut info = base("gpt-5-pro");
    info.supported_efforts = Some(vec![Effort::Medium, Effort::High]);
    apply_catalog_item(&mut info, &item(0), ReasoningWire::ReasoningEffort, true);
    assert_eq!(
        info.supported_efforts,
        Some(vec![Effort::Medium, Effort::High])
    );
}

#[test]
fn kind_from_id_patterns() {
    assert_eq!(kind_from_id("text-embedding-3-small"), ModelKind::Embedding);
    assert_eq!(kind_from_id("qwen3-embedding-8b"), ModelKind::Embedding);
    assert_eq!(kind_from_id("dall-e-3"), ModelKind::Image);
    assert_eq!(kind_from_id("whisper-1"), ModelKind::Stt);
    assert_eq!(kind_from_id("gpt-4o-transcribe"), ModelKind::Stt);
    assert_eq!(kind_from_id("voxtral-mini-latest"), ModelKind::Stt);
    assert_eq!(kind_from_id("FunAudioLLM/SenseVoiceSmall"), ModelKind::Stt);
    assert_eq!(kind_from_id("glm-asr-2512"), ModelKind::Stt);
    assert_eq!(kind_from_id("qwen3-asr-flash"), ModelKind::Stt);
    assert_eq!(kind_from_id("qwen-audio-3.0-asr-flash"), ModelKind::Stt);
    assert_eq!(kind_from_id("scribe_v2"), ModelKind::Stt);
    assert_eq!(kind_from_id("nova-3"), ModelKind::Stt);
    assert_eq!(kind_from_id("gpt-4o-mini-tts"), ModelKind::Tts);
    assert_eq!(kind_from_id("cohere-rerank-v3"), ModelKind::Rerank);
    assert_eq!(kind_from_id("omni-moderation-latest"), ModelKind::Other);
    assert_eq!(kind_from_id("gpt-5"), ModelKind::Chat);
    assert_eq!(kind_from_id("glm-4v"), ModelKind::Chat);

    let mut audio_chat = base("google/gemini-2.5-flash");
    let item = json!({
        "id": "google/gemini-2.5-flash",
        "architecture": {
            "input_modalities": ["text", "image", "audio"],
            "output_modalities": ["text"]
        }
    });
    apply_catalog_item(&mut audio_chat, &item, ReasoningWire::ReasoningEffort, true);
    assert!(audio_chat.supports_audio);
    assert_eq!(audio_chat.kind, ModelKind::Chat);
}

#[test]
fn catalog_type_and_pipeline_tag_classify_non_chat_models() {
    let mut info = base("custom-model");
    let embed = serde_json::json!({ "id": "custom-model", "type": "embedding" });
    apply_catalog_item(&mut info, &embed, ReasoningWire::ReasoningEffort, true);
    assert_eq!(info.kind, ModelKind::Embedding);
    assert!(!info.supports_reasoning);

    let mut feat = base("bge-large");
    let item = serde_json::json!({ "id": "bge-large", "pipeline_tag": "feature-extraction" });
    apply_catalog_item(&mut feat, &item, ReasoningWire::ReasoningEffort, true);
    assert_eq!(feat.kind, ModelKind::Embedding);
}

#[test]
fn gpt_oss_takes_low_medium_high_on_every_effort_wire() {
    use pled_harness_types::Effort::{High, Low, Medium};
    for wire in [
        ReasoningWire::ReasoningEffort,
        ReasoningWire::ReasoningObject,
    ] {
        for model in [
            "openai/gpt-oss-120b",
            "gpt-oss:20b",
            "accounts/x/gpt-oss-120b",
        ] {
            assert_eq!(
                efforts_for(wire, model),
                Some(vec![Low, Medium, High]),
                "{model}"
            );
        }
    }
}

#[test]
fn opencode_go_block_gives_privacy_and_plan_usage() {
    let item = json!({
        "id": "deepseek-v4.1-flash",
        "go": {
            "zdr": true, "training": false, "limited_regions": true,
            "monthly_usage": {"go": 100, "go-plus": 200, "go-teams": 105}
        }
    });
    let mut info = base("deepseek-v4.1-flash");
    apply_catalog_item(&mut info, &item, ReasoningWire::ReasoningEffort, true);
    assert_eq!(info.privacy.zdr, Some(true));
    assert!(!info.privacy.trains_on_data);
    assert!(info.privacy.limited_regions);
    assert_eq!(info.privacy.plan_usage.get("go-teams"), Some(&105));
    assert_eq!(info.privacy.plan_usage.len(), 3);

    // No `go` block: nothing is claimed.
    let mut plain = base("x");
    apply_catalog_item(
        &mut plain,
        &json!({"id": "x"}),
        ReasoningWire::ReasoningEffort,
        true,
    );
    assert!(plain.privacy.is_unknown());
}

#[test]
fn qwen_audio_models_classify_cleanly_and_keep_stt_kind() {
    assert_eq!(kind_from_id("qwen-audio-3.0-tts-plus"), ModelKind::Tts);
    assert_eq!(
        kind_from_id("qwen-audio-3.0-realtime-plus"),
        ModelKind::Other
    );
    assert_eq!(kind_from_id("gpt-4o-realtime-preview"), ModelKind::Other);
    assert_eq!(kind_from_id("scribe_v2_realtime"), ModelKind::Stt);

    let mut tts = base("qwen-audio-3.0-tts-plus");
    tts.kind = ModelKind::Tts;
    tts.supports_audio = true;
    finish(&mut tts);
    assert!(!tts.supports_audio);
    assert!(!tts.is_stt_capable());

    let mut rt = base("qwen-audio-3.0-realtime-plus");
    rt.kind = ModelKind::Other;
    rt.supports_audio = true;
    finish(&mut rt);
    assert!(!rt.supports_audio);
    assert!(!rt.is_stt_capable());

    let mut asr = base("qwen-audio-3.0-asr-flash");
    asr.kind = ModelKind::Stt;
    let item = json!({
        "id": "qwen-audio-3.0-asr-flash",
        "architecture": {
            "input_modalities": ["audio"],
            "output_modalities": ["text"]
        }
    });
    apply_catalog_item(&mut asr, &item, ReasoningWire::ReasoningEffort, true);
    assert_eq!(asr.kind, ModelKind::Stt);
    assert!(asr.supports_audio);
    assert!(asr.is_stt_capable());
}
