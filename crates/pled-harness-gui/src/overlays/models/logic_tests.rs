use std::collections::{HashMap, HashSet};

use pled_harness_types::{
    AuthState, Effort, ModelFlags, ModelInfo, ModelKind, ModelRoute, ModelTier, Pricing,
    ProviderAuthInfo,
};

use super::format::*;
use super::logic::*;
use super::types::*;

#[derive(Default)]
struct ModelSpec {
    ctx: Option<u32>,
    vision: bool,
    reasoning: bool,
    efforts: Option<Vec<Effort>>,
    pricing: Option<(f64, f64)>,
}

fn make_model(provider: &str, model: &str, display_name: &str, spec: ModelSpec) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: display_name.to_string(),
        context_window: spec.ctx,
        supports_reasoning: spec.reasoning,
        supports_vision: spec.vision,
        supported_efforts: spec.efforts,
        pricing: spec.pricing.map(|(input_per_m, output_per_m)| Pricing {
            input_per_m,
            output_per_m,
            cache_read_per_m: None,
            cache_write_per_m: None,
            ..Pricing::default()
        }),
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
    }
}

fn auth(id: &str, name: &str, kind: &str, state: AuthState) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_string(),
        display_name: name.to_string(),
        auth_kind: kind.to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    }
}

fn sample_input() -> ModelPickerInput {
    let opus = make_model(
        "anthropic",
        "claude-opus-5-5",
        "Opus 5.5",
        ModelSpec {
            ctx: Some(1_000_000),
            vision: true,
            reasoning: true,
            efforts: Some(vec![
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::XHigh,
                Effort::Max,
            ]),
            pricing: Some((5.0, 25.0)),
        },
    );
    let sonnet = make_model(
        "anthropic",
        "claude-sonnet-4-5",
        "Sonnet 4.5",
        ModelSpec {
            ctx: Some(1_000_000),
            vision: true,
            reasoning: true,
            efforts: Some(vec![Effort::Low, Effort::Medium, Effort::High]),
            pricing: Some((3.0, 15.0)),
        },
    );
    let flash = make_model(
        "bubna",
        "gemini-3.8-flash",
        "Gemini 3.8 Flash",
        ModelSpec {
            ctx: Some(1_000_000),
            vision: true,
            reasoning: true,
            efforts: Some(vec![Effort::Low, Effort::High]),
            pricing: Some((0.30, 2.50)),
        },
    );
    let local = make_model(
        "ollama",
        "qwen3.5",
        "Qwen 3.5",
        ModelSpec {
            ctx: Some(128_000),
            vision: false,
            reasoning: true,
            efforts: Some(vec![Effort::Low, Effort::High]),
            pricing: None,
        },
    );
    let google_unauthed = make_model(
        "google",
        "gemini-2.5-pro",
        "Gemini 2.5 Pro",
        ModelSpec {
            ctx: Some(1_000_000),
            vision: true,
            reasoning: true,
            efforts: None,
            pricing: Some((1.25, 10.0)),
        },
    );

    let (mut opus, mut sonnet, mut flash, mut local) = (opus, sonnet, flash, local);
    opus.tier = Some(ModelTier::Frontier);
    sonnet.tier = Some(ModelTier::Frontier);
    flash.tier = Some(ModelTier::Flash);
    local.tier = Some(ModelTier::Flash);

    let mut image_model = make_model(
        "openai",
        "gpt-image-1",
        "GPT Image 1",
        ModelSpec {
            ctx: Some(32_000),
            vision: true,
            reasoning: false,
            efforts: Some(vec![]),
            pricing: Some((5.0, 40.0)),
        },
    );
    image_model.kind = ModelKind::Image;

    let mut flags = HashMap::new();
    flags.insert(
        "anthropic/claude-opus-5-5".to_string(),
        ModelFlags {
            favorite: true,
            zdr_capable: true,
        },
    );
    flags.insert(
        "bubna/gemini-3.8-flash".to_string(),
        ModelFlags {
            favorite: true,
            zdr_capable: false,
        },
    );

    let mut benchmarks = HashMap::new();
    benchmarks.insert(
        "anthropic/claude-opus-5-5".to_string(),
        ModelBenchmarks {
            coding_index: Some(71.0),
            intelligence_index: Some(74.0),
            agentic_index: Some(69.0),
            ranks: Some(BenchmarkRanks {
                coding: Some(1),
                intelligence: Some(1),
                agentic: Some(1),
            }),
            output_tps: Some(62.0),
            ttft_s: Some(1.9),
            blended_price: Some(10.0),
            source_date: Some("1 Dec 2026".to_string()),
        },
    );
    benchmarks.insert(
        "claude-sonnet-4-5".to_string(),
        ModelBenchmarks {
            coding_index: Some(63.0),
            intelligence_index: Some(66.0),
            agentic_index: Some(61.0),
            ranks: Some(BenchmarkRanks {
                coding: Some(2),
                intelligence: Some(2),
                agentic: Some(2),
            }),
            output_tps: Some(78.0),
            ttft_s: Some(1.2),
            blended_price: Some(6.0),
            source_date: Some("1 Dec 2026".to_string()),
        },
    );
    benchmarks.insert(
        "bubna/gemini-3.8-flash".to_string(),
        ModelBenchmarks {
            coding_index: Some(57.0),
            intelligence_index: Some(63.0),
            agentic_index: Some(52.0),
            ranks: None,
            output_tps: Some(230.0),
            ttft_s: Some(0.4),
            blended_price: Some(0.85),
            source_date: Some("Artificial Analysis · 1 Dec 2026".to_string()),
        },
    );

    ModelPickerInput {
        models: vec![opus, sonnet, flash, local, google_unauthed, image_model],
        flags,
        recent_models: vec![
            "bubna/gemini-3.8-flash".to_string(),
            "anthropic/claude-opus-5-5".to_string(),
        ],
        auth_providers: vec![
            auth("anthropic", "Anthropic", "oauth", AuthState::Configured),
            auth("bubna", "bubna", "api_key", AuthState::Configured),
            auth("ollama", "Ollama (local)", "local", AuthState::Configured),
            auth("openai", "OpenAI", "api_key", AuthState::Configured),
            auth("google", "Google", "oauth", AuthState::NotConfigured),
        ],
        provider_icons: Default::default(),
        transport_rate_limits: std::collections::BTreeMap::new(),
        benchmarks,
        current_model: Some(ModelRoute::new("anthropic", "claude-opus-5-5")),
        current_fusion: None,
        current_effort: Effort::High,
        context_tokens: 182_000,
        initial_query: None,
        initial_scope: None,
        initial_kind: None,
        view: Default::default(),
        zdr_only: false,
        strict_zdr: false,
        list_health: Default::default(),
    }
}

