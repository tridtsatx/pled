//! Keys for the model picker (omp's model hub keys, plus Pled Harness's chords).
//!
//! | key | does |
//! |---|---|
//! | letters, digits | type into the search (`h j k l` included); takes the list focus |
//! | ↑ ↓, ctrl+p ctrl+n, pgup pgdn, home end | move in the focused pane: models, roles, or the sidebar's scopes |
//! | ← / → | focus the sidebar / the list |
//! | tab / shift+tab | toggle the focus; never changes the scope |
//! | alt+← / alt+→ | previous / next kind tab (all, chat, image, tts, …) |
//! | enter | model: open the strip (use for this session or a role, thinking level); role: pick a model for it; provider to sign in to: sign in |
//! | backspace / delete | the search's last character; on a role with an empty search, clear the role |
//! | esc | close the strip, cancel an assignment, clear the search, then close |
//! | f5, ctrl+r | force-refresh the catalog (and the reference catalog) |
//! | alt+f / alt+z | mark favourite / ZDR-capable |
//! | alt+k | capability filter (all / reasoning / vision) |
//! | alt+c | make the highlighted model the compaction model; again clears it |
//! | alt+a | next stored account of the provider; with one, sign in another |
//! | alt+x, twice | sign the provider out (the first press asks in the footer) |
//!
//! In the strip: ←/→ choose, ↑/↓ or tab switch between the role row and the
//! thinking row, enter applies, esc keeps everything as it was.
//!
//! The chords come from the keymap (`model_picker_*` actions), so `/keys` can
//! rebind them and the palette's hints spell whatever is bound. A model the
//! catalog classifies as anything but chat can be listed but never used: an
//! embedding or image model cannot hold a conversation.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use pled_harness_i18n::t;
use pled_harness_types::{ModelInfo, ModelKind, ModelRoute, Request, ToastLevel};

use crate::binding::Action as KeyAction;
use crate::keys::Action;
use crate::state::{AppState, Focus, Overlay};
use crate::ui::model_palette::{Anchor, LoginLine, ModelPalette, Pane, Row, Scope, Sources};
use crate::ui::model_palette_roles::{self, Role};
use crate::ui::model_palette_rows::step_scope;

#[path = "keys_palette_assign.rs"]
mod assign;

use assign::{back_to_roles, enter_model, handle_strip, start_assign};

/// How far page up / page down move the selection.
const PAGE: isize = 10;

/// What opened the palette, which decides where the selection lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// `/model`, the hub's model row: the session's route.
    Model,
    /// `/login`: the first provider that needs a sign-in.
    Login,
    /// Alt+Z on a route that is not ZDR-capable: capable routes only, and
    /// using one for the session also turns ZDR on.
    Zdr,
}

pub(crate) fn open(state: &mut AppState, opening: Opening) -> Vec<Action> {
    // While in Fusion the cursor starts on the Fusion row, not on the lead.
    let route = state.picker_model().map(Anchor::Route);
    let anchor = match opening {
        Opening::Model | Opening::Zdr => route,
        Opening::Login => Some(Anchor::FirstSignIn),
    };
    let palette = ModelPalette::new(state.effort(), false, opening == Opening::Zdr, anchor);
    state.focus = Focus::Overlay(Overlay::ModelPalette { palette });
    state.dirty = true;
    vec![
        Action::Send(Request::ListModels),
        Action::Send(Request::ListAuth),
    ]
}

pub(crate) fn handle_key(state: &mut AppState, key: KeyEvent) -> Vec<Action> {
    // Taken out and put back: the rows borrow the catalog on `state` while
    // the palette's own selection changes.
    let Focus::Overlay(Overlay::ModelPalette { palette }) = &mut state.focus else {
        return vec![];
    };
    let mut palette = std::mem::take(palette);
    let (actions, close) = handle(state, &mut palette, key);
    if close {
        state.focus = Focus::Normal;
    } else if let Focus::Overlay(Overlay::ModelPalette { palette: slot }) = &mut state.focus {
        *slot = palette;
    }
    state.dirty = true;
    actions
}

/// The palette's own chords — the keymap's `model_picker_*` actions.
#[derive(Clone, Copy)]
enum Chord {
    Favorite,
    Zdr,
    Refresh,
    Capability,
    Account,
    Logout,
    Compaction,
}

