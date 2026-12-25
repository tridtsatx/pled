//! Small catalog fixtures shared by the Simple-view and kind-section tests.

use pled_harness_types::{
    AuthState, ModelFlags, ModelInfo, ModelKind, ModelRoute, ModelTier, ProviderAuthInfo,
};

use super::types::ModelPickerInput;

pub(super) fn model(provider: &str, id: &str, name: &str, kind: ModelKind) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_string(),
        context_window: Some(200_000),
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        max_output: None,
        kind,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier: Some(ModelTier::Standard),
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    }
}

pub(super) fn signed_in(id: &str, name: &str) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_string(),
        display_name: name.to_string(),
        auth_kind: "api_key".to_string(),
        detail: String::new(),
        recommended: false,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    }
}

/// Two signed-in providers: anthropic (opus, sonnet, haiku) and openai (gpt, mini,
/// plus an image and a TTS model).
pub(super) fn catalog() -> ModelPickerInput {
    ModelPickerInput {
        models: vec![
            model("anthropic", "opus", "Opus", ModelKind::Chat),
            model("anthropic", "sonnet", "Sonnet", ModelKind::Chat),
            model("anthropic", "haiku", "Haiku", ModelKind::Chat),
            model("openai", "gpt", "GPT", ModelKind::Chat),
            model("openai", "gpt-image", "GPT Image", ModelKind::Image),
            model("openai", "mini", "Mini", ModelKind::Chat),
            model("openai", "tts", "Voice", ModelKind::Tts),
        ],
        auth_providers: vec![
            signed_in("anthropic", "Anthropic"),
            signed_in("openai", "OpenAI"),
        ],
        ..ModelPickerInput::default()
    }
}

pub(super) fn favourite(input: &mut ModelPickerInput, route: &str) {
    input.flags.insert(
        route.to_string(),
        ModelFlags {
            favorite: true,
            ..ModelFlags::default()
        },
    );
}