#[test]
fn filtering_handles_frontier_flash_vision_fits_context_kind_and_zdr() {
    let mut input = sample_input();
    let empty_filters = HashSet::new();

    // All signed-in models (google is NotConfigured so excluded from All).
    let all = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &empty_filters,
        None,
        ModelSort::Provider,
    );
    assert_eq!(all.rows.len(), 5);
    assert_eq!(all.all_count, 5);
    assert_eq!(all.recent_count, 2);
    assert_eq!(all.favourites_count, 2);

    // Frontier pill keeps Opus, Sonnet, and Image model (not Flash).
    let frontier_filters = HashSet::from([ModelFilter::Frontier]);
    let frontier = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &frontier_filters,
        Some(ModelKind::Chat),
        ModelSort::Provider,
    );
    let ids: Vec<&str> = frontier
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(ids, vec!["claude-opus-5-5", "claude-sonnet-4-5"]);

    // Flash pill keeps Gemini 3.8 Flash and Qwen 3.5.
    let flash_filters = HashSet::from([ModelFilter::Flash]);
    let flash = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &flash_filters,
        None,
        ModelSort::Provider,
    );
    let ids: Vec<&str> = flash
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(ids, vec!["gemini-3.8-flash", "qwen3.5"]);

    // FitsContext with 182k drops 128k Qwen and 32k GPT Image 1.
    let fits_filters = HashSet::from([ModelFilter::FitsContext]);
    let fits = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &fits_filters,
        None,
        ModelSort::Provider,
    );
    assert_eq!(fits.rows.len(), 3);
    assert!(fits.rows.iter().all(|r| r.fits_context));

    // Vision + Flash keeps only Gemini 3.8 Flash.
    let combined = HashSet::from([ModelFilter::Flash, ModelFilter::Vision]);
    let vis_flash = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &combined,
        None,
        ModelSort::Provider,
    );
    assert_eq!(vis_flash.rows.len(), 1);
    assert_eq!(vis_flash.rows[0].model.route.model, "gemini-3.8-flash");

    // Kind filter selects Image models only.
    let images = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &empty_filters,
        Some(ModelKind::Image),
        ModelSort::Provider,
    );
    assert_eq!(images.rows.len(), 1);
    assert_eq!(images.rows[0].model.route.model, "gpt-image-1");

    // ZDR-only filters down to models flagged zdr_capable.
    input.zdr_only = true;
    let zdr = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &empty_filters,
        None,
        ModelSort::Provider,
    );
    assert_eq!(zdr.rows.len(), 1);
    assert_eq!(zdr.rows[0].model.route.model, "claude-opus-5-5");
}

