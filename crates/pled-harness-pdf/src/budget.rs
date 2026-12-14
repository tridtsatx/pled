//! Running base64 budget for the images one worker response carries.

use crate::protocol::PreparedImagePayload;

/// Admits prepared images until their base64 bytes would pass the cap, so the worker's
/// stdout never outgrows its output limit however many images a document yields.
#[derive(Debug)]
pub struct ImageBudget {
    remaining: usize,
}

impl ImageBudget {
    pub fn new(max_payload_bytes: usize) -> Self {
        Self {
            remaining: max_payload_bytes,
        }
    }

    /// Whether `image` fits; when it does the budget is spent. A refused image leaves the
    /// budget as it was and ends admission for good: later ones are omitted too, so the
    /// caller reports one contiguous tail instead of a gappy selection.
    pub fn admit(&mut self, image: &PreparedImagePayload) -> bool {
        match self.remaining.checked_sub(image.data_base64.len()) {
            Some(left) => {
                self.remaining = left;
                true
            }
            None => {
                self.remaining = 0;
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod budget_tests;
