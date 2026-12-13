use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext, TestAppContext};
use pled_harness_config::{Paths, registry::SettingsTab};

use super::*;
use crate::views::{SettingsEvent, SettingsInput};

#[gpui::test]
fn editor_save_reload_and_reset_keep_the_selected_model_and_provider(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().unwrap();
    let paths = Paths::under(scratch.path());
    pled_harness_config::update_custom_provider(
        &paths,
        "gateway",
        "https://gateway.test/v1",
        None,
        true,
    )
    .unwrap();
    pled_harness_config::update_provider_overrides(
        &paths,
        "gateway",
        None,
        Some(("vendor/model.v1", Some(ModelTier::Nano), Some(false))),
    )
    .unwrap();
    let config = pled_harness_config::load(&paths).unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let window = cx.add_empty_window();
    let (view, _subscription) = window.update(|window, cx| {
        let view = cx.new(|cx| {
            SettingsView::new(
                SettingsInput {
                    config,
                    paths: paths.clone(),
                    initial_tab: SettingsTab::Providers,
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        let subscription = cx.subscribe(&view, move |_, event: &SettingsEvent, _| {
            if let SettingsEvent::Action(SettingsAction::SaveProviderOverrides(draft)) = event {
                captured.borrow_mut().push(draft.clone());
            }
        });
        view.update(cx, |view, cx| {
            view.open_provider_overrides("gateway".into(), window, cx);
            view.select_override_model("vendor/model.v1", cx);
            let editor = view.provider_overrides.open.as_mut().unwrap();
            assert_eq!(editor.draft.tier, Some(ModelTier::Nano));
            assert_eq!(editor.draft.model_zdr, Some(false));
            editor.draft.zdr = Some(true);
            editor.draft.tier = Some(ModelTier::Frontier);
            editor.draft.model_zdr = Some(true);
            view.save_provider_overrides(cx);
            view.save_provider_overrides(cx);
            assert!(view.provider_overrides.is_submitting());
            view.apply_overrides_save_outcome(
                &AuthSaveOutcome::Saved {
                    provider: "other".into(),
                },
                cx,
            );
            assert!(view.provider_overrides.is_submitting());
        });
        (view, subscription)
    });
    let saved = events.borrow()[0].clone();
    assert_eq!(
        events.borrow().len(),
        1,
        "duplicate submit must not write twice"
    );
    assert_eq!(saved.provider, "gateway");
    assert_eq!(saved.model, "vendor/model.v1");
    assert_eq!(saved.zdr, Some(true));
    assert_eq!(saved.tier, Some(ModelTier::Frontier));
    assert_eq!(saved.model_zdr, Some(true));

    window.update(|_window, cx| {
        view.update(cx, |view, cx| {
            view.apply_overrides_save_outcome(
                &AuthSaveOutcome::Failed {
                    provider: "gateway".into(),
                    message: "disk is full".into(),
                },
                cx,
            );
            assert_eq!(
                view.provider_overrides
                    .open
                    .as_ref()
                    .unwrap()
                    .error
                    .as_deref(),
                Some("disk is full")
            );
            assert!(!view.provider_overrides.is_submitting());
            view.save_provider_overrides(cx);
        })
    });
    let reloaded =
        crate::views::provider_overrides_logic::save_provider_overrides(&paths, &saved).unwrap();
    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(reloaded, window, cx);
            view.apply_overrides_save_outcome(
                &AuthSaveOutcome::Saved {
                    provider: "gateway".into(),
                },
                cx,
            );
            assert!(!view.provider_overrides.is_open_for("gateway"));
            view.open_provider_overrides("gateway".into(), window, cx);
            view.select_override_model("vendor/model.v1", cx);
            assert_eq!(view.provider_overrides.open.as_ref().unwrap().draft, saved);
            view.reset_provider_overrides(true, cx);
        })
    });
    let reset = events.borrow().last().unwrap().clone();
    assert_eq!(reset.provider, "gateway");
    assert_eq!(reset.model, "vendor/model.v1");
    assert_eq!(reset.zdr, None);
    assert_eq!(reset.tier, None);
    assert_eq!(reset.model_zdr, None);
    crate::views::provider_overrides_logic::save_provider_overrides(&paths, &reset).unwrap();
    let reset_config = pled_harness_config::load(&paths).unwrap();
    assert_eq!(reset_config.providers["gateway"].zdr, None);
    assert!(reset_config.providers["gateway"].models.is_empty());
}
