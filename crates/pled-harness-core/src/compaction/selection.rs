//! Price exactly the two requests the pipeline can send. Only the in-place
//! summarizer sees the whole history; the role reads the rendered fold.

use pled_harness_types::{ModelRoute, estimate_tokens};

use super::boundary::HistoryRows;
use super::request::pick_summary_route;
use super::{PipelineConfig, context_window, hot, keep_recent_turns, pipeline};
use crate::agent::Agent;
use crate::economy::{self, cost::Summary};
use crate::session::Session;

/// Room a summarizing model needs beyond the history it reads: the instructions
/// and the summary it writes.
const SUMMARY_HEADROOM_TOKENS: u32 = 16_000;

pub(super) fn config(
    session: &Session,
    route: &ModelRoute,
    overhead_tokens: u32,
) -> PipelineConfig {
    let ctx = &session.config.context;
    let profile = session.model_profile(route);
    PipelineConfig {
        context_window: context_window(session, route),
        threshold: profile.compact_ceiling,
        target_ratio: ctx.compaction_target_ratio,
        keep_recent_turns: keep_recent_turns(ctx.keep_recent_turns, profile.pruning),
        keep_recent_messages: ctx.keep_recent_messages,
        overhead_tokens,
        force: true,
    }
}

pub(crate) fn preview(
    session: &Session,
    route: &ModelRoute,
    rows: &HistoryRows,
    previous: Option<&str>,
    overhead: u32,
    density: pipeline::Density,
) -> pipeline::Preview {
    let messages: Vec<_> = rows.iter().map(|(_, m)| m.clone()).collect();
    let cfg = config(session, route, overhead);
    pipeline::prepare(&messages, previous, &cfg, density)
}

#[derive(PartialEq)]
pub(crate) struct Choice {
    pub route: ModelRoute,
    pub refusal: Option<String>,
    pub quote: Option<Summary>,
    pub hot: bool,
}

pub(crate) fn select(
    session: &Session,
    agent: &Agent,
    preview: &pipeline::Preview,
    has_previous: bool,
    near: &ModelRoute,
    cached: bool,
    context: u32,
) -> Choice {
    let configured = session.config.context.compaction_model.as_deref();
    let candidate = match configured {
        Some(model) => session.providers.parse_route(model),
        None => session.role_route(
            session.config.roles.compaction,
            near,
            Some(preview.transcript.saturating_add(SUMMARY_HEADROOM_TOKENS)),
            &|_| true,
        ),
    };
    let allowed = |key: &str| session.route_zdr_capable(key);
    let zdr = session.zdr_active() || session.providers.zdr_only();
    let (route, refusal) = pick_summary_route(candidate, near, zdr, &allowed);
    // The measured tokenizer ratio belongs to the active model, not a different role.
    let tokens = |route: &ModelRoute, estimate| {
        if route == near {
            preview.density.scale(estimate)
        } else {
            estimate
        }
    };
    let output = pled_harness_types::estimate_tokens_for_chars(preview.output_chars);
    let quote = |route: &ModelRoute, input, reusable| {
        if refusal.is_some()
            || preview.folded == 0
            || !session.providers.is_model_allowed(route)
            || session.providers.get(&route.provider).is_none()
            || session.providers.check_zdr(route).is_err()
        {
            return None;
        }
        Some(Summary {
            rates: economy::route_rates(session, route)?,
            input,
            reusable,
            output: tokens(route, output),
        })
    };
    let cold = quote(&route, tokens(&route, preview.transcript), 0);
    let hot = near;
    if cached
        && refusal.is_none()
        && (route == *hot || configured.is_none())
        && !session
            .providers
            .get(&hot.provider)
            .is_some_and(|p| p.loop_transport().is_some())
        && (!zdr || allowed(&hot.to_string()))
        && session.providers.is_model_allowed(hot)
        && session.providers.check_zdr(hot).is_ok()
    {
        let reusable = agent
            .economy
            .lock(agent.compaction_generation())
            .last
            .as_ref()
            .filter(|last| last.route == *hot)
            .map_or(0, |last| last.reusable.min(context));
        let ask = hot::instruction(has_previous, preview.active.as_ref());
        let input = context.saturating_add(preview.density.scale(estimate_tokens(&ask)));
        let warm = quote(hot, input, reusable);
        let cheaper = warm.zip(cold).is_some_and(|(warm, cold)| {
            let weights = economy::weights(session);
            let hit = f64::from(session.cache_profile(hot).p_hit).clamp(0.0, 1.0);
            warm.rates.tariff.billing() == cold.rates.tariff.billing()
                && warm.cost(weights, hit) < cold.cost(weights, 0.0)
        });
        if route == *hot || cheaper {
            return Choice {
                route: hot.clone(),
                refusal,
                quote: warm,
                hot: true,
            };
        }
    }
    Choice {
        route,
        refusal,
        quote: cold,
        hot: false,
    }
}
