use pled_harness_types::{ModelInfo, ModelKind, ModelRoute, ModelTier, Pricing};

use super::*;

fn model(provider: &str, id: &str, intel: Option<f32>) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        intelligence: intel,
        ..ModelInfo::default()
    }
}

fn priced(mut info: ModelInfo, output: f64) -> ModelInfo {
    info.pricing = Some(Pricing {
        input_per_m: output / 4.0,
        output_per_m: output,
        cache_read_per_m: None,
        cache_write_per_m: None,
        ..Pricing::default()
    });
    info
}

#[test]
fn intelligence_decides_not_the_name() {
    // `gemini` contains `mini` and `fast` is a word of a lane, neither is a size.
    assert_eq!(
        rate(&model("a", "gemini-4-neon", Some(62.0))),
        Some(ModelTier::Frontier)
    );
    assert_eq!(
        rate(&model("a", "qwen3.8-max", Some(48.0))),
        Some(ModelTier::Frontier)
    );
    assert_eq!(
        rate(&model("a", "gpt-oss-120b", Some(33.0))),
        Some(ModelTier::Standard)
    );
    assert_eq!(
        rate(&model("a", "some-model", Some(20.0))),
        Some(ModelTier::Flash)
    );
    assert_eq!(
        rate(&model("a", "tiny-chat", Some(5.0))),
        Some(ModelTier::Nano)
    );
}

#[test]
fn family_words_force_or_cap() {
    assert_eq!(
        rate(&model("a", "gpt-5-nano", Some(40.0))),
        Some(ModelTier::Nano)
    );
    assert_eq!(
        rate(&model("a", "gemini-3.5-flash-lite", Some(22.0))),
        Some(ModelTier::Nano)
    );
    // A vendor's cheaper line is never frontier, however well it scores.
    assert_eq!(
        rate(&model("a", "gemini-3.8-flash", Some(58.7))),
        Some(ModelTier::Standard)
    );
    assert_eq!(
        rate(&model("a", "claude-haiku-5-5", Some(46.0))),
        Some(ModelTier::Flash)
    );
}

#[test]
fn an_unrated_model_is_placed_by_price_and_a_small_window_caps_it() {
    assert_eq!(
        rate(&priced(model("a", "x", None), 15.0)),
        Some(ModelTier::Frontier)
    );
    assert_eq!(
        rate(&priced(model("a", "x", None), 0.6)),
        Some(ModelTier::Flash)
    );
    assert_eq!(rate(&model("a", "x", None)), None);
    let mut small = model("a", "x", Some(60.0));
    small.context_window = Some(32_000);
    assert_eq!(rate(&small), Some(ModelTier::Flash));
}

#[test]
fn only_chat_models_are_rated() {
    let mut embed = model("a", "text-embedding-x", Some(50.0));
    embed.kind = ModelKind::Embedding;
    assert_eq!(rate(&embed), None);
}

#[test]
fn lanes_take_the_base_model() {
    assert_eq!(
        lane_base("gpt-6-2-sol-priority").as_deref(),
        Some("gpt-6-2-sol")
    );
    assert_eq!(
        lane_base("claude-opus-5-fast").as_deref(),
        Some("claude-opus-5")
    );
    assert_eq!(lane_base("gpt-6-2-sol"), None);
    assert_eq!(lane_base("fast"), None);

    // The owner's case: the priority lane of a frontier model is frontier, and the
    // order of the list does not matter.
    for lane_first in [false, true] {
        let mut rows = vec![
            model("devin", "gpt-6-2-sol", Some(55.0)),
            model("devin", "gpt-6-2-sol-priority", None),
        ];
        if lane_first {
            rows.reverse();
        }
        assign(&mut rows, |_| None);
        for row in &rows {
            assert_eq!(row.tier, Some(ModelTier::Frontier), "{}", row.route);
            assert_eq!(row.intelligence, Some(55.0), "{}", row.route);
        }
    }
}

