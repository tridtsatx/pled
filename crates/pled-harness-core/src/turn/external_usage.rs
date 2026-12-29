//! One CLI send may contain several model requests. Only message boundaries
//! separate requests: usage within a message is a (possibly partial) snapshot.
//!
//! Output speed follows the native definition (`pled_harness_types::throughput`):
//! output tokens over the time from a request's first output to its end. A
//! transport that marks messages (Claude) is timed per message. One that reports
//! only the send's total (Antigravity) is timed over its output spans: each runs
//! from the first output after a pause to the tool call that ends the request,
//! so tool runs and the next request's wait for its first token are left out.

use std::time::Instant;

use pled_harness_types::{ModelRoute, Usage};

use crate::agent::Agent;
use crate::measurements::Observation;
use crate::session::Session;
use crate::session_usage::{SideRequest, update_snapshot};

pub(crate) struct ExternalUsage<'a> {
    session: &'a Session,
    agent: &'a Agent,
    route: &'a ModelRoute,
    // Silent compaction sends never touch the agent's meter.
    live: bool,
    model: Option<String>,
    started: Instant,
    pending: Usage,
    counted: Usage,
    /// First output of the message now streaming.
    first_output: Option<Instant>,
    /// Output span now open (first, last output) and the closed spans' total.
    span: Option<(Instant, Instant)>,
    spans_ms: u64,
    /// A message was timed: the send's total is not timed again.
    timed_message: bool,
}

impl<'a> ExternalUsage<'a> {
    pub(crate) fn new(
        session: &'a Session,
        agent: &'a Agent,
        route: &'a ModelRoute,
        live: bool,
    ) -> Self {
        if live {
            agent.note_request_usage(&Usage::default());
        }
        Self {
            session,
            agent,
            route,
            live,
            model: None,
            started: Instant::now(),
            pending: Usage::default(),
            counted: Usage::default(),
            first_output: None,
            span: None,
            spans_ms: 0,
            timed_message: false,
        }
    }

    pub(crate) async fn start(&mut self, model: Option<String>, now: Instant) {
        if !self.pending.is_empty() {
            self.end(now).await;
        }
        if !self.counted.is_empty() {
            self.started = now;
        }
        self.first_output = None;
        self.model = model.filter(|m| !m.is_empty() && *m != self.route.model);
        if self.live {
            self.agent.note_request_usage(&Usage::default());
        }
    }

    /// Text, reasoning or tool-call output arrived.
    pub(crate) fn note_output(&mut self, now: Instant) {
        self.first_output.get_or_insert(now);
        self.span = Some(match self.span {
            Some((first, _)) => (first, now),
            None => (now, now),
        });
    }

    /// Tool-call arguments arrived. They extend an open span but never open one:
    /// Antigravity sends a call's arguments right after the start that closed the
    /// span, and a span opened there would run through the tool's execution.
    pub(crate) fn note_args(&mut self, now: Instant) {
        self.first_output.get_or_insert(now);
        if let Some((_, last)) = self.span.as_mut() {
            *last = now;
        }
    }

    /// A tool call or the message ended the request's output.
    pub(crate) fn close_span(&mut self) {
        if let Some((first, last)) = self.span.take() {
            let ms = last.saturating_duration_since(first).as_millis() as u64;
            self.spans_ms = self.spans_ms.saturating_add(ms);
        }
    }

    pub(crate) fn observe(&mut self, snapshot: Usage) {
        update_snapshot(&mut self.pending, snapshot);
        if self.live {
            self.agent.note_request_usage(&self.pending);
            self.agent.set_stream_usage(self.pending);
        }
    }

    pub(crate) async fn end(&mut self, now: Instant) {
        let usage = std::mem::take(&mut self.pending);
        if self.live {
            self.agent.take_stream_usage();
            self.agent.note_request_usage(&usage);
        }
        let observation = Observation::external(Some(now.duration_since(self.started)));
        self.started = now;
        let model = self.model.take();
        let first_output = self.first_output.take();
        if usage.is_empty() {
            return;
        }
        let served = model.map(|model| ModelRoute::new(&self.route.provider, model));
        let route = served.as_ref().unwrap_or(self.route);
        self.counted += usage;
        if self.live {
            if let Some(first) = first_output
                && usage.output_tokens > 0
            {
                self.timed_message = true;
                let stream_ms = now.saturating_duration_since(first).as_millis() as u64;
                crate::turn::throughput::report(
                    self.session,
                    self.agent,
                    route,
                    usage.output_tokens,
                    stream_ms,
                );
            }
            self.session
                .fold_usage(self.agent, self.route, route, usage, true, observation);
        } else {
            self.session
                .record_side_request(self.agent, route, usage, SideRequest::Summary, observation)
                .await;
        }
    }

    /// Also used on cancellation, EOF and stream errors, before any early return.
    pub(crate) async fn finish(mut self, total: Usage) -> Usage {
        if !self.pending.is_empty() {
            self.end(Instant::now()).await;
        }
        self.close_span();
        let excess = total.saturating_sub(self.counted);
        if !excess.is_empty() {
            if self.live {
                // `throughput::tokens_per_sec` drops implausibly fast buffered bursts.
                if !self.timed_message && excess.output_tokens > 0 && self.spans_ms > 0 {
                    crate::turn::throughput::report(
                        self.session,
                        self.agent,
                        self.route,
                        excess.output_tokens,
                        self.spans_ms,
                    );
                }
                self.session.fold_usage(
                    self.agent,
                    self.route,
                    self.route,
                    excess,
                    false,
                    Observation::external(None),
                );
            } else {
                self.session
                    .record_side_request(
                        self.agent,
                        self.route,
                        excess,
                        SideRequest::SummaryTotal,
                        Observation::external(None),
                    )
                    .await;
            }
        }
        self.counted + excess
    }
}
