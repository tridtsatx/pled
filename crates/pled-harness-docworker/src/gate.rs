//! Counting semaphore bounding how many workers run at once.
//!
//! Each worker may hold ~1 GiB, and the daemon serves several agents that each run tools in
//! parallel. Callers run on blocking threads already, so a plain `Mutex` + `Condvar` is enough.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) struct Gate {
    free: Mutex<usize>,
    freed: Condvar,
}

/// One slot of a [`Gate`], returned on drop.
pub(crate) struct Permit<'a> {
    gate: &'a Gate,
}

impl Gate {
    pub(crate) const fn new(permits: usize) -> Self {
        Self {
            free: Mutex::new(permits),
            freed: Condvar::new(),
        }
    }

    /// A slot, waiting up to `max_wait` for one to come free; `None` when none did.
    pub(crate) fn acquire(&self, max_wait: Duration) -> Option<Permit<'_>> {
        let deadline = Instant::now() + max_wait;
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        while *free == 0 {
            let left = deadline.checked_duration_since(Instant::now())?;
            let (guard, timeout) = self
                .freed
                .wait_timeout(free, left)
                .unwrap_or_else(PoisonError::into_inner);
            free = guard;
            if timeout.timed_out() && *free == 0 {
                return None;
            }
        }
        *free -= 1;
        Some(Permit { gate: self })
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut free = self
            .gate
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *free += 1;
        self.gate.freed.notify_one();
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod gate_tests;