#[test]
fn a_lane_without_its_base_in_the_list_reads_the_bundled_metrics() {
    let mut rows = vec![model("devin", "gpt-6-sol-priority", None)];
    assign(&mut rows, |_| None);
    // gpt-6-sol is in the bundled table at 47.5.
    assert_eq!(rows[0].intelligence, Some(47.5));
    assert_eq!(rows[0].tier, Some(ModelTier::Frontier));
}

#[test]
fn a_pin_wins_over_everything() {
    let mut rows = vec![
        model("a", "gpt-5-nano", None),
        model("a", "gpt-5-nano-fast", None),
    ];
    assign(&mut rows, |_| Some(ModelTier::Frontier));
    assert!(rows.iter().all(|r| r.tier == Some(ModelTier::Frontier)));
}

fn rated(id: &str, intel: f32, output: f64) -> ModelInfo {
    let mut info = priced(model("p", id, Some(intel)), output);
    info.tier = rate(&info);
    info
}

#[test]
fn role_pick_prefers_intelligence_except_for_nano_which_prefers_price() {
    let rows = vec![
        rated("flash-a", 28.0, 1.0),
        rated("flash-b", 32.0, 0.9),
        rated("nano-a", 10.0, 0.4),
        rated("nano-b", 12.0, 0.1),
    ];
    let any = |_: &ModelInfo| true;
    let flash = pick(&rows, ModelTier::Flash, None, false, &any).unwrap();
    // 32 is a standard-tier score, so the best flash row is the 28.
    assert_eq!(flash.route.model, "flash-a");
    let nano = pick(&rows, ModelTier::Nano, None, false, &any).unwrap();
    assert_eq!(nano.route.model, "nano-b");
    assert!(pick(&rows, ModelTier::Frontier, None, false, &any).is_none());
}

#[test]
fn role_pick_never_costs_more_than_the_model_it_replaces() {
    // The 2026-12-11 bench: a DeepSeek V4.1 Flash session (standard tier, $0.66/M out)
    // sent its subagents (flash role) to V4 Pro (flash tier, $2.18/M out).
    let tiered = |id: &str, tier: ModelTier, output: f64| {
        let mut info = priced(model("p", id, None), output);
        info.tier = Some(tier);
        info
    };
    let session = tiered("v41-flash", ModelTier::Standard, 0.66);
    let pro = tiered("v4-pro", ModelTier::Flash, 2.18);
    let near = session.route.clone();
    let any = |_: &ModelInfo| true;
    let rows = vec![session.clone(), pro.clone()];
    assert!(pick_instead_of(&rows, &near, ModelTier::Flash, None, false, &any).is_none());

    // A cheaper model of the role's tier still takes the role.
    let cheap = tiered("small-flash", ModelTier::Flash, 0.2);
    let rows = vec![session.clone(), pro.clone(), cheap];
    let got = pick_instead_of(&rows, &near, ModelTier::Flash, None, false, &any);
    assert_eq!(got.unwrap().route.model, "small-flash");

    // A session below the role's tier asked for an upgrade: the price does not veto it.
    let nano = tiered("tiny", ModelTier::Nano, 0.1);
    let rows = vec![nano.clone(), pro.clone()];
    let got = pick_instead_of(&rows, &nano.route, ModelTier::Flash, None, false, &any);
    assert_eq!(got.unwrap().route.model, "v4-pro");

    // A session whose window cannot hold the input cannot do the job itself.
    let mut short = session.clone();
    short.context_window = Some(100_000);
    let rows = vec![short, pro.clone()];
    let got = pick_instead_of(&rows, &near, ModelTier::Flash, Some(150_000), false, &any);
    assert_eq!(got.unwrap().route.model, "v4-pro");

    // Unknown session (not in the catalog, or unpriced): the tier alone decides.
    let rows = vec![pro.clone()];
    let got = pick_instead_of(&rows, &near, ModelTier::Flash, None, false, &any);
    assert_eq!(got.unwrap().route.model, "v4-pro");
}

