//! One observation per provider request, before any turn or route aggregation.

use std::time::Duration;

use pled_harness_store::measurements::Request;
use pled_harness_types::{ModelRoute, PriceKind, Usage};

use crate::Session;
use crate::agent::Agent;
use crate::economy::{cost, evaluate::Plan};

/// Capture before execution: a cut shortens the prefix and a compaction changes
/// its generation. Differences are in the planner's objective units, not a bill.
#[derive(serde::Serialize)]
#[serde(tag = "type", rename = "decision")]
pub(crate) struct Decision {
    at_ms: u64,
    route: String,
    context: u32,
    available_prefix: u64,
    horizon: Option<u32>,
    growth: Option<u32>,
    lambda: Option<f64>,
    expected_difference: Option<f64>,
    cut_minus_keep: Option<f64>,
    compact_minus_keep: Option<f64>,
    unit: Option<&'static str>,
    chosen: &'static str,
    pub executed: &'static str,
    pub results: u32,
    pub freed: u32,
    pub rewrite: Option<u32>,
}

impl Decision {
    pub fn new(agent: &Agent, route: &ModelRoute, plan: &Plan) -> Self {
        let inputs = plan.inputs.as_ref();
        let decision = plan.decision;
        let cut_minus_keep = decision.cut.map(|cost| cost - decision.keep);
        let compact_minus_keep = decision.compact.map(|cost| cost - decision.keep);
        let (chosen, expected_difference) = match decision.verdict {
            cost::Verdict::Keep => ("keep", Some(0.0)),
            cost::Verdict::Cut => ("cut", cut_minus_keep),
            cost::Verdict::Compact => ("compact", compact_minus_keep),
            cost::Verdict::Forced(_) => ("forced", compact_minus_keep),
        };
        // A ceiling-only decision has no priced inputs.
        let available_prefix = inputs.map_or_else(
            || {
                agent
                    .cache_obs
                    .available_prefix(route, agent.compaction_generation())
                    .min(u64::from(plan.context))
            },
            |i| u64::from(i.reusable),
        );
        Self {
            at_ms: pled_harness_types::now_ms(),
            route: route.to_string(),
            context: plan.context,
            available_prefix,
            horizon: inputs.map(|i| i.horizon),
            growth: inputs.map(|i| i.growth),
            lambda: inputs.map(|i| i.lambda),
            expected_difference,
            cut_minus_keep,
            compact_minus_keep,
            unit: inputs.map(|i| cost::unit_label(i.tariff.billing())),
            chosen,
            executed: "keep",
            results: 0,
            freed: 0,
            rewrite: None,
        }
    }

    pub async fn record(self, session: &Session, agent: &Agent) {
        if let Err(error) = session
            .store
            .record_decision(&session.id, &agent.id(), self)
            .await
        {
            log::warn!("failed to persist economy decision: {error}");
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    pub duration: Option<Duration>,
    pub estimated: bool,
    pub transport: &'static str,
}

impl Observation {
    pub fn reported(duration: Duration) -> Self {
        Self {
            duration: Some(duration),
            estimated: false,
            transport: "native",
        }
    }

    pub fn external(duration: Option<Duration>) -> Self {
        Self {
            duration,
            estimated: false,
            transport: "loop",
        }
    }
}

impl Session {
    pub(crate) fn measure_call(
        &self,
        route: &ModelRoute,
        usage: Usage,
        kind: &'static str,
        request: bool,
        observation: Observation,
    ) -> Request {
        let known_route = observation.transport != "unknown";
        let has_totals = usage.input_tokens != 0 || usage.output_tokens != 0;
        // Only a flat tariff is linear in an external loop's unallocated total.
        let price = (known_route && has_totals)
            .then(|| {
                self.route_pricing(route).or_else(|| {
                    self.providers
                        .reference()
                        .snapshot()
                        .as_deref()
                        .and_then(|idx| idx.reference_api_price(&route.provider, &route.model))
                        .map(|pricing| (PriceKind::PlanReference, pricing))
                })
            })
            .flatten()
            .filter(|(_, price)| price.steps.is_empty() || (request && usage.input_tokens != 0));
        let (price_source, price_tier, cost_usd) = match price {
            None => ("unknown", None, None),
            Some((source, pricing)) => {
                let (tier, rates) = pricing.tier_at(usage.input_tokens);
                let source = match source {
                    PriceKind::Api => "api",
                    PriceKind::PlanReference => "reference",
                };
                (source, Some(tier), Some(rates.cost_usd(&usage)))
            }
        };
        Request {
            at_ms: pled_harness_types::now_ms(),
            kind,
            route: if known_route {
                route.to_string()
            } else {
                "unknown".into()
            },
            transport: observation.transport,
            input: usage.input_tokens,
            cache_read: usage.cache_read_tokens,
            cache_write: usage.cache_write_tokens,
            output: usage.output_tokens,
            reasoning: usage.reasoning_tokens,
            requests: u32::from(request),
            price_tier,
            price_source,
            cost_usd,
            estimated: observation.estimated || (request && !has_totals),
            duration_ms: observation
                .duration
                .map(|duration| duration.as_millis() as u64),
        }
    }
}

/// Persist a non-zero [`crate::ledger::LedgerMetricsDelta`] in the session's
/// bounded `measurements` log (respects the 8192-record cap per session).
pub(crate) async fn record_ledger_metrics(
    session: &Session,
    agent: &Agent,
    delta: crate::ledger::LedgerMetricsDelta,
) {
    if delta.is_empty() {
        return;
    }
    let record = serde_json::json!({
        "type": "ledger",
        "at_ms": pled_harness_types::now_ms(),
        "disjoint_passes": delta.disjoint_passes,
        "conflict_retries": delta.conflict_retries,
        "delta_tokens_saved": delta.delta_tokens_saved,
    });
    if let Err(error) = session
        .store
        .record_decision(&session.id, &agent.id(), record)
        .await
    {
        log::warn!("failed to persist ledger metrics: {error}");
    }
}
