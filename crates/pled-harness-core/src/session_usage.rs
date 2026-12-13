//! Provider usage folded into the session totals while a turn is still
//! running: one `UsageUpdated` (and `AgentUpdated`) per provider step, so the
//! context gauge and the cache hit rate move as the model works.

use std::sync::Arc;

use pled_harness_types::{Event, ModelRoute, PriceKind, Pricing, Usage, UsageTotals};

use crate::agent::Agent;
use crate::analyze::RequestAttribution;
use crate::measurements::Observation;
use crate::session::Session;

/// A request outside a turn, paid for in the totals and stored as an `idle_` row the
/// totals query never counts as a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SideRequest {
    /// An idle keep-warm ping (`[context.idle]`).
    WarmPing,
    /// A compaction summary call, whatever triggered it, hot or fallback.
    Summary,
    /// Unattributed part of a silent loop transport's summary.
    SummaryTotal,
    /// A generated session title, including an attempt whose answer was discarded.
    Title(RequestAttribution),
    Explain,
    /// A remote memory write, recall query or backfill batch.
    Embedding,
}

pub(crate) struct SessionEmbeddings {
    pub session: Arc<Session>,
    pub agent: Arc<Agent>,
    pub runtime: tokio::runtime::Handle,
}

impl pled_harness_embed::EmbeddingObserver for SessionEmbeddings {
    fn start(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        self.session.idle_watch.start_embedding(&self.session)
    }

    fn record(&self, call: pled_harness_provider::EmbeddingCall) {
        self.runtime.block_on(self.session.record_side_request(
            &self.agent,
            &call.route,
            call.usage,
            SideRequest::Embedding,
            Observation::reported(call.duration),
        ));
    }

    fn settled(&self) {
        if !self.session.idle_watch.embedding_busy() {
            self.session.idle_watch.notify(&self.session);
        }
    }
}

/// Partial events are cumulative snapshots of one request, not token deltas.
/// A missing counter in `StreamEvent::Usage` is represented by zero.
pub(crate) fn update_snapshot(current: &mut Usage, next: Usage) {
    if next.input_tokens != 0 {
        current.input_tokens = next.input_tokens;
    }
    if next.output_tokens != 0 {
        current.output_tokens = next.output_tokens;
    }
    if next.reasoning_tokens != 0 {
        current.reasoning_tokens = next.reasoning_tokens;
    }
    if next.cache_read_tokens != 0 {
        current.cache_read_tokens = next.cache_read_tokens;
    }
    if next.cache_write_tokens != 0 {
        current.cache_write_tokens = next.cache_write_tokens;
    }
}

impl Session {
    /// Forecast and settlement share the override, catalog precedence and price kind.
    pub(crate) fn route_pricing(&self, route: &ModelRoute) -> Option<(PriceKind, Pricing)> {
        self.config
            .pricing_for(&route.model)
            .map(|price| (PriceKind::Api, price))
            .or_else(|| self.providers.route_pricing(route))
    }

    pub(crate) fn billing_pricing(&self, route: &ModelRoute) -> Option<Pricing> {
        match self.route_pricing(route)? {
            (PriceKind::Api, price) => Some(price),
            (PriceKind::PlanReference, _) => None,
        }
    }

    /// One request outside a turn (`kind`) on `route`: into the store and the totals,
    /// priced at its own size. Not a turn of the agent: its card counters stay.
    pub(crate) async fn record_side_request(
        &self,
        agent: &Agent,
        route: &ModelRoute,
        usage: Usage,
        kind: SideRequest,
        observation: Observation,
    ) {
        let (prefix, ping, attribution, work) = match kind {
            SideRequest::WarmPing => (
                pled_harness_types::WARM_PING_TURN_PREFIX,
                1,
                Some(RequestAttribution::default()),
                "ping",
            ),
            SideRequest::Summary => (
                pled_harness_types::IDLE_COMPACTION_TURN_PREFIX,
                0,
                Some(RequestAttribution::default()),
                "summary",
            ),
            SideRequest::SummaryTotal => (
                pled_harness_types::IDLE_COMPACTION_TURN_PREFIX,
                0,
                None,
                "summary",
            ),
            SideRequest::Title(attribution) => (
                pled_harness_types::TITLE_TURN_PREFIX,
                0,
                Some(attribution),
                "title",
            ),
            SideRequest::Explain => (
                pled_harness_types::IDLE_REQUEST_TURN_PREFIX,
                0,
                Some(RequestAttribution::default()),
                "explain",
            ),
            SideRequest::Embedding => (
                pled_harness_types::IDLE_REQUEST_TURN_PREFIX,
                0,
                Some(RequestAttribution::default()),
                "embedding",
            ),
        };
        let call = self.measure_call(route, usage, work, attribution.is_some(), observation);
        let mut entry = pled_harness_store::queries::UsageEntry {
            route: Some(route.clone()),
            ..Default::default()
        };
        let cost_usd = entry.add_measured(usage, call);
        let turn_id = format!(
            "{prefix}{}",
            pled_harness_types::TurnId::generate().as_str()
        );
        let turn = self.usage.read().unwrap_or_else(|p| p.into_inner()).turns;
        match self
            .store
            .record_usage_entry(&self.id, &agent.id(), turn, turn_id, entry)
            .await
        {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => log::warn!("failed to persist a {kind:?} request's usage: {error}"),
        }
        if let Some(attribution) = attribution {
            self.accounting
                .record_request(attribution.with_usage(&usage), None);
        } else {
            self.accounting.record_aggregate(&usage);
        }
        let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
        u.add_request(&usage, cost_usd, attribution.is_some());
        u.warm_pings = u.warm_pings.saturating_add(ping);
        self.events.emit(Event::UsageUpdated(u.clone()));
    }

