//! Attention signal (audit #10): while the terminal window is unfocused, a
//! finished turn, a permission request or a question rings the terminal — a
//! desktop notification (OSC 777, OSC 9 or kitty's OSC 99) plus the bell — and
//! the window title carries the session and its state.
//!
//! Focus comes from the terminal's focus reports (`terminal.rs` enables them);
//! a terminal that never reports focus counts as focused, so nothing rings.
//! Everything here is pure: the event loop takes the bytes and writes them
//! between frames. No timers: alerts are made by events, the title is compared
//! on the loop's own iterations.

use std::time::Instant;

use pled_harness_types::config::{NotifyMode, UiConfig};
use pled_harness_types::{SessionStatusKind, TurnStop};

use crate::state::AppState;

#[cfg(test)]
#[path = "notify_tests.rs"]
mod notify_tests;

/// Longest session title put in a notification or the window title.
const TITLE_MAX_CHARS: usize = 60;
/// Longest notification body.
const BODY_MAX_CHARS: usize = 200;

const BEL: &[u8] = b"\x07";
const ST: &str = "\x1b\\";

/// A desktop-notification escape the terminal understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Osc {
    /// `OSC 777 ; notify ; title ; body` — foot, WezTerm, Ghostty, VTE, urxvt.
    Osc777,
    /// `OSC 9 ; text` — iTerm2, Windows Terminal.
    Osc9,
    /// kitty's own protocol.
    Osc99,
}

/// What the terminal is, as far as notifications care. Read once at start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermIdentity {
    /// What `ui.notify = auto` sends; `None` rings the bell only.
    pub auto: Option<Osc>,
    /// Inside tmux an OSC reaches the outer terminal only wrapped in a DCS
    /// passthrough (and with `allow-passthrough on`).
    pub tmux: bool,
}

impl TermIdentity {
    pub fn detect() -> Self {
        Self::from_env(|key| std::env::var(key).ok())
    }

    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Self {
        let term = get("TERM").unwrap_or_default();
        let program = get("TERM_PROGRAM").unwrap_or_default();
        let auto = if get("KITTY_WINDOW_ID").is_some() || term == "xterm-kitty" {
            Some(Osc::Osc99)
        } else if program == "iTerm.app" || get("WT_SESSION").is_some() {
            Some(Osc::Osc9)
        } else if matches!(program.as_str(), "WezTerm" | "ghostty")
            || term.starts_with("foot")
            || term.starts_with("rxvt")
            || get("VTE_VERSION").is_some()
        {
            Some(Osc::Osc777)
        } else {
            None
        };
        Self {
            auto,
            tmux: get("TMUX").is_some(),
        }
    }
}

pub use pled_harness_app::state::{AlertKind, turn_alert};

fn alert_bit(kind: AlertKind) -> u8 {
    match kind {
        AlertKind::TurnEnded => 1,
        AlertKind::Permission => 2,
        AlertKind::Question => 4,
    }
}

#[derive(Debug)]
pub struct Attention {
    focused: bool,
    /// Kinds already rung since focus was lost.
    sent: u8,
    /// Bodies waiting for the loop; at most one per kind.
    pending: Vec<String>,
    /// The title last written, so it is sent on change only.
    title: Option<String>,
    pub identity: TermIdentity,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            focused: true,
            sent: 0,
            pending: Vec::new(),
            title: None,
            identity: TermIdentity::default(),
        }
    }
}

impl Attention {
    pub fn focused(&self) -> bool {
        self.focused
    }

