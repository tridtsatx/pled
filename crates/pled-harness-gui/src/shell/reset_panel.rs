//! The "Saved resets" block of the Context popover: what it shows and the
//! arm / confirm / cancel steps of spending a credit. Pure, so it runs without
//! a window.

use pled_harness_types::ResetCredits;

/// What the popover draws for the active provider's saved usage resets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetPanelView {
    pub provider: String,
    pub available: u32,
    /// "expires in 5h 20m" for the nearest credit, when any has an expiry.
    pub expiry: Option<String>,
    /// The confirmation prompt is showing instead of the single button.
    pub armed: bool,
}

impl ResetPanelView {
    /// `None` when the provider has no saved resets to show.
    pub fn new(credits: Option<&ResetCredits>, now_unix: i64, armed: bool) -> Option<Self> {
        let credits = credits?;
        Some(Self {
            provider: credits.provider.clone(),
            available: credits.available,
            expiry: pled_harness_app::commands::reset_usage::nearest_expiry_text(credits, now_unix),
            // A confirmation for a credit that is gone has nothing to confirm.
            armed: armed && credits.available > 0,
        })
    }

    /// `"2 · expires in 5h 20m"`, or just the count.
    pub fn value_text(&self) -> String {
        match &self.expiry {
            Some(expiry) => format!("{} · {expiry}", self.available),
            None => self.available.to_string(),
        }
    }

    pub fn can_spend(&self) -> bool {
        self.available > 0
    }
}

/// The first click on "Reset usage": ask for confirmation, never spend.
pub fn arm(armed: bool, available: u32) -> bool {
    armed || available > 0
}

/// The confirming click: whether to send the redeem request, and the next flag.
pub fn confirm(armed: bool, available: u32) -> (bool, bool) {
    (armed && available > 0, false)
}

/// Cancel (or closing the popover) disarms.
pub fn cancel() -> bool {
    false
}

#[cfg(test)]
#[path = "reset_panel_tests.rs"]
mod reset_panel_tests;
