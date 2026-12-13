//! Shared session field limits, validation errors and truncation.

use std::fmt;

use crate::model::ModelRoute;

/// Caps every session DTO field is held to. These DTOs are written by a model, a
/// tool, a plugin or a client, stored, rendered, and often handed straight back to
/// the model, so each one states the ceiling its contract has to survive: a name
/// in a rail, a command in a row, a diff preview in a pane, a detail block in a
/// prompt. [`check_chars`], [`check_bytes`] and [`check_count`] are what
/// [`LimitError`] comes from, and each `validate` names the field that broke.
pub const ID_MAX_CHARS: usize = 128;
pub const NAME_MAX_CHARS: usize = 120;
pub const TITLE_MAX_CHARS: usize = 200;
pub const TEXT_MAX_CHARS: usize = 4_000;
pub const SUMMARY_MAX_CHARS: usize = 2_000;
pub const PATH_MAX_BYTES: usize = 4_096;
pub const DETAIL_MAX_BYTES: usize = 64 * 1024;
/// Steps in a plan. A plan longer than this is a model looping, not a plan.
pub const PLAN_MAX_ITEMS: usize = 500;

/// How a field is measured against its cap: characters for what a human reads,
/// bytes for what is stored or fed to a model, items for what is collected,
/// seconds for what the scheduler waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitUnit {
    Chars,
    Bytes,
    Items,
    Seconds,
}

impl fmt::Display for LimitUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chars => f.write_str("chars"),
            Self::Bytes => f.write_str("bytes"),
            Self::Items => f.write_str("items"),
            Self::Seconds => f.write_str("seconds"),
        }
    }
}

/// A DTO field past the cap its contract sets. `pled-harness-types` carries no error
/// crate, so `Display` is spelled out the way `question` and `cron_expr` do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitError {
    pub field: &'static str,
    pub actual: usize,
    pub limit: usize,
    pub unit: LimitUnit,
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is {} {} over the limit of {} {}",
            self.field, self.actual, self.unit, self.limit, self.unit
        )
    }
}

impl std::error::Error for LimitError {}

/// Build the error a capped field produces, for callers that measure something
/// the three `check_*` helpers do not cover.
pub fn limit_error(
    field: &'static str,
    actual: usize,
    limit: usize,
    unit: LimitUnit,
) -> LimitError {
    LimitError {
        field,
        actual,
        limit,
        unit,
    }
}

/// Hold a human-facing string to `max` characters.
pub fn check_chars(field: &'static str, value: &str, max: usize) -> Result<(), LimitError> {
    let actual = value.chars().count();
    if actual > max {
        return Err(limit_error(field, actual, max, LimitUnit::Chars));
    }
    Ok(())
}

/// Hold a stored or model-facing string to `max` bytes.
pub fn check_bytes(field: &'static str, value: &str, max: usize) -> Result<(), LimitError> {
    let actual = value.len();
    if actual > max {
        return Err(limit_error(field, actual, max, LimitUnit::Bytes));
    }
    Ok(())
}

/// Hold a collection to `max` entries.
pub fn check_count(field: &'static str, actual: usize, max: usize) -> Result<(), LimitError> {
    if actual > max {
        return Err(limit_error(field, actual, max, LimitUnit::Items));
    }
    Ok(())
}

/// Cut a string to `max` characters, for the display paths that cannot refuse a
/// DTO they were handed.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// Hold a model route's two halves to the caps of the session DTOs.
pub fn check_route(route: &ModelRoute) -> Result<(), LimitError> {
    check_chars("model provider", &route.provider, NAME_MAX_CHARS)?;
    check_chars("model name", &route.model, NAME_MAX_CHARS)
}