#[test]
fn sorting_covers_provider_coding_intelligence_speed_price_and_query_override() {
    let mut input = sample_input();
    // Give Qwen catalog intelligence without AA benchmark entry to test fallback sorting.
    input.models[3].intelligence = Some(49.0);
    input.models[3].tokens_per_sec = Some(150.0);

    let filters = HashSet::new();

    // Coding sort: Opus (71) -> Sonnet (63) -> Flash (57) -> unbenchmarked models.
    let by_coding = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &filters,
        Some(ModelKind::Chat),
        ModelSort::Coding,
    );
    let coding_ids: Vec<&str> = by_coding
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(
        coding_ids,
        vec![
            "claude-opus-5-5",
            "claude-sonnet-4-5",
            "gemini-3.8-flash",
            "qwen3.5"
        ]
    );

    // Intelligence sort: 74 -> 66 -> 63 -> 49 (catalog fallback).
    let by_intel = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &filters,
        Some(ModelKind::Chat),
        ModelSort::Intelligence,
    );
    let intel_ids: Vec<&str> = by_intel
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(
        intel_ids,
        vec![
            "claude-opus-5-5",
            "claude-sonnet-4-5",
            "gemini-3.8-flash",
            "qwen3.5"
        ]
    );

    // Speed sort: Flash (230) -> Qwen (150 fallback) -> Sonnet (78) -> Opus (62).
    let by_speed = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &filters,
        Some(ModelKind::Chat),
        ModelSort::Speed,
    );
    let speed_ids: Vec<&str> = by_speed
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(
        speed_ids,
        vec![
            "gemini-3.8-flash",
            "qwen3.5",
            "claude-sonnet-4-5",
            "claude-opus-5-5"
        ]
    );

    // Price sort ascending: local Qwen ($0) -> Flash ($0.85) -> Sonnet ($6.00) -> Opus ($10.00).
    let by_price = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &filters,
        Some(ModelKind::Chat),
        ModelSort::Price,
    );
    let price_ids: Vec<&str> = by_price
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(
        price_ids,
        vec![
            "qwen3.5",
            "gemini-3.8-flash",
            "claude-sonnet-4-5",
            "claude-opus-5-5"
        ]
    );

    // Query active overrides sort to rank by fuzzy score descending.
    let searched = build_catalog_snapshot(
        &input,
        "sonnet",
        &ModelScope::All,
        &filters,
        Some(ModelKind::Chat),
        ModelSort::Price,
    );
    assert_eq!(searched.rows.len(), 1);
    assert_eq!(searched.rows[0].model.route.model, "claude-sonnet-4-5");
}

#[test]
fn scope_membership_and_cycling_respect_auth_recents_and_favourites() {
    let input = sample_input();
    let filters = HashSet::new();

    // Recent preserves MRU order under Provider sort.
    let recent = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::Recent,
        &filters,
        None,
        ModelSort::Provider,
    );
    let recent_ids: Vec<&str> = recent
        .rows
        .iter()
        .map(|r| r.model.route.model.as_str())
        .collect();
    assert_eq!(recent_ids, vec!["gemini-3.8-flash", "claude-opus-5-5"]);

    // Favourites shows only favorited signed-in models.
    let favs = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::Favourites,
        &filters,
        None,
        ModelSort::Provider,
    );
    assert_eq!(favs.rows.len(), 2);

    // Provider scope lists only that provider's models.
    let anthropic = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::Provider("anthropic".to_string()),
        &filters,
        None,
        ModelSort::Provider,
    );
    assert_eq!(anthropic.rows.len(), 2);
    assert!(
        anthropic
            .rows
            .iter()
            .all(|r| r.model.route.provider == "anthropic")
    );

    // Signed-out providers stay unlisted and are excluded from Tab cycle.
    assert!(
        recent
            .providers
            .iter()
            .any(|p| p.id == "google" && !p.signed_in && !p.is_listed())
    );

    let next_from_recent = step_scope(&ModelScope::Recent, &recent.providers, 1);
    assert_eq!(next_from_recent, ModelScope::Favourites);

    let prev_from_recent = step_scope(&ModelScope::Recent, &recent.providers, -1);
    assert_eq!(prev_from_recent, ModelScope::Provider("openai".to_string()));

    let next_from_last = step_scope(
        &ModelScope::Provider("openai".to_string()),
        &recent.providers,
        1,
    );
    assert_eq!(next_from_last, ModelScope::Recent);
}