#[test]
fn role_pick_skips_lanes_small_windows_non_zdr_and_refused_models() {
    let mut small = rated("small", 25.0, 1.0);
    small.context_window = Some(100_000);
    let mut lane = rated("big-fast", 28.0, 1.0);
    lane.tier = Some(ModelTier::Flash);
    let mut zdr = rated("zdr", 20.0, 1.0);
    zdr.context_window = Some(200_000);
    zdr.privacy.zdr = Some(true);
    let rows = vec![small, lane, zdr];
    let any = |_: &ModelInfo| true;
    assert_eq!(
        pick(&rows, ModelTier::Flash, Some(150_000), false, &any)
            .unwrap()
            .route
            .model,
        "zdr"
    );
    assert_eq!(
        pick(&rows, ModelTier::Flash, None, true, &any)
            .unwrap()
            .route
            .model,
        "zdr"
    );
    let not_zdr = |m: &ModelInfo| m.route.model != "zdr";
    assert_eq!(
        pick(&rows, ModelTier::Flash, None, false, &not_zdr)
            .unwrap()
            .route
            .model,
        "small"
    );
}

#[test]
fn a_model_nothing_rates_is_estimated_not_left_unrated() {
    let est = |id: &str, window: Option<u32>| {
        let mut m = model("devin", id, None);
        m.context_window = window;
        rate_or_estimate(&m)
    };
    let guess = |tier| {
        Some(Rating {
            tier,
            estimated: true,
        })
    };
    // The provider's own coding model and an unknown id are standard.
    assert_eq!(est("swe-2-1", None), guess(ModelTier::Standard));
    assert_eq!(est("mystery", None), guess(ModelTier::Standard));
    // A vendor's cheaper line is flash, a small build nano (forced, so not a guess).
    assert_eq!(est("acme-flash", None), guess(ModelTier::Flash));
    assert_eq!(est("acme-mini", None), guess(ModelTier::Flash));
    assert_eq!(
        est("acme-nano", None),
        Some(Rating {
            tier: ModelTier::Nano,
            estimated: false
        })
    );
    // The window still caps the guess.
    assert_eq!(est("mystery", Some(32_000)), guess(ModelTier::Flash));
    // `gemini` is not `mini`.
    assert_eq!(est("gemini-x", None), guess(ModelTier::Standard));
    // Not a chat model: nothing to place.
    let mut embed = model("a", "text-embedding-x", None);
    embed.kind = ModelKind::Embedding;
    assert_eq!(rate_or_estimate(&embed), None);
}

#[test]
fn only_the_intelligence_index_makes_a_tier_a_rating() {
    let mut rows = vec![
        model("a", "scored", Some(50.0)),
        priced(model("a", "by-price", None), 15.0),
        model("a", "swe-2-1", None),
        model("a", "swe-2-1-fast", None),
        model("a", "gpt-5-nano", None),
    ];
    assign(&mut rows, |_| None);
    let got: Vec<_> = rows.iter().map(|r| (r.tier, r.tier_estimated)).collect();
    assert_eq!(
        got,
        [
            (Some(ModelTier::Frontier), false),
            (Some(ModelTier::Frontier), true),
            (Some(ModelTier::Standard), true),
            // A lane is its base model, guess included.
            (Some(ModelTier::Standard), true),
            (Some(ModelTier::Nano), false),
        ]
    );
    // A pin is never an estimate.
    assign(&mut rows, |_| Some(ModelTier::Flash));
    assert!(rows.iter().all(|r| !r.tier_estimated));
}

#[test]
fn fusion_virtual_route_keeps_tier_none() {
    let fusion = model("devin", pled_harness_types::FUSION_MODEL_ID, Some(60.0));
    assert_eq!(rate(&fusion), None);
    assert_eq!(rate_or_estimate(&fusion), None);

    let mut rows = vec![fusion, model("devin", "swe-2", None)];
    assign(&mut rows, |_| Some(ModelTier::Frontier));
    assert_eq!(rows[0].tier, None);
    assert!(!rows[0].tier_estimated);
    assert_eq!(rows[1].tier, Some(ModelTier::Frontier));
}
