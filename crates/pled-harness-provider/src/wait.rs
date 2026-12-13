//! Where a request reports that it is waiting before it streams: a retry
//! backoff after a failed attempt, or a queue behind the account's concurrency
//! limit. The caller (the core's turn loop) forwards it to clients; without an
//! observer the waits stay as silent as they always were.
//!
//! The same side channel carries the rare one-off notice about how a request
//! went out (a reasoning level the endpoint rejected and the one used instead),
//! for the caller to show in the transcript, and the subscription usage windows
//! a response reported in its headers (ChatGPT/Codex `x-codex-*`).

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pled_harness_types::{ProviderWait, RateWindowInfo};

use crate::ProviderError;

#[cfg(test)]
#[path = "wait_tests.rs"]
mod wait_tests;

type Sink = dyn Fn(Option<ProviderWait>) + Send + Sync;
type NoticeSink = dyn Fn(String) + Send + Sync;
type RateLimitSink = dyn Fn(Vec<RateWindowInfo>) + Send + Sync;

struct Inner {
    sink: Box<Sink>,
    notice: Option<Box<NoticeSink>>,
    rate_limits: Option<Box<RateLimitSink>>,
    /// A wait was reported and not cleared yet: `resumed` reports the end only
    /// then, so a request that never waited sends nothing at all.
    showing: AtomicBool,
}

/// Cheap to clone; [`Default`] reports nowhere. The sink is called on the
/// provider's task, so it must not block (an event-bus send is the intended use).
#[derive(Clone, Default)]
pub struct WaitObserver(Option<Arc<Inner>>);

impl WaitObserver {
    /// `sink` gets `Some(wait)` when a wait starts and `None` when the request
    /// goes out after one.
    pub fn new(sink: impl Fn(Option<ProviderWait>) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Inner {
            sink: Box::new(sink),
            notice: None,
            rate_limits: None,
            showing: AtomicBool::new(false),
        })))
    }

    /// [`WaitObserver::new`] that also takes the request's one-off notices.
    pub fn with_notices(
        sink: impl Fn(Option<ProviderWait>) + Send + Sync + 'static,
        notice: impl Fn(String) + Send + Sync + 'static,
    ) -> Self {
        Self(Some(Arc::new(Inner {
            sink: Box::new(sink),
            notice: Some(Box::new(notice)),
            rate_limits: None,
            showing: AtomicBool::new(false),
        })))
    }

    /// [`WaitObserver::with_notices`] that also takes the subscription usage
    /// windows a response reports ([`crate::limits`]).
    pub fn with_rate_limits(
        sink: impl Fn(Option<ProviderWait>) + Send + Sync + 'static,
        notice: impl Fn(String) + Send + Sync + 'static,
        rate_limits: impl Fn(Vec<RateWindowInfo>) + Send + Sync + 'static,
    ) -> Self {
        Self(Some(Arc::new(Inner {
            sink: Box::new(sink),
            notice: Some(Box::new(notice)),
            rate_limits: Some(Box::new(rate_limits)),
            showing: AtomicBool::new(false),
        })))
    }

    /// The response reported usage windows; an empty list reports nothing.
    pub(crate) fn rate_limits(&self, windows: Vec<RateWindowInfo>) {
        if windows.is_empty() {
            return;
        }
        if let Some(sink) = self.0.as_ref().and_then(|inner| inner.rate_limits.as_ref()) {
            sink(windows);
        }
    }

    /// Tell the user something about how this request went out.
    pub(crate) fn notice(&self, text: String) {
        if let Some(notice) = self.0.as_ref().and_then(|inner| inner.notice.as_ref()) {
            notice(text);
        }
    }

    pub(crate) fn waiting(&self, wait: ProviderWait) {
        if let Some(inner) = &self.0 {
            inner.showing.store(true, Ordering::Release);
            (inner.sink)(Some(wait));
        }
    }

    /// The request is about to be sent: clear a wait reported before it.
    pub(crate) fn resumed(&self) {
        if let Some(inner) = &self.0
            && inner.showing.swap(false, Ordering::AcqRel)
        {
            (inner.sink)(None);
        }
    }

    /// Announce retry `attempt` of `max` after `error`, due in `delay`.
    pub(crate) fn retrying(&self, error: &ProviderError, attempt: u32, max: u32, delay: Duration) {
        if self.0.is_none() {
            return;
        }
        let delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
        self.waiting(ProviderWait::Retrying {
            attempt,
            max,
            until_ms: pled_harness_types::now_ms().saturating_add(delay_ms),
            reason: wait_reason(error),
        });
    }
}

impl fmt::Debug for WaitObserver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "WaitObserver(set)"
        } else {
            "WaitObserver(none)"
        })
    }
}

/// An observer is a side channel, not part of what is sent to the model: two
/// requests with the same content are equal whoever watches them.
impl PartialEq for WaitObserver {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// The short label a client shows next to the countdown.
pub(crate) fn wait_reason(error: &ProviderError) -> String {
    match error {
        ProviderError::RateLimited(_) | ProviderError::UsageLimit { .. } => {
            "rate limited".to_string()
        }
        ProviderError::Http { status, .. } => status.to_string(),
        ProviderError::Transport(_) => "connection".to_string(),
        ProviderError::IdleTimeout(_) | ProviderError::NoResponse { .. } => "timeout".to_string(),
        ProviderError::Config(_)
        | ProviderError::Auth(_)
        | ProviderError::ContentPolicy(_)
        | ProviderError::ContextLength(_)
        | ProviderError::Rejected(_)
        | ProviderError::Malformed(_)
        | ProviderError::RegionBlocked { .. }
        | ProviderError::Cancelled => "error".to_string(),
    }
}