#[test]
fn effort_clamping_and_stepping_only_use_supported_levels() {
    let restricted = make_model(
        "kimi",
        "kimi-k3",
        "Kimi K3",
        ModelSpec {
            ctx: Some(256_000),
            vision: false,
            reasoning: true,
            efforts: Some(vec![Effort::Low, Effort::High, Effort::Max]),
            pricing: None,
        },
    );
    assert_eq!(
        clamp_effort_for_model(&restricted, Effort::Medium),
        Some(Effort::Low)
    );
    assert_eq!(
        clamp_effort_for_model(&restricted, Effort::XHigh),
        Some(Effort::High)
    );
    assert_eq!(
        step_effort_for_model(&restricted, Effort::Low, true),
        Some(Effort::High)
    );
    assert_eq!(
        step_effort_for_model(&restricted, Effort::Max, true),
        Some(Effort::Low)
    );
    assert_eq!(
        step_effort_for_model(&restricted, Effort::Low, false),
        Some(Effort::Max)
    );
    assert_eq!(effort_levels_for_model(&restricted).len(), 3);

    let no_reasoning = make_model(
        "openai",
        "gpt-image-1",
        "GPT Image 1",
        ModelSpec {
            ctx: Some(32_000),
            vision: true,
            reasoning: false,
            efforts: None,
            pricing: None,
        },
    );
    assert_eq!(clamp_effort_for_model(&no_reasoning, Effort::High), None);
    assert_eq!(
        step_effort_for_model(&no_reasoning, Effort::High, true),
        None
    );
    assert!(effort_levels_for_model(&no_reasoning).is_empty());

    let empty_efforts = make_model(
        "a",
        "b",
        "B",
        ModelSpec {
            ctx: Some(128_000),
            vision: false,
            reasoning: true,
            efforts: Some(Vec::new()),
            pricing: None,
        },
    );
    assert_eq!(clamp_effort_for_model(&empty_efforts, Effort::Medium), None);

    assert_eq!(pretty_effort_name(Effort::High), "High");
    assert_eq!(pretty_effort_name(Effort::XHigh), "xHigh");
}

#[test]
fn fits_context_and_log_bar_fraction_match_boundaries() {
    let model_200k = make_model(
        "p",
        "m",
        "M",
        ModelSpec {
            ctx: Some(200_000),
            vision: false,
            reasoning: true,
            efforts: None,
            pricing: None,
        },
    );
    assert!(fits_context(&model_200k, 182_000));
    assert!(fits_context(&model_200k, 200_000));
    assert!(!fits_context(&model_200k, 200_001));

    let unknown_ctx = make_model(
        "p",
        "u",
        "U",
        ModelSpec {
            ctx: None,
            vision: false,
            reasoning: true,
            efforts: None,
            pricing: None,
        },
    );
    assert!(fits_context(&unknown_ctx, u32::MAX));

    assert_eq!(context_bar_fraction(0), 0.0);
    assert!((context_bar_fraction(32_000) - 0.0).abs() < 0.001);
    assert!((context_bar_fraction(1_000_000) - 1.0).abs() < 0.001);
    assert!(context_bar_fraction(182_000) > context_bar_fraction(128_000));
    assert!(context_bar_fraction(400_000) > context_bar_fraction(182_000));
}

#[test]
fn fuzzy_highlight_ranges_merge_runs_respect_utf8_and_preserve_scoring() {
    // Empty/whitespace query matches with no highlight ranges.
    assert_eq!(fuzzy_match_ranges("", "Opus 5.5"), Some((0, Vec::new())));
    assert_eq!(fuzzy_match_ranges("   ", "Opus 5.5"), Some((0, Vec::new())));

    // Consecutive run merges into one range.
    let (score, ranges) = fuzzy_match_ranges("opus", "Claude Opus 5.5").expect("matches");
    assert!(score > 0);
    assert_eq!(ranges, vec![7..11]);

    // Case-insensitive + whitespace-stripped query across multiple segments.
    let (_, ranges) = fuzzy_match_ranges("cl op 5", "Claude Opus 5.5").expect("matches");
    assert_eq!(ranges, vec![0..2, 7..9, 12..13]);

    // Non-matching query returns None.
    assert_eq!(fuzzy_match_ranges("xyz", "Claude Opus 5.5"), None);

    // Multi-byte UTF-8 text produces valid char-boundary byte ranges.
    let utf8_text = "Модель Café 5";
    let (_, utf8_ranges) = fuzzy_match_ranges("мдcf5", utf8_text).expect("matches");
    for r in &utf8_ranges {
        assert!(utf8_text.is_char_boundary(r.start));
        assert!(utf8_text.is_char_boundary(r.end));
        assert!(r.start < r.end);
    }
    assert_eq!(&utf8_text[utf8_ranges[0].clone()], "М");
    assert_eq!(&utf8_text[utf8_ranges[1].clone()], "д");
}

