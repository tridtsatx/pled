//! The model picker's assignment keys: Enter on a role (pick its model next),
//! Enter on a model (assign it, or open the strip), and the strip's own keys.

use crossterm::event::{KeyCode, KeyEvent};
use pled_harness_i18n::t;

use pled_harness_app::state::FusionSelectors;
use pled_harness_types::{Effort, ModelKind, ModelRoute, ToastLevel, is_fusion_route};

use crate::keys::Action;
use crate::state::AppState;
use crate::ui::model_palette::{ModelPalette, Pane, Scope, Strip, StripRow};
use crate::ui::model_palette_roles::{self, Role};

use super::{highlighted, refuse_non_chat};

/// Enter on a role: pick its model from All models next.
pub(super) fn start_assign(state: &mut AppState, palette: &mut ModelPalette) {
    let role = palette.selected_role();
    if matches!(role, Role::Planner | Role::Implementer) && state.config.ui.fusion.is_none() {
        state.push_notice_with_level(ToastLevel::Warn, t!("tui-models-fusion-unset-notice"));
        return;
    }
    palette.assigning = Some(role);
    palette.set_scope(Scope::All);
    palette.anchor_on(current_route(state, role));
    palette.pane = Pane::List;
}

fn current_route(state: &AppState, role: Role) -> Option<ModelRoute> {
    let route = model_palette_roles::current(state, role)?;
    let (provider, model) = route.split_once('/')?;
    Some(ModelRoute::new(provider, model))
}

/// Enter on a model: assign it to the role being assigned, or open the strip.
pub(super) fn enter_model(state: &mut AppState, palette: &mut ModelPalette) -> (Vec<Action>, bool) {
    let Some(model) = highlighted(state, palette) else {
        return (vec![], false);
    };
    if model.kind != ModelKind::Chat {
        refuse_non_chat(state, &model.route, model.kind);
        return (vec![], false);
    }
    // The Fusion entry is a pair, not a model: its strip picks both halves.
    if is_fusion_route(&model.route) {
        if palette.assigning.is_some_and(|role| role != Role::Session) {
            state.push_notice_with_level(ToastLevel::Warn, t!("tui-models-fusion-not-a-role"));
            return (vec![], false);
        }
        let selectors = FusionSelectors::new(&state.models, state.fusion_pick());
        palette.strip = Some(Box::new(Strip::fusion(&model, selectors)));
        return (vec![], false);
    }
    let roles = model_palette_roles::offered(state, &model);
    match palette.assigning {
        Some(role) if role != Role::Session => {
            let actions = model_palette_roles::toggle(state, role, &model.route);
            back_to_roles(palette);
            (actions, false)
        }
        Some(_) | None => {
            let role = palette.assigning.unwrap_or(Role::Session);
            let mut strip = Strip::new(&model, roles, role, palette.effort);
            if palette.assigning.is_some() && strip.thinking_applies() {
                strip.row = StripRow::Thinking;
            }
            palette.strip = Some(Box::new(strip));
            (vec![], false)
        }
    }
}

/// An assignment is done: back to the Roles view, the search it ran gone.
pub(super) fn back_to_roles(palette: &mut ModelPalette) {
    if palette.assigning.take().is_some() {
        palette.query.clear();
        palette.set_scope(Scope::Roles);
        palette.pane = Pane::List;
    }
}

pub(super) fn handle_strip(
    state: &mut AppState,
    palette: &mut ModelPalette,
    key: KeyEvent,
) -> (Vec<Action>, bool) {
    let Some(strip) = palette.strip.as_mut() else {
        return (vec![], false);
    };
    if strip.fusion.is_some() {
        return handle_fusion_strip(state, palette, key);
    }
    match key.code {
        KeyCode::Esc => palette.strip = None,
        KeyCode::Left | KeyCode::Right => {
            let model = state.models.iter().find(|m| m.route == strip.route);
            strip.step(key.code == KeyCode::Right, model);
        }
        KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => strip.switch_row(),
        KeyCode::Enter => return apply_strip(state, palette),
        _ => {}
    }
    (vec![], false)
}

/// Enter in the strip. The session switches — the route, then the effort if
/// it changed, then ZDR for the Alt+Z flow — as one ordered sequence that
/// stops at the first refusal, and the picker closes; prefs and recents
/// follow the daemon's `SessionUpdated`, never this request. A config role is
/// written (or cleared, if it held the model already) and the picker stays.
fn apply_strip(state: &mut AppState, palette: &mut ModelPalette) -> (Vec<Action>, bool) {
    let Some(strip) = palette.strip.take() else {
        return (vec![], false);
    };
    if (palette.zdr_only || state.zdr_active() || state.config.privacy.zdr_only)
        && !state
            .models
            .iter()
            .find(|model| model.route == strip.route)
            .is_some_and(|model| {
                state
                    .model_flags
                    .get(&strip.route.to_string())
                    .copied()
                    .unwrap_or_default()
                    .allows_zdr(model.privacy.zdr, state.config.privacy.zdr_only)
            })
    {
        return (vec![], false);
    }
    match strip.role() {
        Role::Session => {
            let effort: Option<Effort> = strip.effort;
            if let Some(effort) = effort {
                palette.effort = effort;
            }
            (
                state.model_switch_actions(strip.route, effort, palette.for_zdr),
                true,
            )
        }
        role => {
            let actions = model_palette_roles::toggle(state, role, &strip.route);
            back_to_roles(palette);
            (actions, false)
        }
    }
}

/// Keys of the Fusion strip: ←/→ pick the focused half's model, ↑/↓/Tab the
/// half, Enter applies the pair, Backspace/Delete turns Fusion off (while it is
/// on) — both close the picker, like a session switch — Esc keeps everything.
fn handle_fusion_strip(
    state: &mut AppState,
    palette: &mut ModelPalette,
    key: KeyEvent,
) -> (Vec<Action>, bool) {
    let Some(selectors) = palette
        .strip
        .as_mut()
        .and_then(|strip| strip.fusion.as_mut())
    else {
        return (vec![], false);
    };
    match key.code {
        KeyCode::Esc => palette.strip = None,
        KeyCode::Left | KeyCode::Right => selectors.step_focused(key.code == KeyCode::Right),
        KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => selectors.toggle_focus(),
        KeyCode::Enter => {
            // Only the lead requires a model; the daemon resolves an Auto sidekick.
            if let Some(choice) = selectors.choice() {
                palette.strip = None;
                return (state.fusion_switch_actions(choice), true);
            }
        }
        KeyCode::Backspace | KeyCode::Delete if state.fusion_pick().is_some() => {
            palette.strip = None;
            return (state.fusion_off_actions(), true);
        }
        _ => {}
    }
    (vec![], false)
}
