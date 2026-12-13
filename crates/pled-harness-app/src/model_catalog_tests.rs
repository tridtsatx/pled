use pled_harness_types::{Effort, ModelInfo, ModelRoute, PriceStep, PriceSteps, Pricing};

use super::*;

fn model(efforts: Option<&[Effort]>) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("p", "m"),
        display_name: "m".to_string(),
        context_window: Some(200_000),
        supports_reasoning: true,
        supports_vision: false,
        supported_efforts: efforts.map(<[Effort]>::to_vec),
        pricing: None,
        ..Default::default()
    }
}

#[test]
fn cycling_forward_and_backward_skips_unaccepted_levels() {
    // medium and xhigh are missing, so `low` steps straight to `high`.
    let m = model(Some(&[Effort::Low, Effort::High, Effort::Max]));
    assert_eq!(next_effort(&m, Effort::Low), Some(Effort::High));
    assert_eq!(next_effort(&m, Effort::High), Some(Effort::Max));
    assert_eq!(prev_effort(&m, Effort::Max), Some(Effort::High));
    assert_eq!(prev_effort(&m, Effort::High), Some(Effort::Low));
}

/// Past the last accepted level the cycle comes back to the first *accepted*
/// one, not to the first rung of the ladder.
#[test]
fn cycling_wraps_to_the_first_accepted_level_not_the_first_rung() {
    let m = model(Some(&[Effort::Medium, Effort::Max]));
    assert_eq!(next_effort(&m, Effort::Max), Some(Effort::Medium));
    assert_eq!(prev_effort(&m, Effort::Medium), Some(Effort::Max));
}

/// `None` means the catalog enumerated nothing: every rung stays selectable.
#[test]
fn an_unknown_ladder_keeps_every_level() {
    let m = model(None);
    assert_eq!(accepted_efforts(&m), Effort::ALL.to_vec());
    assert_eq!(next_effort(&m, Effort::XHigh), Some(Effort::Max));
    assert_eq!(next_effort(&m, Effort::Max), Some(Effort::Low));
}

#[test]
fn a_model_that_accepts_nothing_cannot_cycle() {
    let m = model(Some(&[]));
    assert_eq!(next_effort(&m, Effort::Medium), None);
    assert_eq!(prev_effort(&m, Effort::Medium), None);
    assert_eq!(snap_effort(&m, Effort::Medium), None);
    assert!(accepted_efforts(&m).is_empty());
}

#[test]
fn snapping_prefers_the_nearest_level_below_then_the_lowest() {
    let m = model(Some(&[Effort::Low, Effort::High]));
    assert_eq!(snap_effort(&m, Effort::High), Some(Effort::High));
    assert_eq!(snap_effort(&m, Effort::Max), Some(Effort::High));
    assert_eq!(snap_effort(&m, Effort::Medium), Some(Effort::Low));
    let m = model(Some(&[Effort::High, Effort::Max]));
    assert_eq!(snap_effort(&m, Effort::Low), Some(Effort::High));
}

#[test]
fn fuzzy_matches_subsequences_and_ranks_runs_and_word_starts() {
    assert_eq!(fuzzy_score("xyz", "claude sonnet"), None);
    assert!(fuzzy_score("", "anything").is_some());
    // Letters that navigate elsewhere are plain text here.
    assert!(fuzzy_score("hjkl", "haiku jk lite").is_some());
    let run = fuzzy_score("son", "claude sonnet").unwrap_or(i32::MIN);
    let scattered = fuzzy_score("son", "sigma opus nano").unwrap_or(i32::MIN);
    assert!(
        run > scattered,
        "a contiguous word-start run beats a scatter"
    );
    let start = fuzzy_score("op", "opus").unwrap_or(i32::MIN);
    let middle = fuzzy_score("op", "zzoopp").unwrap_or(i32::MIN);
    assert!(start > middle);
    // Case and query whitespace do not matter.
    assert_eq!(
        fuzzy_score("Claude Son", "claude-sonnet"),
        fuzzy_score("claudeson", "claude-sonnet")
    );
}