#[test]
fn benchmarks_lookup_hides_empty_entries_and_formats_pretty_names() {
    let mut map = HashMap::new();
    map.insert("empty-model".to_string(), ModelBenchmarks::default());
    map.insert(
        "claude-opus-5-5".to_string(),
        ModelBenchmarks {
            coding_index: Some(71.0),
            ..Default::default()
        },
    );

    let empty_m = make_model(
        "p",
        "empty-model",
        "",
        ModelSpec {
            ctx: None,
            vision: false,
            reasoning: false,
            efforts: None,
            pricing: None,
        },
    );
    assert!(lookup_benchmarks(&map, &empty_m).is_none());

    // Canonical id match works across dated/tag variants.
    let opus_variant = make_model(
        "openrouter",
        "anthropic/claude-opus-5.5-20260101:batch",
        "anthropic/claude-opus-5.5",
        ModelSpec {
            ctx: None,
            vision: true,
            reasoning: true,
            efforts: None,
            pricing: None,
        },
    );
    assert!(lookup_benchmarks(&map, &opus_variant).is_some());
    assert_eq!(pretty_model_name(&opus_variant), "Claude Opus 5.5");

    let custom = make_model(
        "p",
        "m",
        "Opus 5.5",
        ModelSpec {
            ctx: None,
            vision: false,
            reasoning: true,
            efforts: None,
            pricing: None,
        },
    );
    assert_eq!(pretty_model_name(&custom), "Opus 5.5");

    // Formatting helpers.
    assert_eq!(format_blended_price(10.0), "$10.00");
    assert_eq!(format_blended_price(0.0), "free");
    assert_eq!(format_tps(62.4), "62 tok/s");
    assert_eq!(format_tps(7.25), "7.2 tok/s");
    assert_eq!(format_ttft(1.9), "1.9 s");
    assert_eq!(
        format_source_attribution(Some("1 Dec 2026")),
        "Artificial Analysis · 1 Dec 2026"
    );
    assert_eq!(
        format_source_attribution(Some("Artificial Analysis · 1 Dec 2026")),
        "Artificial Analysis · 1 Dec 2026"
    );
}

#[test]
fn selection_stepping_wraps_and_resolves_fallback() {
    let input = sample_input();
    let snap = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &HashSet::new(),
        Some(ModelKind::Chat),
        ModelSort::Coding,
    );
    let first = &snap.rows[0].model.route;
    let last = &snap.rows[snap.rows.len() - 1].model.route;

    assert_eq!(
        step_selection(Some(first), &snap.rows, -1).as_ref(),
        Some(last)
    );
    assert_eq!(
        step_selection(Some(last), &snap.rows, 1).as_ref(),
        Some(first)
    );
    assert_eq!(resolve_selection(None, &snap.rows), Some(0));
    assert_eq!(
        resolve_selection(Some(&ModelRoute::new("missing", "x")), &snap.rows),
        Some(0)
    );
}

fn assert_valid_highlights(text: &str, ranges: &[std::ops::Range<usize>], context: &str) {
    let mut prev_end = 0usize;
    for r in ranges {
        assert!(
            r.start < r.end,
            "{context}: empty/inverted range {r:?} for {text:?}"
        );
        assert!(
            r.end <= text.len(),
            "{context}: range {r:?} out of bounds (len {}) for {text:?}",
            text.len()
        );
        assert!(
            text.is_char_boundary(r.start) && text.is_char_boundary(r.end),
            "{context}: range {r:?} not on char boundary for {text:?}"
        );
        assert!(
            r.start >= prev_end,
            "{context}: overlapping/unsorted range {r:?} after {prev_end} for {text:?}"
        );
        prev_end = r.end;
    }
}

