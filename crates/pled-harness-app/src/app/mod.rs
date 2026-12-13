//! UI-agnostic daemon/session orchestration: attach lifecycle, action dispatch,
//! prompt submission and barriers, reply folding, background response handling,
//! panel/history paging, and seq-gap resync.

pub mod attach;
pub mod bg_response;
pub mod dispatch;
pub mod panel;
pub mod prompt;
pub mod reply;
pub mod resync;

pub use attach::{AttachRequest, AttachRequestKind};
pub use bg_response::{BgResponse, dedup_actions, handle_bg_response};
pub use reply::ReplyScope;

use crate::action::Action;
use crate::state::EventHooks;

/// Frontend-specific hooks consulted by the orchestration layer while
/// dispatching [`Action`]s and folding [`BgResponse`]s.
///
/// Extends [`EventHooks`] so a single frontend hooks value can drive both
/// daemon event folding and background reply/dispatch handling.
pub trait OrchestrationHooks: EventHooks {
    /// Frontend-specific background response payload carried by
    /// `BgResponse::Frontend`.
    type FrontendBg;

    /// Reset the GUI's per-session state on a session switch.
    fn on_leave_session(&mut self) {}

    /// Insert returned command text or a prompt that could not be queued.
    fn on_prompt_inserted(&mut self, _text: String) {}

    /// Optional frontend keybinding hint shown in the onboarding notice for
    /// reopening the model picker (e.g. `"ctrl+m"`).
    fn reopen_model_picker_hint(&self) -> Option<String> {
        None
    }

    /// Called when no model is configured and onboarding begins; returns any
    /// follow-up actions the frontend's model/login picker needs (e.g. `ListAuth`).
    fn on_onboarding_started(&mut self) -> Vec<Action> {
        Vec::new()
    }

    /// Older transcript history was prepended, shifting cell indices by `shift`.
    fn on_history_prepended(&mut self, _shift: usize) {}

    /// Session list changed (delete/rename/search) so frontend search indices can refresh.
    fn on_sessions_changed(&mut self) {}

    /// Project file index walk completed so frontend search indices can refresh.
    fn on_file_index_ready(&mut self) {}

    /// Frontend-specific background response (`BgResponse::Frontend`).
    fn on_frontend_bg(&mut self, _bg: Self::FrontendBg) {}
}

impl OrchestrationHooks for () {
    type FrontendBg = ();
}
