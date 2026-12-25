use pled_harness_types::{FusionPick, ModelInfo, ModelKind, ModelRoute, ModelTier};

use super::*;

fn model(id: &str, name: &str, tier: Option<ModelTier>, iq: f32) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new("devin", id),
        display_name: name.to_owned(),
        context_window: Some(100_000),
        supports_reasoning: true,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        price_kind: Default::default(),
        max_output: None,
        kind: ModelKind::Chat,
        intelligence: Some(iq),
        tokens_per_sec: None,
        measured_tps: None,
        tier,
        tier_estimated: false,
        privacy: Default::default(),
        promo: None,
        ..Default::default()
    }
}

fn catalog() -> Vec<ModelInfo> {
    vec![
        model("fusion", "Fusion", None, 0.0),
        model("opus", "Opus", Some(ModelTier::Frontier), 80.0),
        model("gpt", "GPT", Some(ModelTier::Frontier), 90.0),
        model("swe", "SWE", Some(ModelTier::Standard), 70.0),
        model("haiku", "Haiku", Some(ModelTier::Flash), 40.0),
    ]
}

fn route(id: &str) -> ModelRoute {
    ModelRoute::new("devin", id)
}

#[test]
fn a_fresh_picker_starts_with_a_frontier_lead_and_an_automatic_sidekick() {
    let s = FusionSelectors::new(&catalog(), None);
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("gpt")));
    assert_eq!(s.pick(FusionHalf::Sidekick), None);
    assert_eq!(s.focus(), FusionHalf::Lead);
}

#[test]
fn a_session_in_fusion_preselects_its_pair() {
    let pick = FusionPick {
        lead: route("opus"),
        sidekick: route("haiku"),
    };
    let s = FusionSelectors::new(&catalog(), Some(&pick));
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("opus")));
    assert_eq!(s.pick(FusionHalf::Sidekick), Some(&route("haiku")));
    let choice = s.choice().unwrap();
    assert_eq!(choice.lead, Some(route("opus")));
    assert_eq!(choice.sidekick, Some(route("haiku")));
}

#[test]
fn a_pair_the_catalog_lost_falls_back_to_the_defaults() {
    let pick = FusionPick {
        lead: route("gone"),
        sidekick: route("haiku"),
    };
    let s = FusionSelectors::new(&catalog(), Some(&pick));
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("gpt")));
    assert_eq!(s.pick(FusionHalf::Sidekick), Some(&route("haiku")));
}

#[test]
fn stepping_cycles_the_focused_half_and_wraps() {
    let mut s = FusionSelectors::new(&catalog(), None);
    // Options in tier order: gpt, opus, swe, haiku.
    s.step_focused(true);
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("opus")));
    s.step_focused(false);
    s.step_focused(false);
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("haiku")));
    s.toggle_focus();
    assert_eq!(s.focus(), FusionHalf::Sidekick);
    s.step_focused(false);
    assert_eq!(s.pick(FusionHalf::Sidekick), Some(&route("haiku")));
    assert_eq!(s.pick(FusionHalf::Lead), Some(&route("haiku")));
}

#[test]
fn the_fusion_entry_is_never_an_option() {
    let mut s = FusionSelectors::new(&catalog(), None);
    for _ in 0..8 {
        s.step(FusionHalf::Lead, true);
        assert_ne!(s.pick(FusionHalf::Lead), Some(&route("fusion")));
    }
}

#[test]
fn confirming_an_unedited_picker_leaves_the_sidekick_to_the_daemon() {
    let choice = FusionSelectors::new(&catalog(), None)
        .choice()
        .expect("lead picked");
    assert_eq!(choice.provider.as_deref(), Some("devin"));
    assert_eq!(choice.lead, Some(route("gpt")));
    assert_eq!(choice.sidekick, None);
}

#[test]
fn manually_picking_both_halves_keeps_even_a_standard_sidekick_explicit() {
    let mut s = FusionSelectors::new(&catalog(), None);
    s.step(FusionHalf::Lead, true);
    for _ in 0..3 {
        s.step(FusionHalf::Sidekick, true);
    }
    let choice = s.choice().unwrap();
    assert_eq!(choice.lead, Some(route("opus")));
    assert_eq!(choice.sidekick, Some(route("swe")));
}

