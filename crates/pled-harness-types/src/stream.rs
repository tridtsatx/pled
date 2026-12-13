//! Events a provider yields while streaming one assistant message.

use std::ops::{Add, AddAssign};

use serde::{Deserialize, Serialize};

use crate::ids::CallId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    MessageStart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    TextDelta {
        text: String,
    },
    ReasoningDelta {
        text: String,
    },
    ReasoningSignature {
        signature: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
    /// A tool call begins. `index` orders parallel calls inside one message.
    ToolCallStart {
        index: u32,
        id: CallId,
        name: String,
    },
    /// Raw JSON argument fragment for the call at `index`; concatenate in order.
    ToolCallArgsDelta {
        index: u32,
        delta: String,
    },
    Usage(Usage),
    MessageEnd {
        stop: StopReason,
    },
}

/// Why a model request is held back before it streams. Transient: the provider
/// reports it while it waits and clears it when the request goes out, so a
/// client shows it on its activity line instead of a bare spinner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProviderWait {
    /// A failed attempt is backed off: retry `attempt` of `max` goes out at
    /// `until_ms` (Unix milliseconds). `reason` is a short label of the
    /// failure (`429`, `503`, `rate limited`, `connection`, `timeout`).
    Retrying {
        attempt: u32,
        max: u32,
        until_ms: u64,
        reason: String,
    },
    /// Queued behind the account's concurrency limit or its rate-limit cooldown.
    Queued,
}

impl ProviderWait {
    /// What a client shows, `remaining_ms` before a retry goes out (ignored
    /// for `Queued`): `retrying in 12s · attempt 2/5 (429)`.
    pub fn label(&self, remaining_ms: u64) -> String {
        match self {
            Self::Retrying {
                attempt,
                max,
                reason,
                ..
            } => {
                let secs = remaining_ms.div_ceil(1000);
                let when = if secs == 0 {
                    "now".to_string()
                } else {
                    format!("in {secs}s")
                };
                format!("retrying {when} · attempt {attempt}/{max} ({reason})")
            }
            Self::Queued => "waiting for provider slot".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    ContentFilter,
    Other(String),
}

/// One request's (or a sum of requests') token counts, as the provider reported them.
///
/// Convention every adapter follows: `input_tokens` is the WHOLE prompt, the
/// cached part included, so `cache_read_tokens` and `cache_write_tokens` are
/// subsets of it (OpenAI's `prompt_tokens` already counts this way; Anthropic's
/// raw `input_tokens` does not and its adapter adds the cache counts back).
/// The uncached part is `input_tokens - cache_read_tokens - cache_write_tokens`.
/// Likewise `output_tokens` is the WHOLE output, reasoning included, and
/// `reasoning_tokens` the part of it spent thinking (OpenAI's `completion_tokens`
/// and Anthropic's `output_tokens` count this way; adapters whose vendor reports
/// them apart add thinking into the output): output is billed once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    pub fn is_empty(&self) -> bool {
        *self == Usage::default()
    }

    /// Field-wise `self - rhs`, floored at zero.
    pub fn saturating_sub(self, rhs: Usage) -> Usage {
        Usage {
            input_tokens: self.input_tokens.saturating_sub(rhs.input_tokens),
            output_tokens: self.output_tokens.saturating_sub(rhs.output_tokens),
            reasoning_tokens: self.reasoning_tokens.saturating_sub(rhs.reasoning_tokens),
            cache_read_tokens: self.cache_read_tokens.saturating_sub(rhs.cache_read_tokens),
            cache_write_tokens: self
                .cache_write_tokens
                .saturating_sub(rhs.cache_write_tokens),
        }
    }
}

impl Add for Usage {
    type Output = Usage;

    fn add(self, rhs: Usage) -> Usage {
        Usage {
            input_tokens: self.input_tokens + rhs.input_tokens,
            output_tokens: self.output_tokens + rhs.output_tokens,
            reasoning_tokens: self.reasoning_tokens + rhs.reasoning_tokens,
            cache_read_tokens: self.cache_read_tokens + rhs.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens + rhs.cache_write_tokens,
        }
    }
}

impl AddAssign for Usage {
    fn add_assign(&mut self, rhs: Usage) {
        *self = *self + rhs;
    }
}

#[cfg(test)]
mod usage_tests {
    use super::Usage;

    #[test]
    fn saturating_sub_is_field_wise_and_floors_at_zero() {
        let total = Usage {
            input_tokens: 300,
            output_tokens: 40,
            reasoning_tokens: 5,
            cache_read_tokens: 200,
            cache_write_tokens: 0,
        };
        let counted = Usage {
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 100,
            ..Usage::default()
        };
        assert_eq!(
            total.saturating_sub(counted),
            Usage {
                input_tokens: 200,
                output_tokens: 0,
                reasoning_tokens: 5,
                cache_read_tokens: 100,
                cache_write_tokens: 0,
            }
        );
        assert_eq!(total.saturating_sub(total), Usage::default());
    }
}