#[test]
fn sanitize_highlight_ranges_and_row_route_label_handle_adversarial_inputs() {
    use crate::overlays::common::sanitize_highlight_ranges;

    use super::render_row::row_route_label;

    let cyr = "Модель 🚀";
    // Unsorted, overlapping, mid-char, out-of-bounds, and empty ranges.
    let clean = sanitize_highlight_ranges(cyr, &[14..99, 5..5, 1..5, 4..9]);
    assert_valid_highlights(cyr, &clean, "sanitize_highlight_ranges");

    // Non-ASCII model with matching prefix shifts safely to valid char boundaries.
    let input = ModelPickerInput {
        models: vec![make_model(
            "prov",
            "Модель-İ",
            "Модель İstanbul",
            ModelSpec {
                ctx: Some(128_000),
                vision: false,
                reasoning: true,
                efforts: None,
                pricing: None,
            },
        )],
        ..ModelPickerInput::default()
    };
    let snap = build_catalog_snapshot(
        &input,
        "мод",
        &ModelScope::All,
        &HashSet::new(),
        None,
        ModelSort::Provider,
    );
    assert_eq!(snap.rows.len(), 1);
    let (label_with, hl_with) = row_route_label(&snap.rows[0], true);
    assert_valid_highlights(&label_with, &hl_with, "row_route_label(true)");
    let (label_without, hl_without) = row_route_label(&snap.rows[0], false);
    assert_eq!(label_without, "Модель-İ");
    assert_valid_highlights(&label_without, &hl_without, "row_route_label(false)");

    // Mismatched route_key must not produce out-of-bounds shifted highlights.
    let mut bad_row = snap.rows[0].clone();
    bad_row.route_key = "different/key".to_owned();
    bad_row.id_highlights = vec![0..5, 6..13];
    let (label_bad, hl_bad) = row_route_label(&bad_row, false);
    assert_valid_highlights(&label_bad, &hl_bad, "mismatched route_key");
    assert!(hl_bad.is_empty());
}

#[test]
fn catalog_snapshot_queries_produce_valid_highlights_and_selections() {
    use super::render_row::row_route_label;

    let mut input = sample_input();
    // Add Cyrillic, Turkish dotted 'İ' (multi-char lowercase expansion), and German 'ß' models.
    input.models.push(make_model(
        "local",
        "модель-истанбул",
        "Модель İstanbul ß",
        ModelSpec {
            ctx: Some(128_000),
            vision: true,
            reasoning: true,
            efforts: Some(vec![Effort::Low, Effort::High]),
            pricing: None,
        },
    ));
    input.models.push(make_model(
        "openrouter",
        "İ-turbo/v2",
        "İ Turbo v2",
        ModelSpec {
            ctx: Some(64_000),
            vision: false,
            reasoning: false,
            efforts: None,
            pricing: Some((0.5, 1.5)),
        },
    ));

    let queries = [
        "",
        " ",
        "a",
        "g",
        "opus",
        "claude",
        "anthropic",
        "openai/gpt",
        "flash",
        "frontier",
        "мод",
        "МОДЕЛЬ",
        "Кириллица",
        "İ",
        "i",
        "istanbul",
        "ß",
        "this-query-is-much-longer-than-any-model-name-or-provider-in-the-entire-catalog",
    ];
    let scopes = [
        ModelScope::All,
        ModelScope::Recent,
        ModelScope::Favourites,
        ModelScope::Provider("anthropic".to_owned()),
        ModelScope::Provider("local".to_owned()),
    ];

    let mut selected = input.current_model.clone();
    for scope in &scopes {
        for query in &queries {
            let snap = build_catalog_snapshot(
                &input,
                query,
                scope,
                &HashSet::new(),
                None,
                ModelSort::Coding,
            );
            let sel_ix = resolve_selection(selected.as_ref(), &snap.rows);
            if snap.rows.is_empty() {
                assert_eq!(sel_ix, None, "empty rows must yield None selection");
            } else {
                let ix = sel_ix.expect("non-empty rows must yield valid selection");
                assert!(ix < snap.rows.len());
                selected = Some(snap.rows[ix].model.route.clone());
            }

            for row in &snap.rows {
                assert_valid_highlights(
                    &row.pretty_name,
                    &row.name_highlights,
                    &format!("name query={query:?} scope={scope:?}"),
                );
                assert_valid_highlights(
                    &row.route_key,
                    &row.id_highlights,
                    &format!("id query={query:?} scope={scope:?}"),
                );
                for show_prefix in [true, false] {
                    let (display_id, shifted) = row_route_label(row, show_prefix);
                    assert_valid_highlights(
                        &display_id,
                        &shifted,
                        &format!("row_route_label({show_prefix}) query={query:?} scope={scope:?}"),
                    );
                }
            }
        }
    }
}