fn chord_of(state: &AppState, key: KeyEvent) -> Option<Chord> {
    [
        (KeyAction::ModelPickerFavorite, Chord::Favorite),
        (KeyAction::ModelPickerZdr, Chord::Zdr),
        (KeyAction::ModelPickerRefresh, Chord::Refresh),
        (KeyAction::ModelPickerKind, Chord::Capability),
        (KeyAction::ModelPickerAccount, Chord::Account),
        (KeyAction::ModelPickerLogout, Chord::Logout),
        (KeyAction::ModelPickerCompaction, Chord::Compaction),
    ]
    .into_iter()
    .find(|(action, _)| {
        state
            .keymap
            .bindings_for(*action)
            .iter()
            .any(|binding| crate::binding::matches_key(binding, key))
    })
    .map(|(_, chord)| chord)
}

/// The highlighted model, owned, so the handler can mutate `state` after.
fn highlighted(state: &AppState, palette: &ModelPalette) -> Option<ModelInfo> {
    let rows = palette.rows(&Sources::of(state));
    palette.selected(&rows).and_then(Row::model).cloned()
}

/// The provider a provider chord acts on: the scope's, else the highlighted
/// model's.
fn focused_provider(state: &AppState, palette: &ModelPalette) -> Option<String> {
    match &palette.scope {
        Scope::Provider(id) => Some(id.clone()),
        Scope::Roles | Scope::All | Scope::Favourites => {
            highlighted(state, palette).map(|model| model.route.provider)
        }
    }
}

/// The view the body shows for the palette's scope.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Models,
    Roles,
    SignIn,
}

fn view_of(state: &AppState, palette: &ModelPalette) -> View {
    match &palette.scope {
        Scope::Roles if palette.assigning.is_none() => View::Roles,
        Scope::Provider(id) if !palette.catalog(&Sources::of(state)).signed_in(id.as_str()) => {
            View::SignIn
        }
        Scope::Roles | Scope::All | Scope::Favourites | Scope::Provider(_) => View::Models,
    }
}

fn handle(state: &mut AppState, palette: &mut ModelPalette, key: KeyEvent) -> (Vec<Action>, bool) {
    // A pending logout lives for exactly one key: its chord again confirms,
    // anything else (Esc included) only cancels it.
    if let Some(provider) = palette.confirm_logout.take() {
        if matches!(chord_of(state, key), Some(Chord::Logout)) {
            return (logout(state, provider), false);
        }
        if key.code == KeyCode::Esc {
            return (vec![], false);
        }
    }
    // The chord that opened the picker closes it again, like Esc — when it
    // is a chord: a binding rebound to a bare letter still types into the
    // search.
    let chord = key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    if chord
        && state
            .keymap
            .bindings_for(KeyAction::ModelPicker)
            .iter()
            .any(|binding| crate::binding::matches_key(binding, key))
    {
        return (vec![], true);
    }
    palette.settle_scope(&Sources::of(state));
    if palette.strip.is_some() {
        return handle_strip(state, palette, key);
    }
    if let Some(chord) = chord_of(state, key) {
        return (on_chord(state, palette, chord), false);
    }
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let typing = !(alt || ctrl);
    match key.code {
        KeyCode::F(5) => return (vec![Action::Send(Request::RefreshModels)], false),
        KeyCode::Left if alt => {
            palette.step_kind(-1);
            return (vec![], false);
        }
        KeyCode::Right if alt => {
            palette.step_kind(1);
            return (vec![], false);
        }
        KeyCode::Esc => return (vec![], escape(palette)),
        KeyCode::Tab | KeyCode::BackTab => {
            palette.pane = match palette.pane {
                Pane::Sidebar => Pane::List,
                Pane::List => Pane::Sidebar,
            };
            return (vec![], false);
        }
        KeyCode::Left => {
            palette.pane = Pane::Sidebar;
            return (vec![], false);
        }
        KeyCode::Right => {
            if view_of(state, palette) != View::SignIn {
                palette.pane = Pane::List;
            }
            return (vec![], false);
        }
        _ => {}
    }
    let step = match key.code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        KeyCode::Char('p') if ctrl => Some(-1),
        KeyCode::Char('n') if ctrl => Some(1),
        KeyCode::PageUp => Some(-PAGE),
        KeyCode::PageDown => Some(PAGE),
        KeyCode::Home => Some(-isize::MAX / 2),
        KeyCode::End => Some(isize::MAX / 2),
        _ => None,
    };
    if let Some(step) = step {
        move_in_pane(state, palette, step);
        return (vec![], false);
    }
    match key.code {
        KeyCode::Enter => return enter(state, palette),
        KeyCode::Backspace | KeyCode::Delete if palette.query.is_empty() => {
            if palette.pane == Pane::List && view_of(state, palette) == View::Roles {
                return (
                    model_palette_roles::clear(state, palette.selected_role()),
                    false,
                );
            }
        }
        KeyCode::Backspace => {
            palette.backspace();
            palette.widen_if_empty(&Sources::of(state));
        }
        KeyCode::Char(c) if typing => {
            palette.push_char(c);
            palette.widen_if_empty(&Sources::of(state));
        }
        _ => {}
    }
    (vec![], false)
}

