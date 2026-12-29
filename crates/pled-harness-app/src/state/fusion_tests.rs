use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, Config, Effort, FusionChoice, FusionPick,
    ModelInfo, ModelKind, ModelRoute, ModelTier, Request,
};

use super::*;
use crate::action::Action;
use crate::state::ClientState;

fn model(provider: &str, id: &str, name: &str, tier: Option<ModelTier>, iq: f32) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_owned(),
        context_window: Some(200_000),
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

fn fusion_entry_model() -> ModelInfo {
    let mut m = model("devin", "fusion", "Fusion", None, 0.0);
    m.context_window = None;
    m.supports_reasoning = false;
    m.intelligence = None;
    m
}

fn catalog() -> Vec<ModelInfo> {
    vec![
        fusion_entry_model(),
        model("devin", "sonnet", "Sonnet", Some(ModelTier::Standard), 60.0),
        model("devin", "opus", "Opus", Some(ModelTier::Frontier), 80.0),
        model("devin", "gpt", "GPT", Some(ModelTier::Frontier), 90.0),
        model("devin", "swe", "SWE", Some(ModelTier::Standard), 70.0),
        model("devin", "haiku", "Haiku", Some(ModelTier::Flash), 40.0),
        model("other", "big", "Big", Some(ModelTier::Frontier), 99.0),
    ]
}

fn route(id: &str) -> ModelRoute {
    ModelRoute::new("devin", id)
}

#[test]
fn defaults_pick_best_frontier_lead_and_leave_the_sidekick_to_its_role() {
    let choice = default_fusion_choice(&catalog(), "devin");
    assert_eq!(choice.provider.as_deref(), Some("devin"));
    assert_eq!(choice.lead, Some(route("gpt")));
    assert_eq!(choice.sidekick, None);
}

#[test]
fn defaults_ignore_other_providers_and_non_chat_kinds() {
    let mut models = catalog();
    let mut image = model("devin", "img", "Img", Some(ModelTier::Frontier), 100.0);
    image.kind = ModelKind::Image;
    models.push(image);
    let choice = default_fusion_choice(&models, "devin");
    assert_eq!(choice.lead, Some(route("gpt")));
}

#[test]
fn an_empty_frontier_tier_falls_back_to_the_next_best() {
    let models = vec![
        model("devin", "a", "A", Some(ModelTier::Standard), 50.0),
        model("devin", "b", "B", Some(ModelTier::Standard), 70.0),
        model("devin", "c", "C", Some(ModelTier::Flash), 30.0),
    ];
    let choice = default_fusion_choice(&models, "devin");
    assert_eq!(choice.lead, Some(route("b")));
    assert_eq!(choice.sidekick, None);
}

#[test]
fn a_lone_model_leads_and_nothing_leaves_both_unset() {
    let one = vec![model("devin", "a", "A", Some(ModelTier::Frontier), 90.0)];
    let choice = default_fusion_choice(&one, "devin");
    assert_eq!(choice.lead, Some(route("a")));
    assert_eq!(choice.sidekick, None);

    let none = default_fusion_choice(&[fusion_entry_model()], "devin");
    assert_eq!((none.lead, none.sidekick), (None, None));
    assert_eq!(none.provider.as_deref(), Some("devin"));
}

#[test]
fn unrated_models_come_last_and_ties_keep_catalog_order() {
    let models = vec![
        model("devin", "x", "X", None, 99.0),
        model("devin", "a", "A", Some(ModelTier::Frontier), 50.0),
        model("devin", "b", "B", Some(ModelTier::Frontier), 50.0),
    ];
    let order: Vec<&str> = fusion_selectable_models(&models, "devin")
        .iter()
        .map(|m| m.route.model.as_str())
        .collect();
    assert_eq!(order, ["a", "b", "x"]);
}

#[test]
fn the_selector_list_is_chat_models_of_the_provider_in_tier_order() {
    let models = catalog();
    let order: Vec<&str> = fusion_selectable_models(&models, "devin")
        .iter()
        .map(|m| m.route.model.as_str())
        .collect();
    assert_eq!(order, ["gpt", "opus", "swe", "sonnet", "haiku"]);
}

#[test]
fn chip_text_uses_display_names_and_falls_back_to_the_model_id() {
    let pick = FusionPick {
        lead: route("gpt"),
        sidekick: route("gone"),
    };
    assert_eq!(fusion_chip_text(&pick, &catalog()), "Fusion: GPT · gone");
}