#[test]
fn sidekick_cycles_back_to_auto_in_both_directions() {
    let mut s = FusionSelectors::new(&catalog(), None);
    for _ in 0..2 {
        s.step(FusionHalf::Sidekick, false);
        assert_eq!(s.choice().unwrap().sidekick, Some(route("haiku")));
        s.step(FusionHalf::Sidekick, true);
        assert_eq!(s.choice().unwrap().sidekick, None);
    }
    for _ in 0..5 {
        s.step(FusionHalf::Sidekick, true);
    }
    assert_eq!(s.choice().unwrap().sidekick, None);
}

#[test]
fn refreshing_an_automatic_picker_does_not_pin_a_sidekick() {
    let mut s = FusionSelectors::new(&catalog(), None);
    let mut models = catalog();
    models.push(model("nano", "Nano", Some(ModelTier::Nano), 20.0));
    s.refresh(&models, None);
    assert_eq!(s.choice().unwrap().sidekick, None);
}

#[test]
fn refresh_does_not_restore_the_sessions_sidekick_over_an_explicit_auto_selection() {
    let pick = FusionPick {
        lead: route("opus"),
        sidekick: route("haiku"),
    };
    let mut s = FusionSelectors::new(&catalog(), Some(&pick));
    s.step(FusionHalf::Sidekick, true);
    s.refresh(&catalog(), Some(&pick));
    assert_eq!(s.choice().unwrap().sidekick, None);
}

#[test]
fn losing_a_manual_sidekick_returns_to_auto() {
    let pick = FusionPick {
        lead: route("opus"),
        sidekick: route("gone"),
    };
    let s = FusionSelectors::new(&catalog(), Some(&pick));
    let choice = s.choice().unwrap();
    assert_eq!(choice.lead, Some(route("opus")));
    assert_eq!(choice.sidekick, None);
}

#[test]
fn a_single_model_allows_switching_between_manual_and_auto_sidekick() {
    let models = vec![
        model("fusion", "Fusion", None, 0.0),
        model("opus", "Opus", Some(ModelTier::Frontier), 80.0),
    ];
    let mut s = FusionSelectors::new(&models, None);
    assert!(s.steppable());
    s.step(FusionHalf::Sidekick, true);
    assert_eq!(s.choice().unwrap().sidekick, Some(route("opus")));
    s.step(FusionHalf::Sidekick, true);
    assert_eq!(s.choice().unwrap().sidekick, None);
}

#[test]
fn an_automatic_sidekick_does_not_make_an_empty_catalog_confirmable() {
    let models = vec![model("fusion", "Fusion", None, 0.0)];
    let mut s = FusionSelectors::new(&models, None);
    assert!(!s.steppable());
    s.step(FusionHalf::Sidekick, true);
    assert!(s.choice().is_none());
}

#[test]
fn without_a_fusion_entry_there_is_nothing_to_confirm() {
    let models: Vec<ModelInfo> = catalog()
        .into_iter()
        .filter(|m| m.route.model != "fusion")
        .collect();
    let mut s = FusionSelectors::new(&models, None);
    assert!(s.choice().is_none() && !s.steppable());
    s.step_focused(true);
    assert!(s.pick(FusionHalf::Lead).is_none());
}

#[test]
fn a_catalog_refresh_keeps_the_users_picks_while_listed() {
    let mut s = FusionSelectors::new(&catalog(), None);
    s.step(FusionHalf::Sidekick, false);
    let kept = s.pick(FusionHalf::Sidekick).cloned();
    s.refresh(&catalog(), None);
    assert_eq!(s.pick(FusionHalf::Sidekick), kept.as_ref());
    let without: Vec<ModelInfo> = catalog()
        .into_iter()
        .filter(|m| Some(&m.route) != kept.as_ref())
        .collect();
    s.refresh(&without, None);
    assert_ne!(s.pick(FusionHalf::Sidekick), kept.as_ref());
    assert_eq!(s.choice().unwrap().sidekick, None);
}