    /// Add `delta` (one provider step) to the totals, refresh the main agent's
    /// context gauge and the agent card's token counters, and tell the clients.
    /// `turns` is not touched: that is the turn's end (`record_usage`).
    pub(crate) fn fold_usage(
        &self,
        agent: &Agent,
        context_route: &ModelRoute,
        billed_route: &ModelRoute,
        delta: Usage,
        request: bool,
        observation: Observation,
    ) {
        let work = if !request {
            "unattributed"
        } else if agent.id().is_main() {
            "turn"
        } else {
            "sub_agent"
        };
        let call = self.measure_call(billed_route, delta, work, request, observation);
        self.publish_usage(agent, Some(context_route), delta, call);
    }

    /// The planner spends the turn's budget, but its scratch history is not the
    /// agent's context. Publish each request before the planner can start another.
    pub(crate) fn fold_planner_usage(
        &self,
        agent: &Agent,
        route: &ModelRoute,
        usage: Usage,
        attribution: RequestAttribution,
        duration: std::time::Duration,
    ) {
        self.accounting
            .record_request(attribution.with_usage(&usage), None);
        let call = self.measure_call(
            route,
            usage,
            "fusion",
            true,
            Observation::reported(duration),
        );
        self.publish_usage(agent, None, usage, call);
    }

    fn publish_usage(
        &self,
        agent: &Agent,
        context_route: Option<&ModelRoute>,
        delta: Usage,
        call: pled_harness_store::measurements::Request,
    ) {
        agent.record_turn_usage(delta);
        let request = call.requests == 1;
        let cost_usd = agent.record_live_usage(delta, call);
        let context = context_route.filter(|_| agent.id().is_main()).map(|route| {
            (
                agent.context_tokens(),
                crate::compaction::context_window(self, route),
            )
        });
        if let Ok(mut info) = agent.info.write() {
            info.tokens_in = info.tokens_in.saturating_add(delta.input_tokens);
            info.tokens_out = info.tokens_out.saturating_add(delta.output_tokens);
        }
        self.events.emit(Event::AgentUpdated(agent.info()));
        let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
        u.add_request(&delta, cost_usd, request);
        if let Some((tokens, window)) = context {
            u.context_tokens = tokens;
            u.context_window = Some(window);
        }
        u.mark_activity(pled_harness_types::now_ms());
        self.events.emit(Event::UsageUpdated(u.clone()));
    }

    /// A compaction rewrote `agent`'s history: until the next step reports a real
    /// prompt size the meter shows `tokens`, the estimate of what the model holds now,
    /// not the pre-compaction size. A subagent's compaction does not touch the meter.
    pub(crate) fn publish_compacted_context(&self, agent: &Agent, tokens: u32) {
        if !agent.id().is_main() {
            return;
        }
        let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
        if u.context_tokens != tokens {
            u.context_tokens = tokens;
            self.events.emit(Event::UsageUpdated(u.clone()));
        }
    }

    /// Set the meter's denominator from the main agent's current route.
    /// `Some(totals)` when the stored window changed (nothing to tell
    /// otherwise); the store keeps no window, so a fresh or resumed session
    /// starts from `None`.
    fn refresh_context_window(&self) -> Option<UsageTotals> {
        let route = self
            .main_agent()
            .map(|agent| agent.info().model)
            .unwrap_or_else(|| self.meta().model);
        let window = Some(crate::compaction::context_window(self, &route));
        let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
        if u.context_window == window {
            return None;
        }
        u.context_window = window;
        Some(u.clone())
    }

    /// Fill the window of a session no client is attached to yet, so its
    /// first snapshot already carries it.
    pub(crate) fn seed_context_window(&self) {
        self.refresh_context_window();
    }

    /// A resumed session's gauge: the store keeps no context size, so until the
    /// first step reports one the meter shows the local estimate of the next
    /// request (the context view's total) instead of 0. A session without a
    /// turn keeps no meter at all.
    pub(crate) async fn seed_resumed_context(self: &Arc<Self>) {
        let needs_seed = {
            let u = self.usage.read().unwrap_or_else(|p| p.into_inner());
            u.turns > 0 && u.context_tokens == 0
        };
        if !needs_seed {
            return;
        }
        let Ok(estimate) = crate::context_breakdown::breakdown(self).await else {
            return;
        };
        let mut u = self.usage.write().unwrap_or_else(|p| p.into_inner());
        if u.context_tokens == 0 {
            u.context_tokens = estimate.total_tokens;
        }
    }

    /// The route changed: the same totals under the new route's window, so the
    /// meter does not keep the old denominator until the next step ends.
    pub(crate) fn publish_context_window(&self) {
        if let Some(totals) = self.refresh_context_window() {
            self.events.emit(Event::UsageUpdated(totals));
        }
    }
}

#[cfg(test)]
#[path = "session_usage_tests.rs"]
mod session_usage_tests;