    /// A focus report from the terminal. Coming back re-arms every kind and
    /// drops what was not written yet: the user is looking now.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if focused {
            self.sent = 0;
            self.pending.clear();
        }
    }

    /// Whether alerts wait to be written.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Ask for the user's attention, if they are away and this kind has not
    /// rung since they left.
    pub fn alert(&mut self, kind: AlertKind, body: &str) {
        let bit = alert_bit(kind);
        if self.focused || self.sent & bit != 0 {
            return;
        }
        self.sent |= bit;
        self.pending.push(clean(body, BODY_MAX_CHARS));
    }

    /// The bytes to write now: pending alerts in the configured mode, then the
    /// window title when it changed. `None` when there is nothing to write.
    pub fn take_output(
        &mut self,
        ui: &UiConfig,
        session: Option<&str>,
        title: &str,
    ) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let osc = match ui.notify {
            NotifyMode::Auto => self.identity.auto,
            NotifyMode::Osc777 => Some(Osc::Osc777),
            NotifyMode::Osc9 => Some(Osc::Osc9),
            NotifyMode::Bell | NotifyMode::Off => None,
        };
        let heading = match session {
            Some(session) => format!("pled · {}", clean(session, TITLE_MAX_CHARS)),
            None => "pled".to_string(),
        };
        for body in self.pending.drain(..) {
            if ui.notify == NotifyMode::Off {
                continue;
            }
            if let Some(osc) = osc {
                let seq = notification(osc, &heading, &body);
                out.extend_from_slice(passthrough(&seq, self.identity.tmux).as_bytes());
            }
            out.extend_from_slice(BEL);
        }
        if ui.terminal_title {
            if self.title.as_deref() != Some(title) {
                out.extend_from_slice(format!("\x1b]2;{title}{ST}").as_bytes());
                self.title = Some(title.to_string());
            }
        } else {
            // Switched back on, it is written again at once.
            self.title = None;
        }
        (!out.is_empty()).then_some(out)
    }
}

/// What the event loop writes before its next frame: [`Attention::take_output`]
/// for this state.
pub fn pending_output(state: &mut AppState) -> Option<Vec<u8>> {
    let title = window_title(state);
    let session = if state.attention.has_pending() {
        state.meta.as_ref().map(|meta| meta.title())
    } else {
        None
    };
    state
        .attention
        .take_output(&state.core.config.ui, session.as_deref(), &title)
}

/// The main agent's turn ended at `now`: alert if it ran long enough.
pub fn note_turn_end(state: &mut AppState, stop: &TurnStop, now: Instant) {
    let elapsed = state
        .turn_started_at
        .map(|t| now.saturating_duration_since(t).as_millis() as u64);
    if let Some(body) = turn_alert(stop, elapsed, state.config.ui.notify_after_secs) {
        state.attention.alert(AlertKind::TurnEnded, &body);
    }
}

/// `pled · <session> · <state>`: `●` working, `?` waiting for the user,
/// `✓` idle. Reads state only.
pub fn window_title(state: &AppState) -> String {
    let mark = match session_state(state) {
        SessionStatusKind::NeedsInput => "?",
        SessionStatusKind::Working => "●",
        SessionStatusKind::Idle | SessionStatusKind::Done => "✓",
    };
    match state.meta.as_ref() {
        Some(meta) => format!("pled · {} · {mark}", clean(&meta.title(), TITLE_MAX_CHARS)),
        None => format!("pled · {mark}"),
    }
}

fn session_state(state: &AppState) -> SessionStatusKind {
    if state.has_pending_permission() || !state.questions.is_empty() {
        SessionStatusKind::NeedsInput
    } else if state.turn_active {
        SessionStatusKind::Working
    } else {
        SessionStatusKind::Idle
    }
}

fn notification(osc: Osc, heading: &str, body: &str) -> String {
    match osc {
        // `;` separates the fields: a heading containing one would push the
        // rest into the body.
        Osc::Osc777 => format!("\x1b]777;notify;{};{body}{ST}", heading.replace(';', ",")),
        Osc::Osc9 => format!("\x1b]9;{heading}: {body}{ST}"),
        // Title chunk, then the body chunk that completes notification `i`.
        Osc::Osc99 => {
            format!("\x1b]99;i=pled:d=0;{heading}{ST}\x1b]99;i=pled:p=body;{body}{ST}")
        }
    }
}

/// Wrap `seq` for tmux: a DCS passthrough with every ESC doubled.
fn passthrough(seq: &str, tmux: bool) -> String {
    if tmux {
        format!("\x1bPtmux;{}{ST}", seq.replace('\x1b', "\x1b\x1b"))
    } else {
        seq.to_string()
    }
}

/// Model- and user-written text going into an escape sequence: no control
/// characters (an ESC or BEL would end the sequence and inject the rest),
/// one line, bounded.
fn clean(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars * 4));
    for ch in text.chars().take(max_chars) {
        out.push(if ch.is_control() { ' ' } else { ch });
    }
    out
}