/// Esc, one step at a time; `true` closes the picker.
fn escape(palette: &mut ModelPalette) -> bool {
    if palette.assigning.is_some() {
        back_to_roles(palette);
        return false;
    }
    if !palette.query.is_empty() {
        palette.clear_query();
        return false;
    }
    true
}

/// ↑/↓ and friends, in whichever pane has the focus. The sidebar moves the
/// scope one entry at a time, clamped at its ends; landing on Roles ends an
/// assignment (scoping helps find the model to assign, Roles is not a scope).
fn move_in_pane(state: &AppState, palette: &mut ModelPalette, step: isize) {
    match palette.pane {
        Pane::Sidebar => {
            let side = palette.catalog(&Sources::of(state)).sidebar();
            let next = step_scope(&side, &palette.scope, step);
            if next == Scope::Roles {
                palette.assigning = None;
            }
            palette.set_scope(next);
        }
        Pane::List => match view_of(state, palette) {
            View::Roles => palette.move_role(step),
            View::Models => {
                let src = Sources::of(state);
                palette.move_by(step, &palette.rows(&src));
            }
            View::SignIn => {}
        },
    }
}

fn enter(state: &mut AppState, palette: &mut ModelPalette) -> (Vec<Action>, bool) {
    let view = view_of(state, palette);
    if let (View::SignIn, Scope::Provider(provider)) = (view, &palette.scope) {
        let provider = provider.clone();
        return (sign_in(palette, provider), false);
    }
    if palette.pane == Pane::Sidebar {
        palette.pane = Pane::List;
        return (vec![], false);
    }
    match view {
        View::Roles => {
            start_assign(state, palette);
            (vec![], false)
        }
        View::Models => enter_model(state, palette),
        View::SignIn => (vec![], false),
    }
}

fn on_chord(state: &mut AppState, palette: &mut ModelPalette, chord: Chord) -> Vec<Action> {
    match chord {
        Chord::Favorite => toggle_mark(state, palette, Mark::Favorite),
        Chord::Zdr => toggle_mark(state, palette, Mark::Zdr),
        // The reply lands like `ListModels`; dispatch marks the list in
        // flight, so the title badges `loading…` while it runs.
        Chord::Refresh => vec![Action::Send(Request::RefreshModels)],
        Chord::Capability => {
            palette.cycle_capability();
            vec![]
        }
        Chord::Account => account(state, palette),
        Chord::Compaction => match highlighted(state, palette) {
            Some(model) if model.kind != ModelKind::Chat => {
                refuse_non_chat(state, &model.route, model.kind);
                vec![]
            }
            Some(model) => model_palette_roles::toggle(state, Role::Compaction, &model.route),
            None => vec![],
        },
        Chord::Logout => {
            palette.confirm_logout = focused_provider(state, palette).filter(|id| {
                state
                    .auth_providers
                    .iter()
                    .any(|info| info.id == *id && !info.accounts.is_empty())
            });
            vec![]
        }
    }
}

/// An embedding or image model cannot hold a conversation: say so, and keep
/// the palette open on it.
fn refuse_non_chat(state: &mut AppState, route: &ModelRoute, kind: ModelKind) {
    state.push_notice_with_level(
        ToastLevel::Warn,
        t!(
            "app-cmd-model-not-chat",
            route = route.to_string(),
            kind = kind.as_str()
        ),
    );
}

