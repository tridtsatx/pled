use super::*;

#[test]
fn route_parse_respects_known_providers() {
    let known = ["bubna", "ollama"];
    let r = ModelRoute::parse("bubna/gemini-3.8-flash", known, Some("ollama")).unwrap();
    assert_eq!(r.provider, "bubna");
    assert_eq!(r.model, "gemini-3.8-flash");
    let r = ModelRoute::parse("z-ai/glm-4.6", known, Some("ollama")).unwrap();
    assert_eq!(r.provider, "ollama");
    assert_eq!(r.model, "z-ai/glm-4.6");
    assert!(ModelRoute::parse("glm", known, None).is_none());
}

#[test]
fn pretty_names() {
    assert_eq!(prettify_model_name("gemini-3.8-flash"), "Gemini 3.8 Flash");
    assert_eq!(prettify_model_name("z-ai/glm-4.6"), "Glm 4.6");
    assert_eq!(prettify_model_name("qwen3.5:397b"), "Qwen3.5 397b");
    assert_eq!(prettify_model_name("claude-opus-5-5"), "Claude Opus 5.5");
    assert_eq!(
        prettify_model_name("anthropic/claude-opus-5-5"),
        "Claude Opus 5.5"
    );
    assert_eq!(
        prettify_model_name("claude-sonnet-4-5-20250929"),
        "Claude Sonnet 4.5"
    );
    assert_eq!(prettify_model_name("gpt-4o-2024-08-06"), "Gpt 4o");
    assert_eq!(
        prettify_model_name("claude-3-7-sonnet"),
        "Claude 3.7 Sonnet"
    );
    assert_eq!(prettify_model_name("kimi-k2-0905"), "Kimi K2 0905");
    assert_eq!(prettify_model_name("gpt-oss-120b"), "Gpt Oss 120b");
}

#[test]
fn canonical_ids_match_across_providers() {
    let id = "claude-opus-5-5";
    assert_eq!(canonical_model_id("claude-opus-5-5"), id);
    assert_eq!(canonical_model_id("anthropic/claude-opus-5-5"), id);
    assert_eq!(canonical_model_id("anthropic/claude-opus-5.5"), id);
    assert_eq!(canonical_model_id("Claude-Opus-5.5:batch"), id);
    assert_eq!(canonical_model_id("claude-opus-5-5-20260101"), id);
    assert_eq!(canonical_model_id("gpt-4o-2024-08-06"), "gpt-4o");
    assert_ne!(canonical_model_id("claude-opus-5"), id);
}

#[test]
fn effort_clamp_prefers_lower() {
    use Effort::*;
    let kimi = [Low, High, Max];
    assert_eq!(Medium.clamp_to(&kimi), Some(Low));
    assert_eq!(XHigh.clamp_to(&kimi), Some(High));
    assert_eq!(High.clamp_to(&kimi), Some(High));
    let basic = [Low, Medium, High];
    assert_eq!(Max.clamp_to(&basic), Some(High));
    assert_eq!(Low.clamp_to(&[Medium, High]), Some(Medium));
    assert_eq!(Medium.clamp_to(&[]), None);
}

#[test]
fn old_model_info_loads_with_defaults() {
    let json = r#"{"route":{"provider":"a","model":"b"},"display_name":"B"}"#;
    let info: ModelInfo = serde_json::from_str(json).unwrap();
    assert_eq!(info.supported_efforts, None);
    assert_eq!(info.kind, ModelKind::Chat);
    assert_eq!(info.max_output, None);
}

