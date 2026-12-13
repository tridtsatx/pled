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

use std::path::Path;

use pled_harness_types::ImageSource;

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

    /// Called immediately after `ClientState::leave_active_slot()` during a
    /// session switch so the frontend can reset its per-session UI state.
    fn on_leave_active_slot(&mut self) {}

    /// Resolve frontend-managed prompt tokens (such as `[Image N]` clipboard
    /// attachments) before a `Request::UserMessage` is sent to the daemon.
    fn resolve_user_message(
        &mut self,
        text: String,
        images: Vec<ImageSource>,
    ) -> (String, Vec<ImageSource>) {
        (text, images)
    }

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
    fn on_history_prepended(&mut self, _shift: usize, _agent_replaces_dialog: bool) {}

    /// Session list changed (delete/rename/search) so frontend search indices can refresh.
    fn on_sessions_changed(&mut self) {}

    /// Project file index walk completed so frontend search indices can refresh.
    fn on_file_index_ready(&mut self) {}

    /// Deferred clipboard copy completed.
    fn on_copy_done(&mut self, _auto: bool, _chars: usize) {}

    /// Frontend-specific background response (`BgResponse::Frontend`).
    fn on_frontend_bg(&mut self, _bg: Self::FrontendBg) {}

    /// Run an interactive shell command (`!vim`, `!!cmd`). Returns
    /// `Some((exit_code, optional_error_output))` to record in the transcript,
    /// or `None` when the frontend does not support interactive takeover.
    fn run_bash_interactive(
        &mut self,
        _command: &str,
        _cwd: &Path,
    ) -> Option<(Option<i32>, Option<String>)> {
        None
    }
}

impl OrchestrationHooks for () {
    type FrontendBg = ();
}