#[test]
fn transport_models_and_providers_carry_cli_marker_and_cli_auth_label() {
    let input = ModelPickerInput {
        models: vec![
            ModelInfo {
                route: ModelRoute::new("claude-sub", "claude-sonnet-4-6"),
                display_name: "Claude Sonnet 4.6".to_owned(),
                context_window: Some(1_000_000),
                supports_reasoning: true,
                supported_efforts: Some(vec![Effort::Low, Effort::Medium, Effort::High]),
                kind: ModelKind::Chat,
                ..ModelInfo::default()
            },
            ModelInfo {
                route: ModelRoute::new("openai", "gpt-5.2"),
                display_name: "GPT-5.2".to_owned(),
                context_window: Some(400_000),
                supports_reasoning: true,
                kind: ModelKind::Chat,
                ..ModelInfo::default()
            },
        ],
        auth_providers: vec![
            ProviderAuthInfo {
                id: "claude-sub".to_owned(),
                display_name: "Claude subscription (Claude Code)".to_owned(),
                auth_kind: "external_cli".to_owned(),
                detail: "Claude Code 2.1.326 · claude.ai".to_owned(),
                recommended: false,
                state: AuthState::Configured,
                accounts: Vec::new(),
                active: None,
            },
            ProviderAuthInfo {
                id: "openai".to_owned(),
                display_name: "OpenAI".to_owned(),
                auth_kind: "oauth".to_owned(),
                detail: "ChatGPT OAuth".to_owned(),
                recommended: true,
                state: AuthState::Configured,
                accounts: Vec::new(),
                active: Some("user@example.com".to_owned()),
            },
        ],
        ..ModelPickerInput::default()
    };

    let snap = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &HashSet::new(),
        None,
        ModelSort::Provider,
    );

    let claude_row = snap
        .rows
        .iter()
        .find(|r| r.model.route.provider == "claude-sub")
        .expect("claude-sub row");
    assert!(claude_row.is_transport);
    let openai_row = snap
        .rows
        .iter()
        .find(|r| r.model.route.provider == "openai")
        .expect("openai row");
    assert!(!openai_row.is_transport);

    let claude_prov = snap
        .providers
        .iter()
        .find(|p| p.id == "claude-sub")
        .expect("claude-sub provider entry");
    assert!(claude_prov.is_transport);
    assert_eq!(claude_prov.auth_label, "Claude Code 2.1.326 · claude.ai");
}

#[test]
fn a_measured_speed_wins_the_speed_sort_over_published_figures() {
    let mut input = sample_input();
    let opus = input
        .models
        .iter_mut()
        .find(|m| m.route.model == "claude-opus-5-5")
        .unwrap();
    opus.measured_tps = Some(500.0);
    let by_speed = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &HashSet::new(),
        Some(ModelKind::Chat),
        ModelSort::Speed,
    );
    assert_eq!(by_speed.rows[0].model.route.model, "claude-opus-5-5");
    let row = &by_speed.rows[0];
    assert_eq!(
        effective_speed(&row.model, row.benchmarks.as_ref()),
        Some(500.0)
    );
}

fn snapshot_ids(input: &ModelPickerInput, filters: &[ModelFilter]) -> Vec<String> {
    build_catalog_snapshot(
        input,
        "",
        &ModelScope::All,
        &filters.iter().copied().collect(),
        None,
        ModelSort::Provider,
    )
    .rows
    .iter()
    .map(|r| r.model.route.model.clone())
    .collect()
}

/// The owner's cases: a name that merely contains `mini`/`fast`/`qwen` says nothing,
/// the daemon's tier does; a tier pill matches its tier only.
#[test]
fn tier_pills_follow_the_daemons_tier_not_the_name() {
    let mut input = sample_input();
    let mut neon = make_model(
        "bubna",
        "gemini-4-neon",
        "Gemini 4 Neon",
        Default::default(),
    );
    neon.tier = Some(ModelTier::Frontier);
    let mut sol_fast = make_model(
        "bubna",
        "gpt-6-2-sol-priority",
        "GPT-6.2 Sol Thinking Fast",
        Default::default(),
    );
    sol_fast.tier = Some(ModelTier::Frontier);
    let mut nano = make_model("bubna", "tiny", "Tiny", Default::default());
    nano.tier = Some(ModelTier::Nano);
    let unrated = make_model("bubna", "mystery", "Mystery", Default::default());
    input.models.extend([neon, sol_fast, nano, unrated]);

    let frontier = snapshot_ids(&input, &[ModelFilter::Frontier]);
    assert!(frontier.contains(&"gemini-4-neon".to_string()));
    assert!(frontier.contains(&"gpt-6-2-sol-priority".to_string()));
    assert!(
        !frontier.contains(&"mystery".to_string()),
        "unrated is no tier"
    );
    assert_eq!(snapshot_ids(&input, &[ModelFilter::Nano]), ["tiny"]);
    assert!(snapshot_ids(&input, &[ModelFilter::Standard]).is_empty());
}

