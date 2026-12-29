use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute, UsageTotals};

use super::*;

#[test]
fn formats_tokens_consistently_across_ranges() {
    assert_eq!(format_tokens_compact(0), "0");
    assert_eq!(format_tokens_compact(34), "34");
    assert_eq!(format_tokens_compact(999), "999");
    assert_eq!(format_tokens_compact(1_000), "1K");
    assert_eq!(format_tokens_compact(9_400), "9.4K");
    assert_eq!(format_tokens_compact(68_000), "68K");
    assert_eq!(format_tokens_compact(182_000), "182K");
    assert_eq!(format_tokens_compact(200_000), "200K");
    assert_eq!(format_tokens_compact(1_000_000), "1M");
    assert_eq!(format_tokens_compact(1_048_576), "1M");
    assert_eq!(format_tokens_compact(1_500_000), "1.5M");

    assert_eq!(format_context_window_label(Some(200_000)), "200K");
    assert_eq!(format_context_window_label(Some(1_000_000)), "1M");
    assert_eq!(format_context_window_label(None), "—");

    assert_eq!(
        format_context_usage_ratio(182_000, Some(1_000_000)),
        "182K / 1M"
    );
    assert_eq!(format_percent_whole(182_000, 1_000_000), Some(18));
    assert_eq!(format_percent_whole(0, 0), None);
}

#[test]
fn formats_meter_summary_like_mockup() {
    let usage = UsageTotals {
        input: 182_000,
        cache_read: 171_080,
        context_tokens: 182_000,
        context_window: Some(1_000_000),
        cost_usd: Some(0.84),
        turns: 12,
        ..UsageTotals::default()
    };

    assert_eq!(
        format_meter_summary(&usage, Some(14 * 60_000), false).as_deref(),
        Some("182K / 1M | 94% | $0.84 | 14m")
    );
    assert_eq!(
        format_meter_summary(&usage, Some(14 * 60_000), true).as_deref(),
        Some("18% | $0.84")
    );
}

#[test]
fn session_cost_marks_unpriced_requests_in_both_meter_sizes() {
    let mut usage = UsageTotals {
        turns: 2,
        context_tokens: 100,
        context_window: Some(200),
        unpriced_requests: 1,
        ..UsageTotals::default()
    };
    for (cost, label) in [
        (Some(1.84), "? + $1.84"),
        (Some(0.0), "? + $0.00"),
        (None, "unpriced"),
    ] {
        usage.cost_usd = cost;
        assert_eq!(
            format_meter_summary(&usage, None, true),
            Some(format!("50% | {label}"))
        );
        assert_eq!(
            format_meter_summary(&usage, None, false),
            Some(format!("100 / 200 | {label}"))
        );
    }
}

#[test]
fn formats_composer_model_and_effort_labels() {
    let catalog = vec![ModelInfo {
        route: ModelRoute::new("opencode-go", "glm-5-free"),
        display_name: "GLM-5 Free".to_owned(),
        context_window: Some(200_000),
        supports_reasoning: true,
        supports_vision: false,
        supported_efforts: Some(vec![Effort::Low, Effort::Medium, Effort::High]),
        pricing: None,
        max_output: Some(64_000),
        kind: ModelKind::Chat,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier: None,
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    }];

    assert_eq!(
        format_composer_model_label(
            Some(&ModelRoute::new("opencode-go", "glm-5-free")),
            &catalog
        ),
        "GLM-5 Free"
    );
    assert_eq!(
        format_composer_model_label(
            Some(&ModelRoute::new("deepseek", "deepseek-v4.1-flash")),
            &catalog
        ),
        "Deepseek V4.1 Flash"
    );
    assert_eq!(format_composer_model_label(None, &catalog), "Select model");
    let en = pled_harness_i18n::Localizer::builtin();
    assert_eq!(
        format_composer_effort_label(Effort::High),
        en.get("overlay-models-effort-high", &[])
            .expect("effort-high")
    );
    assert_eq!(
        format_composer_effort_label(Effort::Medium),
        en.get("overlay-models-effort-medium", &[])
            .expect("effort-medium")
    );
    let high = en
        .get("overlay-models-effort-high", &[])
        .expect("effort-high");
    assert_eq!(
        format_composer_effort_badge(Effort::High, pled_harness_types::AutoEffortMode::Off),
        high
    );
    assert_eq!(
        format_composer_effort_badge(Effort::High, pled_harness_types::AutoEffortMode::Decider),
        format!("Auto · {high}")
    );
    assert_eq!(
        format_composer_effort_badge(Effort::High, pled_harness_types::AutoEffortMode::SelfTool),
        format!("Tool · {high}")
    );
}

#[test]
fn slash_descriptions_are_capitalized_without_em_dashes() {
    assert_eq!(
        format_slash_description("model", "model palette", "", false),
        "Switch the model for this session"
    );
    assert_eq!(
        format_slash_description("settings", "settings — alias of /config", "", false),
        "Open settings"
    );
    let custom = format_slash_description("custom", "do thing — fast", "", false);
    assert!(!custom.contains('—'));
    assert!(custom.starts_with('D'));
}

#[test]
fn composer_model_badge_carries_the_provider_icon_and_the_promo() {
    let promo = pled_harness_types::Promo {
        percent: 60,
        from_min: 22 * 60,
        to_min: 8 * 60,
        utc_offset_min: 480,
        note: String::new(),
    };
    let catalog = vec![
        ModelInfo {
            route: ModelRoute::new("alibaba-token-plan", "qwen3.8-flash"),
            promo: Some(promo.clone()),
            ..ModelInfo::default()
        },
        ModelInfo {
            route: ModelRoute::new("alibaba-token-plan", "qwen4-max"),
            ..ModelInfo::default()
        },
        ModelInfo {
            route: ModelRoute::new("homegrown", "m"),
            ..ModelInfo::default()
        },
    ];
    let mut providers = std::collections::BTreeMap::new();
    providers.insert(
        "homegrown".to_owned(),
        pled_harness_types::ProviderConfig {
            base_url: "https://api.deepseek.com/v1".to_owned(),
            ..Default::default()
        },
    );
    let badge = |provider: &str, model: &str| {
        composer_model_badge(
            Some(&ModelRoute::new(provider, model)),
            &catalog,
            &providers,
        )
    };
    assert_eq!(
        badge("alibaba-token-plan", "qwen3.8-flash"),
        (Some("qwen"), Some(promo))
    );
    assert_eq!(
        badge("alibaba-token-plan", "qwen4-max"),
        (Some("qwen"), None)
    );
    // A custom entry on a known host takes that host's icon, as in the picker.
    assert_eq!(badge("homegrown", "m"), (Some("deepseek"), None));
    // Nothing known: the neutral icon.
    assert_eq!(badge("nowhere", "x"), (None, None));
    assert_eq!(
        composer_model_badge(None, &catalog, &providers),
        (None, None)
    );
}
