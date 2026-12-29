use pled_harness_types::{
    Effort, ModelConfig, ModelInfo, ModelKind, ModelRoute, Pricing, ProviderConfig,
    prettify_model_name,
};

use super::*;

const PAYLOAD: &str = r#"{
  "anthropic": { "models": {
    "claude-opus-5-5": {
      "name": "Claude Opus 5.5", "int": 57.6, "tps": 93.0, "reasoning": true,
      "reasoning_options": [{ "type": "effort", "values": ["low", "medium", "high", "xhigh", "max"] }],
      "limit": { "context": 1000000, "output": 128000 },
      "modalities": { "input": ["text", "image"] },
      "cost": { "input": 4, "output": 20 }
    },
    "o3-mini": {
      "name": "o3-mini", "reasoning": true,
      "reasoning_options": [{ "type": "effort", "values": ["low", "medium", "high"] }]
    },
    "gpt-image-2": { "name": "GPT Image 2", "kind": "image" }
  }}
}"#;

fn index() -> ReferenceIndex {
    ReferenceIndex::parse(PAYLOAD.as_bytes()).expect("payload parses")
}

/// A row as a gateway's bare `/models` leaves it: nothing but the id.
fn bare(provider: &str, id: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: prettify_model_name(id),
        ..ModelInfo::default()
    }
}

#[test]
fn a_bare_gateway_row_is_filled_but_gets_no_price() {
    let index = index();
    let mut info = bare("bubna", "anthropic/claude-opus-5-5");
    enrich(&mut info, &index, PriceSource::None, Pins::default());
    assert_eq!(info.display_name, "Claude Opus 5.5");
    assert_eq!(
        context_window(
            info.context_window,
            Some(&index),
            Some(131_072),
            "anthropic/claude-opus-5-5"
        ),
        Some(1_000_000),
        "the reference's window beats the provider-wide fallback"
    );
    assert_eq!(info.max_output, Some(128_000));
    assert!(info.supports_reasoning && info.supports_vision);
    assert_eq!(info.supported_efforts.as_ref().map(Vec::len), Some(5));
    assert_eq!(info.intelligence, Some(57.6));
    assert_eq!(info.tokens_per_sec, Some(93.0));
    assert_eq!(
        info.pricing, None,
        "a third-party host shows no borrowed price"
    );
}

#[test]
fn the_first_party_host_shows_its_own_price_on_an_exact_match_only() {
    let index = index();
    let host = PriceSource::FirstParty(index.host("anthropic").expect("host"));
    let mut info = bare("anthropic", "claude-opus-5-5");
    enrich(&mut info, &index, host, Pins::default());
    assert_eq!(info.pricing.map(|p| p.output_per_m), Some(20.0));
    let mut variant = bare("anthropic", "claude-opus-5-5-free");
    enrich(&mut variant, &index, host, Pins::default());
    assert_eq!(
        variant.pricing, None,
        "a variant's price is not the base model's"
    );
    assert_eq!(
        context_window(None, Some(&index), None, &variant.route.model),
        Some(1_000_000)
    );
}

#[test]
fn what_the_provider_stated_wins() {
    let index = index();
    let stated = Pricing {
        input_per_m: 0.0,
        output_per_m: 0.0,
        cache_read_per_m: None,
        cache_write_per_m: None,
        ..Pricing::default()
    };
    let mut info = ModelInfo {
        display_name: "Opus (gateway)".to_string(),
        context_window: Some(200_000),
        max_output: Some(32_000),
        supports_reasoning: true,
        supported_efforts: Some(vec![Effort::High]),
        pricing: Some(stated),
        ..bare("bubna", "claude-opus-5-5")
    };
    enrich(
        &mut info,
        &index,
        PriceSource::FirstParty(index.host("anthropic").expect("host")),
        Pins::default(),
    );
    assert_eq!(info.display_name, "Opus (gateway)");
    assert_eq!(info.context_window, Some(200_000));
    assert_eq!(info.max_output, Some(32_000));
    assert_eq!(info.supported_efforts, Some(vec![Effort::High]));
    assert_eq!(
        info.pricing,
        Some(stated),
        "a stated zero price stays (free)"
    );
    assert_eq!(
        info.intelligence,
        Some(57.6),
        "what it did not state is filled"
    );
}