#[test]
fn the_zdr_pill_and_strict_mode_use_what_the_catalogs_say() {
    let mut input = sample_input();
    let mut stated = make_model("bubna", "stated-zdr", "Stated", Default::default());
    stated.privacy.zdr = Some(true);
    input.models.push(stated);

    // Opus carries only the user's flag; Stated carries the catalog's statement.
    let pill = snapshot_ids(&input, &[ModelFilter::Zdr]);
    assert_eq!(pill, ["claude-opus-5-5", "stated-zdr"]);
    input.strict_zdr = true;
    assert_eq!(snapshot_ids(&input, &[ModelFilter::Zdr]), ["stated-zdr"]);
    input.zdr_only = true;
    assert_eq!(snapshot_ids(&input, &[]), ["stated-zdr"]);
}

#[test]
fn denied_policy_cannot_be_overridden_by_a_mark_or_tier_filter() {
    let mut input = sample_input();
    input.models[0].privacy.zdr = Some(false);
    assert!(
        snapshot_ids(&input, &[]).contains(&"claude-opus-5-5".to_string()),
        "Off does not hide denied models"
    );
    let rows = build_catalog_snapshot(
        &input,
        "",
        &ModelScope::All,
        &HashSet::new(),
        None,
        ModelSort::Provider,
    )
    .rows;
    assert!(
        !rows
            .iter()
            .find(|row| row.model.route.model == "claude-opus-5-5")
            .unwrap()
            .is_zdr
    );
    assert!(snapshot_ids(&input, &[ModelFilter::Zdr, ModelFilter::Frontier]).is_empty());
    input.zdr_only = true;
    assert!(snapshot_ids(&input, &[ModelFilter::Frontier]).is_empty());

    input.models[0].privacy.zdr = None;
    assert_eq!(
        snapshot_ids(&input, &[ModelFilter::Frontier]),
        ["claude-opus-5-5"]
    );
    input.strict_zdr = true;
    assert!(snapshot_ids(&input, &[ModelFilter::Frontier]).is_empty());
    input.zdr_only = false;
    assert!(
        snapshot_ids(&input, &[]).is_empty(),
        "strict privacy is itself a restriction"
    );
    input.models[0].privacy.zdr = Some(true);
    assert_eq!(
        snapshot_ids(&input, &[ModelFilter::Frontier]),
        ["claude-opus-5-5"]
    );

    input.models[0].tier = Some(ModelTier::Flash);
    assert!(snapshot_ids(&input, &[ModelFilter::Frontier]).is_empty());
    assert_eq!(
        snapshot_ids(&input, &[ModelFilter::Flash]),
        ["claude-opus-5-5"]
    );
}

#[test]
fn plan_usage_reads_as_the_owner_wrote_it() {
    let mut model = make_model("opencode-go", "m", "M", Default::default());
    model.privacy.plan_usage = [
        ("go".to_string(), 100),
        ("go-plus".to_string(), 200),
        ("go-teams".to_string(), 105),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        super::render_detail_stats::plan_quota_text(&model).as_deref(),
        Some("Go 100/mo · Go+ 200 · Teams 105")
    );
}

#[test]
fn query_ranks_model_name_matches_above_provider_matches() {
    let mut input = sample_input();
    input.models = vec![
        make_model("qwen", "auto", "Auto", ModelSpec::default()),
        make_model("qwen", "glm-5.2", "GLM-5.2", ModelSpec::default()),
        make_model("ollama", "qwen3.5", "Qwen 3.5", ModelSpec::default()),
        make_model("openai", "qwen3-coder", "Coder", ModelSpec::default()),
    ];
    input
        .auth_providers
        .push(auth("qwen", "Qwen", "oauth", AuthState::Configured));

    let searched = build_catalog_snapshot(
        &input,
        "qwen",
        &ModelScope::All,
        &HashSet::new(),
        None,
        ModelSort::Provider,
    );
    let routes: Vec<String> = searched
        .rows
        .iter()
        .map(|r| r.model.route.to_string())
        .collect();
    assert_eq!(routes.len(), 4);
    let mut model_hits = routes[..2].to_vec();
    model_hits.sort();
    assert_eq!(model_hits, ["ollama/qwen3.5", "openai/qwen3-coder"]);
}

#[test]
fn format_price_short_opt_hides_missing_remote_price() {
    let remote_unpriced = make_model("alibaba-token-plan", "auto", "Auto", ModelSpec::default());
    assert_eq!(format_price_short_opt(&remote_unpriced, false), None);
    assert!(format_price_short_opt(&remote_unpriced, true).is_some());

    let mut remote_priced = make_model("openai", "gpt-5", "GPT-5", ModelSpec::default());
    remote_priced.pricing = Some(pled_harness_types::Pricing {
        input_per_m: 1.0,
        output_per_m: 4.0,
        ..Default::default()
    });
    assert_eq!(
        format_price_short_opt(&remote_priced, false).as_deref(),
        Some("$1/4")
    );
}
