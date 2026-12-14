//! The terminal states a message admission is stored with
//! (`message_admissions.terminal_stop`). One owner for the strings: every
//! writer goes through [`AdmissionStop::as_str`], every reader through
//! [`AdmissionStop::parse`], so a new state cannot be written without a reader
//! deciding what it means.

use pled_harness_types::TurnStop;

/// How an admission ended, as persisted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdmissionStop {
    Completed,
    Interrupted,
    Failed,
    /// Closed by recovery after a restart because the assistant's answer was
    /// already complete in history; the turn that produced it ended normally.
    Recovered,
}

impl AdmissionStop {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
            Self::Recovered => "recovered",
        }
    }

    pub(crate) fn parse(stored: &str) -> Option<Self> {
        match stored {
            "completed" => Some(Self::Completed),
            "interrupted" => Some(Self::Interrupted),
            "failed" => Some(Self::Failed),
            "recovered" => Some(Self::Recovered),
            _ => None,
        }
    }

    pub(crate) fn from_turn(stop: &TurnStop) -> Self {
        match stop {
            TurnStop::Completed => Self::Completed,
            TurnStop::Interrupted => Self::Interrupted,
            TurnStop::Failed { .. } => Self::Failed,
        }
    }

    /// The failure message is not stored (it needs a schema change), so a
    /// `Failed` row reads back with a generic one.
    pub(crate) fn turn_stop(self) -> TurnStop {
        match self {
            Self::Completed | Self::Recovered => TurnStop::Completed,
            Self::Interrupted => TurnStop::Interrupted,
            Self::Failed => TurnStop::Failed {
                message: "admitted turn failed".into(),
            },
        }
    }
}

/// What a terminal admission row says about its turn. A NULL or unknown value
/// is never shown as a success: nothing in this crate writes one (a terminal
/// write always carries a stop), so it is a row from a newer or damaged store
/// and reads as a failure with the reason named.
pub(crate) fn turn_stop_from_stored(stored: Option<&str>) -> TurnStop {
    match stored.map(|value| (value, AdmissionStop::parse(value))) {
        Some((_, Some(stop))) => stop.turn_stop(),
        Some((value, None)) => {
            log::warn!("admission has an unknown terminal stop {value:?}");
            TurnStop::Failed {
                message: format!("admitted turn ended with an unknown stop {value:?}"),
            }
        }
        None => TurnStop::Failed {
            message: "admitted turn ended without a recorded stop".into(),
        },
    }
}

#[cfg(test)]
#[path = "admission_stop_tests.rs"]
mod admission_stop_tests;
