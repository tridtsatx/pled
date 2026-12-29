//! Who asked for a compaction, and the cached prompt a summary can reuse.

use pled_harness_provider::CompletionRequest;
use pled_harness_types::ModelRoute;

use crate::agent::Agent;
use crate::session::Session;

/// What the provider still holds cached for the agent: its last request without the
/// messages (model, system prompt, tools, effort, cache key) and the route it went to.
/// An in-place summary re-sends exactly this prefix plus the history it saw, so the
/// whole history is a cache read instead of a rendered transcript at full price.
#[derive(Clone, Copy)]
pub(crate) struct Cached<'a> {
    pub prefix: &'a CompletionRequest,
    pub route: &'a ModelRoute,
}

/// Owned [`Cached`], for a compaction that is not idle (idle holds its own seed).
pub(crate) struct CachedPrefix {
    pub prefix: CompletionRequest,
    pub route: ModelRoute,
}

impl CachedPrefix {
    pub(crate) fn as_cached(&self) -> Cached<'_> {
        Cached {
            prefix: &self.prefix,
            route: &self.route,
        }
    }
}

/// The request prefix the agent's next step would send to `route`, rebuilt from the
/// frozen prompt inputs (byte-for-byte what the last request carried, because the
/// dynamic prompt is stable until compaction). `None` when the agent has no frozen
/// prompt of its generation yet (nothing was sent: there is no cache to hit) or the
/// route has no provider.
pub(crate) async fn cached_prefix(
    session: &Session,
    agent: &Agent,
    route: &ModelRoute,
) -> Option<CachedPrefix> {
    let frozen = agent
        .frozen_prompt
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .filter(|frozen| frozen.generation == agent.compaction_generation())?;
    let provider = session.resolve_model(route).await.ok()?;
    // Only the selected provider can reuse its cache; a CLI owns its own context.
    if provider.id() != route.provider || provider.loop_transport().is_some() {
        return None;
    }
    let tools = session.offered_tools(agent).definitions();
    let system_dynamic =
        crate::turn::system::render_dynamic(session, agent, &frozen, &tools, provider.as_ref());
    Some(CachedPrefix {
        prefix: CompletionRequest {
            cache_breakpoints: Vec::new(),
            history_cut_at: None,
            model: route.model.clone(),
            system_static: crate::prompt::system_static(session.profile_pin(agent).prompt)
                .to_string(),
            system_dynamic,
            messages: Vec::new(),
            tools,
            effort: Some(agent.info().effort),
            max_output_tokens: None,
            cache_key: Some(crate::turn::thread_cache_key(&session.id, &agent.id())),
            wait_observer: Default::default(),
        },
        route: route.clone(),
    })
}

/// Who asked for a compaction, which decides the gates, the summarizer and the notice.
#[derive(Clone, Copy)]
pub(super) enum Trigger<'a> {
    Manual {
        cached: Option<Cached<'a>>,
        cancel: Option<&'a tokio_util::sync::CancellationToken>,
    },
    /// The model asked for it (`context compact`): like `/compact` it folds whatever the
    /// gates allow, but a span too small to shrink is not worth a summary the model
    /// never saw the price of.
    Requested {
        cached: Option<Cached<'a>>,
        cancel: Option<&'a tokio_util::sync::CancellationToken>,
    },
    /// The full prompt was refused. Only send the folded transcript to the summarizer.
    Overflow {
        route: &'a ModelRoute,
        tokens: u32,
        cancel: &'a tokio_util::sync::CancellationToken,
    },
    /// Decided by the economy (`crate::economy`): `force` for a cost decision, a
    /// pipeline gated at `threshold` (fraction of the window) for a hard ceiling.
    Auto {
        tokens: u32,
        cached: Option<Cached<'a>>,
        force: bool,
        threshold: f32,
        cancel: Option<&'a tokio_util::sync::CancellationToken>,
    },
    Idle {
        context_tokens: u32,
        cached: Cached<'a>,
        cancel: Option<&'a tokio_util::sync::CancellationToken>,
    },
}

impl<'a> Trigger<'a> {
    pub(super) fn observed_tokens(self) -> Option<u32> {
        match self {
            Trigger::Manual { .. } | Trigger::Requested { .. } => None,
            Trigger::Overflow { tokens, .. }
            | Trigger::Auto { tokens, .. }
            | Trigger::Idle {
                context_tokens: tokens,
                ..
            } => Some(tokens),
        }
    }

    pub(super) fn force(self) -> bool {
        match self {
            Trigger::Manual { .. }
            | Trigger::Requested { .. }
            | Trigger::Idle { .. }
            | Trigger::Overflow { .. } => true,
            Trigger::Auto { force, .. } => force,
        }
    }

    /// The pipeline's gate, when the trigger sets its own.
    pub(super) fn threshold(self) -> Option<f32> {
        match self {
            Trigger::Manual { .. }
            | Trigger::Requested { .. }
            | Trigger::Idle { .. }
            | Trigger::Overflow { .. } => None,
            Trigger::Auto { threshold, .. } => Some(threshold),
        }
    }

    /// The cached prompt the summary may be asked of, when the trigger has one.
    pub(super) fn cached(self) -> Option<Cached<'a>> {
        match self {
            Trigger::Overflow { .. } => None,
            Trigger::Manual { cached, .. }
            | Trigger::Requested { cached, .. }
            | Trigger::Auto { cached, .. } => cached,
            Trigger::Idle { cached, .. } => Some(cached),
        }
    }

    /// The cancellation token that may abort summary requests before commit.
    pub(super) fn cancel(self) -> Option<&'a tokio_util::sync::CancellationToken> {
        match self {
            Trigger::Overflow { cancel, .. } => Some(cancel),
            Trigger::Manual { cancel, .. }
            | Trigger::Requested { cancel, .. }
            | Trigger::Auto { cancel, .. }
            | Trigger::Idle { cancel, .. } => cancel,
        }
    }
}