/// A catalog cached by a pre-merge branch build wrote `vision` and
/// `efforts`; both still land on the merged fields.
#[test]
fn pre_merge_cached_model_info_loads() {
    let info: ModelInfo = serde_json::from_value(serde_json::json!({
        "route": {"provider": "kimi", "model": "k2"},
        "display_name": "K2",
        "supports_reasoning": true,
        "vision": true,
        "efforts": ["low", "high", "max"],
        "max_output": 32000,
        "kind": "chat",
    }))
    .unwrap();
    assert!(info.supports_vision);
    assert_eq!(
        info.supported_efforts,
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
    assert_eq!(info.max_output, Some(32_000));
    assert_eq!(info.clamp_effort(Effort::Medium), Some(Effort::Low));

    // It re-serializes under the merged names only.
    let json = serde_json::to_value(&info).unwrap();
    assert!(json.get("efforts").is_none(), "{json}");
    assert!(json.get("supported_efforts").is_some(), "{json}");
}

#[test]
fn clamp_effort_follows_reasoning_and_the_level_list() {
    use Effort::*;
    let mut info = ModelInfo {
        supports_reasoning: true,
        ..ModelInfo::default()
    };
    // Every level selectable.
    for effort in Effort::ALL {
        assert_eq!(info.clamp_effort(effort), Some(effort));
    }
    // A list: clamped into it, preferring the next lower level.
    info.supported_efforts = Some(vec![Low, High, Max]);
    assert_eq!(info.clamp_effort(Medium), Some(Low));
    assert_eq!(info.clamp_effort(XHigh), Some(High));
    assert_eq!(info.clamp_effort(Max), Some(Max));
    // An empty list is no reasoning control.
    info.supported_efforts = Some(Vec::new());
    assert_eq!(info.clamp_effort(High), None);
    // No reasoning: nothing to clamp to, whatever the list says.
    info.supports_reasoning = false;
    info.supported_efforts = None;
    assert_eq!(info.clamp_effort(High), None);
    info.supported_efforts = Some(vec![Low]);
    assert_eq!(info.clamp_effort(High), None);
}

#[test]
fn price_kind_rides_the_wire_only_when_it_is_a_plan_reference() {
    let mut info = ModelInfo::default();
    let json = serde_json::to_value(&info).unwrap();
    assert!(json.get("price_kind").is_none(), "{json}");
    info.price_kind = PriceKind::PlanReference;
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["price_kind"], "plan_reference");
    let back: ModelInfo = serde_json::from_value(json).unwrap();
    assert_eq!(back.price_kind, PriceKind::PlanReference);
    // An older daemon sends none: an API price.
    let old: ModelInfo =
        serde_json::from_str(r#"{"route":{"provider":"p","model":"m"},"display_name":"M"}"#)
            .unwrap();
    assert_eq!(old.price_kind, PriceKind::Api);
}

#[test]
fn model_info_defaults_for_new_fields() {
    // Catalog entries written before vision/efforts existed must still load.
    let info: ModelInfo = serde_json::from_value(serde_json::json!({
        "route": {"provider": "bubna", "model": "gemini-3.8-flash"},
        "display_name": "Gemini 3.8 Flash",
    }))
    .unwrap();
    assert!(!info.supports_vision);
    assert_eq!(info.supported_efforts, None);

    let info: ModelInfo = serde_json::from_value(serde_json::json!({
        "route": {"provider": "bubna", "model": "m"},
        "display_name": "M",
        "supports_vision": true,
        "supported_efforts": ["low", "xhigh"],
    }))
    .unwrap();
    assert!(info.supports_vision);
    assert_eq!(
        info.supported_efforts,
        Some(vec![Effort::Low, Effort::XHigh])
    );
}

#[test]
fn is_stt_capable_only_allows_stt_and_audio_chat() {
    let tts = ModelInfo {
        kind: ModelKind::Tts,
        supports_audio: true,
        ..ModelInfo::default()
    };
    assert!(!tts.is_stt_capable());

    let other = ModelInfo {
        kind: ModelKind::Other,
        supports_audio: true,
        ..ModelInfo::default()
    };
    assert!(!other.is_stt_capable());

    let stt = ModelInfo {
        kind: ModelKind::Stt,
        supports_audio: false,
        ..ModelInfo::default()
    };
    assert!(stt.is_stt_capable());

    let audio_chat = ModelInfo {
        kind: ModelKind::Chat,
        supports_audio: true,
        ..ModelInfo::default()
    };
    assert!(audio_chat.is_stt_capable());
}
