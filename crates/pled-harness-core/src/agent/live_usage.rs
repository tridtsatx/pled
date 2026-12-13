//! What the step updates have already published. A turn gets one store row,
//! but its requests can have different tariffs or no price at all.

use pled_harness_store::queries::UsageEntry;
use pled_harness_types::Usage;

use super::Agent;

impl Agent {
    pub(crate) fn record_live_usage(
        &self,
        usage: Usage,
        call: pled_harness_store::measurements::Request,
    ) -> Option<f64> {
        self.live_counted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .add_measured(usage, call)
    }

    pub(crate) fn take_live_usage(&self) -> UsageEntry {
        std::mem::take(&mut *self.live_counted.lock().unwrap_or_else(|p| p.into_inner()))
    }
}