#[test]
fn a_whole_word_beats_the_greedy_leftmost_letters() {
    // The first "n" of "Gemini" must not be picked: "Neon" is a whole word.
    let m = fuzzy_match("neon", "Gemini 4 Neon").expect("match");
    assert_eq!(m.chars, vec![9, 10, 11, 12]);
    let m = fuzzy_match("neon", "Orchestrator (Neon)").expect("match");
    assert_eq!(m.chars, vec![14, 15, 16, 17]);
}

#[test]
fn substring_prefers_a_word_start_over_the_earlier_mid_word_hit() {
    let m = fuzzy_match("son", "reason sonnet").expect("match");
    assert_eq!(m.chars, vec![7, 8, 9]);
}

#[test]
fn without_a_substring_the_best_alignment_wins_not_the_first() {
    // Leftmost greedy would take the "c" of "abc"; the word-start "c" of "cat" scores higher.
    let m = fuzzy_match("ct", "abc cat").expect("match");
    assert_eq!(m.chars, vec![4, 6]);
    assert_eq!(fuzzy_match("xyz", "claude sonnet"), None);
}

#[test]
fn match_indices_are_chars_not_bytes() {
    let m = fuzzy_match("нео", "Оркестратор (Нео)").expect("match");
    assert_eq!(m.chars, vec![13, 14, 15]);
    let m = fuzzy_match("ст", "Тест Стенд").expect("match");
    assert_eq!(m.chars, vec![5, 6]);
}

#[test]
fn labels_are_short_and_never_guess() {
    assert_eq!(ctx_label(Some(200_000)), "200k");
    assert_eq!(ctx_label(Some(1_048_576)), "1M");
    assert_eq!(ctx_label(Some(512)), "512");
    assert_eq!(ctx_label(None), "—");
    let price = |input_per_m, output_per_m| {
        price_label(Some(Pricing {
            input_per_m,
            output_per_m,
            cache_read_per_m: None,
            cache_write_per_m: None,
            ..Pricing::default()
        }))
    };
    assert_eq!(price(3.0, 15.0), "$3/15");
    assert_eq!(price(0.25, 1.5), "$0.25/1.5");
    assert_eq!(
        price_detail(Some(Pricing {
            input_per_m: 5.0,
            output_per_m: 25.0,
            cache_read_per_m: None,
            cache_write_per_m: None,
            ..Pricing::default()
        })),
        "$5 / $25 per M"
    );
    assert_eq!(price(0.0, 0.0), "free");
    assert_eq!(price_label(None), "—");
    // A prompt-length step shows in the detail line only; the row column stays short.
    let stepped = Pricing {
        input_per_m: 2.0,
        output_per_m: 10.0,
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 272_000,
            input_per_m: 4.0,
            output_per_m: 15.0,
            ..PriceStep::default()
        }]),
        ..Pricing::default()
    };
    assert_eq!(
        price_detail(Some(stepped)),
        "$2 / $10 per M → $4 / $15 above 272k"
    );
    assert_eq!(price_label(Some(stepped)), "$2/10");
    let mut m = model(None);
    assert_eq!(intelligence_label(&m, false), "");
    assert_eq!(speed_label(&m), "");
    m.intelligence = Some(57.6);
    m.tokens_per_sec = Some(93.4);
    assert_eq!(intelligence_label(&m, false), "✦ 58");
    assert_eq!(intelligence_label(&m, true), "iq 58");
    assert_eq!(speed_label(&m), "~93t/s");
    m.tokens_per_sec = Some(7.25);
    assert_eq!(speed_label(&m), "~7.2t/s");
    m.tokens_per_sec = Some(0.0);
    assert_eq!(speed_label(&m), "", "zero is unmeasured");
}

#[test]
fn the_capability_filter_cycles_and_keeps_by_capability() {
    assert_eq!(Capability::All.next(), Capability::Reasoning);
    assert_eq!(Capability::Vision.next(), Capability::All);
    let m = model(None);
    assert!(Capability::Reasoning.keeps(&m));
    assert!(!Capability::Vision.keeps(&m));
}

