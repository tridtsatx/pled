//! Toasts, transcript notices, background-completion reports, login progress,
//! and turn-alert classification.

use std::time::Instant;

use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{Event, ToastLevel, TranscriptKind, TurnStop};

use super::transcript::TranscriptRender;
use super::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, ClientState, EventHooks,
};

/// What wants the user's attention when the frontend window is unfocused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    TurnEnded,
    Permission,
    Question,
}

/// The alert a finished main turn makes: none for a turn the user stopped or
/// one shorter than `after_secs` (an unknown length counts as long).
pub fn turn_alert(stop: &TurnStop, elapsed_ms: Option<u64>, after_secs: u64) -> Option<String> {
    if elapsed_ms.is_some_and(|ms| ms < after_secs.saturating_mul(1000)) {
        return None;
    }
    match stop {
        TurnStop::Completed => Some(t!("app-notice-turn-finished")),
        TurnStop::Failed { message } => Some(t!("app-notice-turn-failed", message = message)),
        TurnStop::Interrupted => None,
    }
}

/// A background job shorter than this is not reported in the transcript: it is
/// over before the reader could act on it, and the rail already carried it.
pub const BACKGROUND_NOTICE_MIN_MS: u64 = 30_000;

/// Whether a finished background job earns a transcript line. Failures always do,
/// however brief: a command that died immediately is exactly what must be seen.
pub fn background_worth_reporting(outcome: BackgroundOutcome, duration_ms: u64) -> bool {
    match outcome {
        BackgroundOutcome::Completed => duration_ms >= BACKGROUND_NOTICE_MIN_MS,
        BackgroundOutcome::Failed | BackgroundOutcome::Killed => true,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub level: ToastLevel,
    pub title: String,
    pub detail: Option<String>,
    /// Liveness link to an input token (e.g. `[Image 3]`): once the label is
    /// gone from the input text the toast is dead — a "pasted" line must not
    /// outlive the token it describes.
    pub token_label: Option<String>,
    /// When set, this toast represents an in-flight OAuth login for the named provider
    /// that can be cancelled via `Request::CancelLogin`.
    pub cancel_login_provider: Option<String>,
    pub shown_at: Instant,
    /// How many identical pushes this toast stands for (>= 1): a repeated
    /// failure refreshes the one toast instead of stacking copies.
    pub count: u32,
}

impl Toast {
    /// The `\u{d7}3` suffix a coalesced toast carries; `None` for a single one.
    pub fn count_label(&self) -> Option<String> {
        (self.count > 1).then(|| format!("\u{d7}{}", self.count))
    }
}

pub const TOAST_TTL_SECS: u64 = 6;
pub const TOAST_MAX: usize = 2;
/// Toast exit window: the strip line fades to `theme.faint` this long before
/// expiry.
pub const TOAST_EXIT_MS: u64 = 800;

impl<T: TranscriptRender, D> ClientState<T, D> {
    pub fn apply_login_progress_with(
        &mut self,
        provider: String,
        stage: pled_harness_types::LoginStage,
        now: Instant,
        hooks: &mut impl EventHooks,
    ) {
        hooks.on_login_progress(&provider, &stage);
        match stage {
            pled_harness_types::LoginStage::OpenUrl { url, opened } => {
                let detail = if opened {
                    t!("app-login-opened-browser", provider = &provider, url = &url)
                } else {
                    t!("app-login-open-url", provider = &provider, url = &url)
                };
                self.push_toast(ToastLevel::Info, t!("app-login-title"), Some(detail), now);
            }
            pled_harness_types::LoginStage::Waiting => {
                self.toasts
                    .retain(|t| t.cancel_login_provider.as_deref() != Some(provider.as_str()));
                let detail = t!("app-login-waiting", provider = &provider);
                self.push_toast_inner(
                    ToastLevel::Info,
                    t!("app-login-title"),
                    Some(detail),
                    None,
                    Some(provider),
                    now,
                );
            }
            pled_harness_types::LoginStage::Exchanging => {
                self.toasts
                    .retain(|t| t.cancel_login_provider.as_deref() != Some(provider.as_str()));
                self.push_toast(
                    ToastLevel::Info,
                    t!("app-login-title"),
                    Some(t!("app-login-exchanging", provider = &provider)),
                    now,
                );
            }
            pled_harness_types::LoginStage::Done { label } => {
                self.toasts
                    .retain(|t| t.cancel_login_provider.as_deref() != Some(provider.as_str()));
                self.push_toast(
                    ToastLevel::Success,
                    t!("app-login-signed-in"),
                    Some(label),
                    now,
                );
            }
            pled_harness_types::LoginStage::Failed { message } => {
                self.toasts
                    .retain(|t| t.cancel_login_provider.as_deref() != Some(provider.as_str()));
                if message == "Sign-in cancelled" {
                    self.push_toast(
                        ToastLevel::Info,
                        t!("app-login-cancelled", provider = &provider),
                        None,
                        now,
                    );
                } else {
                    self.push_toast(
                        ToastLevel::Error,
                        t!("app-login-failed", provider = &provider),
                        Some(message),
                        now,
                    );
                }
            }
        }
        self.dirty = true;
    }

    pub fn push_toast(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        now: Instant,
    ) {
        self.push_toast_inner(level, title, detail, None, None, now);
    }

    /// `push_toast` plus a liveness link: the toast expires early once
    /// `token_label` leaves the input text (token deleted or submitted).
    pub fn push_toast_linked(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        now: Instant,
        token_label: String,
    ) {
        self.push_toast_inner(level, title, detail, Some(token_label), None, now);
    }

    fn push_toast_inner(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        token_label: Option<String>,
        cancel_login_provider: Option<String>,
        now: Instant,
    ) {
        // The same message again (a request retried, three callers failing the
        // same way): replace the live toast in place, newest, with a count.
        let mut count = 1;
        if let Some(pos) = self.toasts.iter().position(|t| {
            now.saturating_duration_since(t.shown_at).as_secs() < TOAST_TTL_SECS
                && t.level == level
                && t.title == title
                && t.detail == detail
                && t.token_label == token_label
                && t.cancel_login_provider == cancel_login_provider
        }) && let Some(prev) = self.toasts.remove(pos)
        {
            count = prev.count.saturating_add(1);
        }
        let toast = Toast {
            level,
            title,
            detail,
            token_label,
            cancel_login_provider,
            shown_at: now,
            count,
        };
        self.toasts.push_back(toast);
        while self.toasts.len() > TOAST_MAX {
            self.toasts.pop_front();
        }
        self.dirty = true;
    }

    /// Drop expired toasts and toasts whose linked token left the input;
    /// returns true when something changed.
    pub fn expire_toasts(&mut self, now: Instant) -> bool {
        let before = self.toasts.len();
        let input_text = self.input.text.clone();
        self.toasts.retain(|t| {
            now.saturating_duration_since(t.shown_at).as_secs() < TOAST_TTL_SECS
                && t.token_label
                    .as_ref()
                    .is_none_or(|label| input_text.contains(label.as_str()))
        });
        let changed = self.toasts.len() != before;
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// Whether a toast sits inside its fade-out window, i.e. the fast tick
    /// has visible work. Bounded: the last `TOAST_EXIT_MS` of each toast.
    pub fn toast_needs_anim(&self, now: Instant) -> bool {
        let ttl_ms = TOAST_TTL_SECS * 1000;
        self.toasts.iter().any(|t| {
            let age = now.saturating_duration_since(t.shown_at).as_millis() as u64;
            ttl_ms.saturating_sub(age) < TOAST_EXIT_MS
        })
    }

    pub fn push_notice(&mut self, text: String) {
        self.push_notice_with_level(ToastLevel::Info, text);
    }

    /// The one way a notice enters the transcript: it is the answer to
    /// something the user just did, so the view scrolls to it even when the
    /// user was reading further up.
    pub fn push_notice_with_level(&mut self, level: ToastLevel, text: String) {
        let now = now_ms();
        self.transcript.push_cell(Cell {
            id: now,
            kind: CellKind::Item(TranscriptKind::Notice { level, text }),
            version: 0,
            ts_ms: now,
            stats: None,
            perm_explain: None,
        });
        self.transcript.scroll_to_bottom();
        self.dirty = true;
    }

    /// A [`CellKind::WarnBlock`] at the end of the transcript, scrolled to like
    /// any notice.
    pub fn push_warn_block(&mut self, text: String) {
        let now = now_ms();
        self.transcript.push_cell(Cell {
            id: now,
            kind: CellKind::WarnBlock(text),
            version: 0,
            ts_ms: now,
            stats: None,
            perm_explain: None,
        });
        self.transcript.scroll_to_bottom();
        self.dirty = true;
    }

    /// Observe background tasks and subagents ending and record a line in the transcript.
    ///
    /// Only tasks that went to the background count: a foreground command (a plain
    /// `bash` call) is a task too, and its tool row already shows how it ended, so a
    /// line for it would say the same thing twice.
    /// Only jobs that actually ran for a while are worth interrupting the reader
    /// for: anything shorter than `BACKGROUND_NOTICE_MIN_MS` finished about as
    /// fast as reading about it would take, and the rail already showed it. The
    /// line is the only report — the toast that used to accompany it said the
    /// same thing twice.
    pub fn observe_background_completion(&mut self, event: &Event) {
        match event {
            Event::TaskUpdated(info) if info.status.is_terminal() && info.backgrounded => {
                let was_terminal = self
                    .rail
                    .task(&info.id)
                    .is_some_and(|task| task.status.is_terminal());
                if was_terminal {
                    return;
                }
                let outcome = match info.status {
                    pled_harness_types::TaskStatus::Completed => {
                        if info.exit_code.unwrap_or(0) == 0 {
                            BackgroundOutcome::Completed
                        } else {
                            BackgroundOutcome::Failed
                        }
                    }
                    pled_harness_types::TaskStatus::Failed => BackgroundOutcome::Failed,
                    pled_harness_types::TaskStatus::Killed => BackgroundOutcome::Killed,
                    pled_harness_types::TaskStatus::Running => return,
                };
                let duration_ms = info.duration_ms(now_ms());
                if !background_worth_reporting(outcome, duration_ms) {
                    return;
                }
                let label = if info.command.is_empty() {
                    info.label.clone()
                } else {
                    info.command.clone()
                };
                self.push_background_result(BackgroundResult {
                    kind: BackgroundKind::Task,
                    label,
                    outcome,
                    exit_code: info.exit_code,
                    duration_ms,
                });
            }
            Event::AgentUpdated(info) if !info.id.is_main() && !info.status.is_live() => {
                let was_finished = self
                    .rail
                    .agent(&info.id)
                    .is_some_and(|agent| !agent.status.is_live());
                if was_finished {
                    return;
                }
                let outcome = match info.status {
                    pled_harness_types::AgentStatus::Finished => BackgroundOutcome::Completed,
                    pled_harness_types::AgentStatus::Stopped => BackgroundOutcome::Killed,
                    pled_harness_types::AgentStatus::Failed => BackgroundOutcome::Failed,
                    pled_harness_types::AgentStatus::Idle
                    | pled_harness_types::AgentStatus::Thinking
                    | pled_harness_types::AgentStatus::RunningTool
                    | pled_harness_types::AgentStatus::WaitingApproval
                    | pled_harness_types::AgentStatus::WaitingParent => return,
                };
                let duration_ms = info.duration_ms(now_ms());
                if !background_worth_reporting(outcome, duration_ms) {
                    return;
                }
                self.push_background_result(BackgroundResult {
                    kind: BackgroundKind::Agent,
                    label: info.name.clone(),
                    outcome,
                    exit_code: None,
                    duration_ms,
                });
            }
            _ => {}
        }
    }

    fn push_background_result(&mut self, result: BackgroundResult) {
        let now = now_ms();
        self.transcript.push_cell(Cell {
            id: now,
            kind: CellKind::BackgroundResult(result),
            version: 0,
            ts_ms: now,
            stats: None,
            perm_explain: None,
        });
        self.transcript.scroll_to_bottom();
        self.dirty = true;
    }
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod notices_tests;