fn sidekick_card(name: &str, kind: AgentKind) -> AgentInfo {
    AgentInfo {
        id: AgentId::new("a1"),
        name: name.to_owned(),
        kind,
        status: AgentStatus::Thinking,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: route("swe"),
        effort: Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    }
}

#[test]
fn the_sidekick_is_the_sub_agent_with_the_reserved_name() {
    assert!(is_sidekick(&sidekick_card("sidekick", AgentKind::Sub)));
    assert!(!is_sidekick(&sidekick_card("explorer", AgentKind::Sub)));
    assert!(!is_sidekick(&sidekick_card("sidekick", AgentKind::Main)));
}

fn state_with(fusion: Option<FusionPick>) -> ClientState {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    state.models = catalog();
    let mut meta = pled_harness_types::SessionMeta::new(
        pled_harness_types::SessionId::new("s1"),
        std::path::PathBuf::from("/tmp"),
        route("gpt"),
    );
    meta.fusion = fusion;
    state.meta = Some(meta);
    state
}

#[test]
fn fusion_pick_and_chip_follow_the_session_meta() {
    let off = state_with(None);
    assert!(off.fusion_pick().is_none() && off.fusion_chip().is_none());
    let on = state_with(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }));
    assert_eq!(on.fusion_chip().as_deref(), Some("Fusion: GPT · SWE"));
}

#[test]
fn the_default_fusion_uses_the_fusion_entrys_provider() {
    let state = state_with(None);
    let choice = state.default_fusion().expect("fusion row listed");
    assert_eq!(choice.lead, Some(route("gpt")));
    let mut bare = state_with(None);
    bare.models.retain(|m| m.route.model != "fusion");
    assert!(bare.default_fusion().is_none());
}

#[test]
fn switching_sends_one_set_fusion_request() {
    let state = state_with(None);
    let choice = default_fusion_choice(&state.models, "devin");
    let actions = state.fusion_switch_actions(choice.clone());
    assert_eq!(actions.len(), 1);
    match &actions[0] {
        Action::Send(Request::SetFusion { fusion }) => assert_eq!(fusion.as_ref(), Some(&choice)),
        other => panic!("unexpected action {other:?}"),
    }
}

#[test]
fn choosing_the_pair_already_running_sends_nothing() {
    let state = state_with(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }));
    let same = FusionChoice {
        provider: Some("devin".into()),
        lead: Some(route("gpt")),
        sidekick: Some(route("swe")),
    };
    assert!(state.fusion_switch_actions(same).is_empty());
    let other = FusionChoice {
        provider: Some("devin".into()),
        lead: Some(route("gpt")),
        sidekick: Some(route("haiku")),
    };
    assert_eq!(state.fusion_switch_actions(other).len(), 1);
}

#[test]
fn set_fusion_is_a_settings_barrier_like_set_model() {
    use crate::state::RequestBarrier;
    let fusion = Request::SetFusion { fusion: None };
    let model = Request::SetModel(route("gpt"));
    assert!(RequestBarrier::for_request(&fusion).is_some());
    assert_eq!(
        RequestBarrier::for_request(&fusion),
        RequestBarrier::for_request(&model)
    );
}

#[test]
fn the_picker_marks_the_fusion_entry_current_only_while_fusion_is_on() {
    let off = state_with(None);
    assert_eq!(off.picker_model(), Some(route("gpt")));
    let on = state_with(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }));
    assert_eq!(on.picker_model(), Some(route("fusion")));
}

#[test]
fn picking_the_fusion_entry_by_route_leaves_a_nonstandard_sidekick_to_the_daemon() {
    for role in [
        pled_harness_types::RoleTier::Session,
        pled_harness_types::RoleTier::Frontier,
        pled_harness_types::RoleTier::Flash,
        pled_harness_types::RoleTier::Nano,
    ] {
        let mut state = state_with(None);
        state.config.roles.sidekick = role;
        let actions = state.model_switch_actions(route("fusion"), None, false);
        match actions.as_slice() {
            [
                Action::Send(Request::SetFusion {
                    fusion: Some(choice),
                }),
            ] => {
                assert_eq!(choice.provider.as_deref(), Some("devin"));
                assert_eq!(choice.lead, Some(route("gpt")));
                assert_eq!(choice.sidekick, None, "{role:?}");
            }
            other => panic!("unexpected actions {other:?}"),
        }
    }
}