#[test]
fn kind_tabs_step_and_wrap() {
    use pled_harness_types::ModelKind;
    assert_eq!(step_kind(None, 1), Some(ModelKind::Chat));
    assert_eq!(step_kind(None, -1), Some(ModelKind::Other));
    assert_eq!(step_kind(Some(ModelKind::Other), 1), None);
    assert_eq!(kind_label(None), "all");
    assert_eq!(kind_label(Some(ModelKind::Stt)), "stt");
}

/// The strip offers only what the model accepts; a model without reasoning
/// control offers nothing.
#[test]
fn the_thinking_strip_lists_only_accepted_levels() {
    let m = model(Some(&[Effort::Low, Effort::High]));
    assert_eq!(strip_efforts(&m), vec![Effort::Low, Effort::High]);
    assert_eq!(strip_efforts(&model(None)), Effort::ALL.to_vec());
    let mut plain = model(None);
    plain.supports_reasoning = false;
    assert!(strip_efforts(&plain).is_empty());
    assert_eq!(effort_chip(Effort::Medium, false), "◑ med");
    assert_eq!(effort_chip(Effort::Medium, true), "med");
}

#[test]
fn a_window_smaller_than_the_context_overflows() {
    let mut m = model(None);
    m.context_window = Some(200_000);
    assert!(overflows(&m, 200_001));
    assert!(!overflows(&m, 200_000));
    m.context_window = None;
    assert!(
        !overflows(&m, u32::MAX),
        "an unknown window never overflows"
    );
}

#[test]
fn chat_selection_helpers_skip_embedding_and_other_non_chat_models() {
    use pled_harness_types::ModelKind;

    let embedding = ModelInfo {
        route: ModelRoute::new("openai", "text-embedding-3-small"),
        display_name: "Text Embedding 3 Small".to_string(),
        kind: ModelKind::Embedding,
        ..model(None)
    };
    let qwen_embed = ModelInfo {
        route: ModelRoute::new("openrouter", "qwen/qwen3-embedding-8b"),
        display_name: "Qwen3 Embedding 8B".to_string(),
        kind: ModelKind::Embedding,
        ..model(None)
    };
    let image = ModelInfo {
        route: ModelRoute::new("openai", "dall-e-3"),
        display_name: "DALL-E 3".to_string(),
        kind: ModelKind::Image,
        ..model(None)
    };
    let chat = ModelInfo {
        route: ModelRoute::new("openai", "gpt-5.5"),
        display_name: "GPT-5.5".to_string(),
        kind: ModelKind::Chat,
        ..model(None)
    };

    let catalog = vec![embedding.clone(), qwen_embed, image, chat.clone()];
    assert_eq!(
        first_chat_model(&catalog).map(|m| &m.route),
        Some(&chat.route)
    );
    assert_eq!(
        first_chat_model_matching(&catalog, |m| m.route.provider == "openrouter"),
        None
    );

    // Even if configured_default points at a known non-chat model, skip it and pick chat.
    let picked = pick_default_chat_route(&catalog, Some(&embedding.route), |provider| {
        provider == "openai"
    });
    assert_eq!(picked, Some(chat.route.clone()));

    // Catalog with only non-chat models yields None rather than an embedding route.
    let only_non_chat = vec![embedding];
    assert_eq!(first_chat_model(&only_non_chat), None);
    assert_eq!(
        pick_default_chat_route(&only_non_chat, None, |_| true),
        None
    );
}

#[test]
fn a_plan_reference_price_is_marked_and_an_api_price_is_not() {
    use pled_harness_types::PriceKind;
    let mut model = ModelInfo {
        pricing: Some(Pricing {
            input_per_m: 1.4,
            output_per_m: 4.4,
            ..Pricing::default()
        }),
        ..ModelInfo::default()
    };
    assert_eq!(model_price_label(&model), "$1.4/4.4");
    model.price_kind = PriceKind::PlanReference;
    assert_eq!(model_price_label(&model), "~$1.4/4.4");
    assert_eq!(model_price_detail(&model), "~$1.4 / $4.4 per M");
    model.pricing = None;
    assert_eq!(model_price_label(&model), "—", "nothing to mark");
}
