//! Saved usage resets ("reset credits") of a ChatGPT plan, as the daemon reports them
//! (`Reply::ResetCredits`, `Reply::ResetRedeemed`). Redeeming one resets the plan's
//! Codex usage window. A credit expires, so the list carries when.

use serde::{Deserialize, Serialize};

/// Credits one reply may carry; a plan banks a handful, so this only bounds a bad server.
pub const MAX_RESET_CREDITS: usize = 64;

/// [`ResetRedeemed::code`] of a spent credit; every other code is a refusal.
pub const RESET_CODE_RESET: &str = "reset";
/// The credit was spent already (a retry of the same redeem).
pub const RESET_CODE_ALREADY_REDEEMED: &str = "already_redeemed";
/// The account holds no redeemable credit.
pub const RESET_CODE_NO_CREDIT: &str = "no_credit";
/// The usage window is not constrained: the backend declines to spend a credit on it.
pub const RESET_CODE_NOTHING_TO_RESET: &str = "nothing_to_reset";

/// One redeemable credit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetCredit {
    pub id: String,
    /// When it is lost if unspent, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// The saved resets behind one provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetCredits {
    pub provider: String,
    /// The provider has reset credits at all: a ChatGPT login does, an API key or another
    /// provider does not (and then the rest is empty).
    pub supported: bool,
    /// Credits redeemable right now, as the backend counts them.
    #[serde(default)]
    pub available: u32,
    /// The redeemable ones, soonest expiry first.
    #[serde(default)]
    pub credits: Vec<ResetCredit>,
}

impl ResetCredits {
    /// The credit list of a provider that has none.
    pub fn unsupported(provider: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            ..Self::default()
        }
    }

    /// The soonest expiry among the credits, Unix seconds.
    pub fn nearest_expiry(&self) -> Option<i64> {
        self.credits.iter().filter_map(|c| c.expires_at).min()
    }
}

/// What `Request::RedeemResetCredit` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetRedeemed {
    pub provider: String,
    /// A credit was spent and the window reset.
    pub ok: bool,
    /// [`RESET_CODE_RESET`] on success, else the backend's reason
    /// ([`RESET_CODE_NO_CREDIT`], [`RESET_CODE_NOTHING_TO_RESET`], …) or `http_<status>`.
    pub code: String,
    /// The list after the attempt; `None` when it could not be read again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<ResetCredits>,
}

#[cfg(test)]
#[path = "reset_credits_tests.rs"]
mod reset_credits_tests;