#[test]
fn pins_from_providers_toml_win() {
    let index = index();
    let cfg = ProviderConfig {
        reasoning: Some(false),
        models: vec![ModelConfig {
            id: "claude-opus-5-5".to_string(),
            display_name: Some("Mine".to_string()),
            context_window: Some(100_000),
            vision: Some(false),
            ..ModelConfig::default()
        }],
        ..ProviderConfig::default()
    };
    let pins = Pins::of(Some(&cfg), "claude-opus-5-5");
    assert!(pins.name && pins.reasoning && pins.vision);
    // The provider applied the pins already; the reference leaves them alone.
    let mut info = ModelInfo {
        display_name: "Mine".to_string(),
        ..bare("bubna", "claude-opus-5-5")
    };
    enrich(&mut info, &index, PriceSource::None, pins);
    assert_eq!(info.display_name, "Mine");
    assert_eq!(info.context_window, None);
    assert!(!info.supports_reasoning && !info.supports_vision);
    assert_eq!(info.supported_efforts, None);
}

#[test]
fn an_effort_variant_does_not_borrow_the_ladder() {
    let index = index();
    let mut info = bare("bubna", "o3-mini-high");
    enrich(&mut info, &index, PriceSource::None, Pins::default());
    assert!(info.supports_reasoning);
    assert_eq!(info.supported_efforts, None);
}

#[test]
fn a_kind_the_reference_states_turns_reasoning_off() {
    let index = index();
    let mut info = ModelInfo {
        supports_reasoning: true,
        ..bare("bubna", "gpt-image-2")
    };
    enrich(&mut info, &index, PriceSource::None, Pins::default());
    assert_eq!(info.kind, ModelKind::Image);
    assert!(!info.supports_reasoning);
    let mut embedding = ModelInfo {
        kind: ModelKind::Embedding,
        ..bare("bubna", "gpt-image-2")
    };
    enrich(&mut embedding, &index, PriceSource::None, Pins::default());
    assert_eq!(embedding.kind, ModelKind::Embedding, "a stated kind stays");
}

#[test]
fn an_unknown_model_is_left_alone() {
    let index = index();
    let mut info = bare("bubna", "some-local-model");
    let before = info.clone();
    enrich(&mut info, &index, PriceSource::None, Pins::default());
    assert_eq!(info, before);
}

#[test]
fn first_party_hosts() {
    assert_eq!(first_party_host("openai-api"), Some("openai"));
    assert_eq!(first_party_host("gemini"), Some("google"));
    assert_eq!(
        first_party_host("openai"),
        None,
        "the ChatGPT login is a subscription"
    );
    assert_eq!(first_party_host("kimi-code"), None);
    assert_eq!(
        first_party_host("deepseek"),
        Some("deepseek"),
        "a provider of the user's own"
    );
}

#[test]
fn the_window_precedence() {
    let index = index();
    let opus = "anthropic/claude-opus-5-5";
    assert_eq!(
        context_window(Some(400_000), Some(&index), Some(131_072), opus),
        Some(400_000)
    );
    assert_eq!(
        context_window(None, Some(&index), Some(131_072), opus),
        Some(1_000_000)
    );
    assert_eq!(
        context_window(None, Some(&index), Some(131_072), "local-thing"),
        Some(131_072)
    );
    assert_eq!(
        context_window(None, None, Some(131_072), opus),
        Some(131_072)
    );
    assert_eq!(context_window(Some(0), None, None, "local-thing"), None);
}

#[test]
fn dated_snapshot_inherits_live_metrics_from_base_row() {
    let payload = br#"{
      "alibaba": { "models": {
        "deepseek-v4-pro": { "name": "DeepSeek V4 Pro", "int": 23.1, "tps": 75.7, "reasoning": true },
        "deepseek-v4-pro-0813": { "name": "DeepSeek V4 Pro 0813", "reasoning": true }
      }}
    }"#;
    let index = ReferenceIndex::parse(payload).expect("payload parses");
    let mut snap = bare("alibaba-token-plan", "deepseek-v4-pro-0813");
    enrich(&mut snap, &index, PriceSource::None, Pins::default());
    assert_eq!(snap.intelligence, Some(23.1));
    assert_eq!(snap.tokens_per_sec, Some(75.7));
}