#[test]
fn turning_fusion_off_sends_set_fusion_none_only_while_on() {
    let off = state_with(None);
    assert!(off.fusion_off_actions().is_empty());
    let on = state_with(Some(FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }));
    let actions = on.fusion_off_actions();
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(Request::SetFusion { fusion: None })]
    ));
}

fn onboarding_state() -> ClientState {
    let mut state = state_with(None);
    state.meta = None;
    state.onboarding = Some(pled_harness_types::Attach::New {
        cwd: std::path::PathBuf::from("/tmp"),
        model: None,
        effort: None,
        mode: None,
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    });
    state
}

#[test]
fn onboarding_attaches_on_the_lead_and_follows_with_the_pair() {
    let state = onboarding_state();
    let choice = FusionChoice {
        provider: Some("devin".into()),
        lead: Some(route("opus")),
        sidekick: Some(route("haiku")),
    };
    let actions = state.fusion_switch_actions(choice.clone());
    match actions.as_slice() {
        [
            Action::SwitchSession {
                attach: pled_harness_types::Attach::New { model, .. },
            },
            Action::Send(Request::SetFusion { fusion }),
        ] => {
            assert_eq!(model.as_ref(), Some(&route("opus")));
            assert_eq!(fusion.as_ref(), Some(&choice));
        }
        other => panic!("unexpected actions {other:?}"),
    }
}

#[test]
fn automatic_onboarding_attaches_on_the_lead_without_pinning_the_sidekick() {
    let state = onboarding_state();
    let actions = state.fusion_switch_actions(state.default_fusion().unwrap());
    match actions.as_slice() {
        [
            Action::SwitchSession {
                attach: pled_harness_types::Attach::New { model, .. },
            },
            Action::Send(Request::SetFusion {
                fusion: Some(choice),
            }),
        ] => {
            assert_eq!(model.as_ref(), Some(&route("gpt")));
            assert_eq!(choice.sidekick, None);
        }
        other => panic!("unexpected actions {other:?}"),
    }
}

#[test]
fn a_failed_onboarding_attach_forgets_the_waiting_fusion_request() {
    let mut state = onboarding_state();
    state.pending_requests.push_back(Request::ListModels);
    state.pending_requests.push_back(Request::SetFusion {
        fusion: Some(FusionChoice::default()),
    });
    state.discard_queued_fusion();
    assert_eq!(
        state.pending_requests.iter().collect::<Vec<_>>(),
        [&Request::ListModels]
    );
}

fn pair() -> FusionPick {
    FusionPick {
        lead: route("gpt"),
        sidekick: route("swe"),
    }
}

#[test]
fn a_new_session_from_fusion_follows_with_the_same_pair() {
    let state = state_with(Some(pair()));
    let Some(Action::Send(Request::SetFusion {
        fusion: Some(choice),
    })) = state.new_session_fusion(None)
    else {
        panic!("a Fusion session must carry its pair over");
    };
    assert_eq!(choice.lead, Some(route("gpt")));
    assert_eq!(choice.sidekick, Some(route("swe")));
    assert_eq!(choice.provider.as_deref(), Some("devin"));
    // The lead asked for explicitly is still the same session start.
    assert!(state.new_session_fusion(Some(&route("gpt"))).is_some());
}

#[test]
fn a_new_session_on_another_model_or_from_a_plain_one_stays_out_of_fusion() {
    assert!(
        state_with(Some(pair()))
            .new_session_fusion(Some(&route("haiku")))
            .is_none()
    );
    assert!(state_with(None).new_session_fusion(None).is_none());
}

#[test]
fn slash_new_in_fusion_queues_the_pair_behind_the_attach() {
    use crate::commands::{CommandEffect, execute};
    let mut state = state_with(Some(pair()));
    let effects = execute(&mut state, "/new");
    match effects.as_slice() {
        [
            CommandEffect::Ui(_),
            CommandEffect::Action(Action::SwitchSession { .. }),
            CommandEffect::Action(Action::Send(Request::SetFusion {
                fusion: Some(choice),
            })),
        ] => assert_eq!(choice.sidekick, Some(route("swe"))),
        other => panic!("unexpected effects {other:?}"),
    }
    let mut plain = state_with(None);
    assert_eq!(execute(&mut plain, "/new").len(), 2);
}
