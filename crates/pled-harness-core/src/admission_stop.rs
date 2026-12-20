//! The terminal states a message admission is stored with
//! (`message_admissions.terminal_stop` and `message_admissions.terminal_error`).
//! One owner for the strings: every writer goes through [`AdmissionStop::as_str`]
//! and [`AdmissionStop::error_message`], every reader through
//! [`AdmissionStop::parse`] / [`AdmissionStop::from_stored`], so a new state
//! cannot be written without a reader deciding what it means.

use pled_harness_store::queries::TERMINAL_ERROR_MAX_CHARS;
use pled_harness_types::TurnStop;

const DEFAULT_FAILED_MESSAGE: &str = "admitted turn failed";

fn bound_error_message(message: &str) -> &str {
    match message.char_indices().nth(TERMINAL_ERROR_MAX_CHARS) {
        Some((idx, _)) => &message[..idx],
        None => message,
    }
}

/// How an admission ended, as persisted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdmissionStop {
    Completed,
    Interrupted,
    Failed(String),
    /// Closed by recovery after a restart because the assistant's answer was
    /// already complete in history; the turn that produced it ended normally.
    Recovered,
}

impl AdmissionStop {
    pub(crate) fn failed(message: impl AsRef<str>) -> Self {
        Self::Failed(bound_error_message(message.as_ref()).to_owned())
    }

    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Failed(_) => "failed",
            Self::Recovered => "recovered",
        }
    }

    /// Bounded failure detail to persist in `message_admissions.terminal_error`,
    /// or `None` for non-failure stops (and empty messages, which fall back to
    /// the default failure text on read).
    pub(crate) fn error_message(&self) -> Option<&str> {
        match self {
            Self::Failed(message) => {
                let bounded = bound_error_message(message);
                (!bounded.is_empty()).then_some(bounded)
            }
            Self::Completed | Self::Interrupted | Self::Recovered => None,
        }
    }

    pub(crate) fn parse(stored: &str, error: Option<&str>) -> Option<Self> {
        match stored {
            "completed" => Some(Self::Completed),
            "interrupted" => Some(Self::Interrupted),
            "failed" => {
                let message = error
                    .filter(|message| !message.is_empty())
                    .map(bound_error_message)
                    .unwrap_or(DEFAULT_FAILED_MESSAGE);
                Some(Self::Failed(message.to_owned()))
            }
            "recovered" => Some(Self::Recovered),
            _ => None,
        }
    }

    pub(crate) fn from_turn(stop: &TurnStop) -> Self {
        match stop {
            TurnStop::Completed => Self::Completed,
            TurnStop::Interrupted => Self::Interrupted,
            TurnStop::Failed { message } => Self::failed(message),
        }
    }

    /// What a terminal admission row says about its turn. A NULL or unknown
    /// value is never shown as a success: nothing in this crate writes one (a
    /// terminal write always carries a stop), so it is a row from a newer or
    /// damaged store and reads as a failure with the reason named.
    pub(crate) fn from_stored(stop: Option<&str>, error: Option<&str>) -> Self {
        match stop.map(|value| (value, Self::parse(value, error))) {
            Some((_, Some(parsed))) => parsed,
            Some((value, None)) => {
                log::warn!("admission has an unknown terminal stop {value:?}");
                Self::Failed(format!(
                    "admitted turn ended with an unknown stop {value:?}"
                ))
            }
            None => Self::Failed("admitted turn ended without a recorded stop".into()),
        }
    }

    pub(crate) fn into_turn_stop(self) -> TurnStop {
        match self {
            Self::Completed | Self::Recovered => TurnStop::Completed,
            Self::Interrupted => TurnStop::Interrupted,
            Self::Failed(message) => {
                let message = if message.is_empty() {
                    DEFAULT_FAILED_MESSAGE.to_owned()
                } else {
                    message
                };
                TurnStop::Failed { message }
            }
        }
    }
}

pub(crate) fn turn_stop_from_stored(stored: Option<&str>, error: Option<&str>) -> TurnStop {
    AdmissionStop::from_stored(stored, error).into_turn_stop()
}

#[cfg(test)]
#[path = "admission_stop_tests.rs"]
mod admission_stop_tests;