fn sign_in(palette: &mut ModelPalette, provider: String) -> Vec<Action> {
    palette.login = Some(LoginLine {
        provider: provider.clone(),
        text: t!("tui-login-starting"),
        failed: false,
    });
    vec![Action::Send(Request::Login { provider })]
}

/// The account chord: the next stored account, or — with one or none — a
/// sign-in that adds another.
fn account(state: &AppState, palette: &mut ModelPalette) -> Vec<Action> {
    let Some(info) = focused_provider(state, palette)
        .and_then(|id| state.auth_providers.iter().find(|info| info.id == id))
        .cloned()
    else {
        return vec![];
    };
    if info.accounts.len() < 2 {
        return sign_in(palette, info.id);
    }
    let current = info
        .active
        .as_ref()
        .and_then(|active| info.accounts.iter().position(|acc| acc == active))
        .unwrap_or(0);
    let label = info.accounts[(current + 1) % info.accounts.len()].clone();
    vec![Action::Send(Request::SetAuthAccount {
        provider: info.id,
        label,
    })]
}

/// The confirming press: sign `provider` out, if it still has an account.
fn logout(state: &AppState, provider: String) -> Vec<Action> {
    let Some(info) = state
        .auth_providers
        .iter()
        .find(|info| info.id == provider && !info.accounts.is_empty())
    else {
        return vec![];
    };
    vec![Action::Send(Request::Logout {
        provider: info.id.clone(),
        label: info.active.clone(),
    })]
}

/// The per-model flag a mark chord toggles.
#[derive(Clone, Copy)]
enum Mark {
    Zdr,
    Favorite,
}

/// Toggle `mark` on the highlighted model, persist it, and send
/// `SetModelFlag` so the daemon enforces the same flag. The ZDR gate mirrors
/// the daemon's: the active route cannot lose its mark while ZDR is on.
fn toggle_mark(state: &mut AppState, palette: &ModelPalette, mark: Mark) -> Vec<Action> {
    let Some(model) = highlighted(state, palette) else {
        return vec![];
    };
    let route = model.route;
    let key = route.to_string();
    let mut flags = state.model_flags.get(&key).copied().unwrap_or_default();
    match mark {
        Mark::Zdr => {
            let active = state.meta.as_ref().is_some_and(|meta| meta.model == route);
            if flags.zdr_capable && active && state.zdr_active() {
                state.push_notice_with_level(ToastLevel::Warn, t!("tui-models-zdr-unmark-active"));
                return vec![];
            }
            flags.zdr_capable = !flags.zdr_capable;
        }
        Mark::Favorite => flags.favorite = !flags.favorite,
    }
    if flags == pled_harness_types::ModelFlags::default() {
        state.model_flags.remove(&key);
    } else {
        state.model_flags.insert(key.clone(), flags);
    }
    state.save_pref_model_flags();
    vec![Action::Send(Request::SetModelFlag { model: key, flags })]
}

#[cfg(test)]
#[path = "keys_palette_tests.rs"]
mod keys_palette_tests;

#[cfg(test)]
#[path = "keys_palette_fusion_tests.rs"]
mod keys_palette_fusion_tests;

/// Alt+Z. Only `zdr = "session"` toggles; `always`/`off` are config-forced.
/// Enabling requires effective ZDR policy or user trust in an unknown route — otherwise the
/// model palette opens filtered to capable routes, and using one for the
/// session there sends `SetModel` then `SetZdr(true)` in order; Esc keeps ZDR
/// off.
pub(crate) fn toggle_zdr(state: &mut AppState) -> Vec<Action> {
    if state.config.zdr != pled_harness_types::ZdrMode::Session {
        return vec![];
    }
    let Some(meta) = state.meta.as_ref() else {
        return vec![];
    };
    // No optimistic `meta.zdr` write: a refused `SetZdr` emits no
    // `SessionUpdated` to undo it, so the badge waits for the daemon's.
    if meta.zdr {
        return vec![Action::Send(Request::SetZdr { enabled: false })];
    }
    let policy = state
        .models
        .iter()
        .find(|model| model.route == meta.model)
        .and_then(|model| model.privacy.zdr);
    let capable = state
        .model_flags
        .get(&meta.model.to_string())
        .copied()
        .unwrap_or_default()
        .allows_zdr(policy, state.config.privacy.zdr_only);
    if capable {
        vec![Action::Send(Request::SetZdr { enabled: true })]
    } else {
        open(state, Opening::Zdr)
    }
}
