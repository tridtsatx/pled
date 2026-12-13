//! One CLI send may contain several model requests. Only message boundaries
//! separate requests: usage within a message is a (possibly partial) snapshot.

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
        }
    }

    pub(crate) async fn start(&mut self, model: Option<String>, now: Instant) {
        if !self.pending.is_empty() {
            self.end(now).await;
        }
        if !self.counted.is_empty() {
            self.started = now;
        }
        self.model = model.filter(|m| !m.is_empty() && *m != self.route.model);
        if self.live {
            self.agent.note_request_usage(&Usage::default());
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
        if usage.is_empty() {
            return;
        }
        let served = model.map(|model| ModelRoute::new(&self.route.provider, model));
        let route = served.as_ref().unwrap_or(self.route);
        self.counted += usage;
        if self.live {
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
        let excess = total.saturating_sub(self.counted);
        if !excess.is_empty() {
            if self.live {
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
