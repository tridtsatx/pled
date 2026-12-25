//! What the provider last reported for this agent's request: the one measure
//! the context gauge and auto-compaction both read, so the two cannot disagree.
//! The history estimate leaves out the system prompt and the tool schemas; the
//! provider's prompt count does not.

use pled_harness_types::Usage;

use super::Agent;

/// One request's provider-reported size, stamped with the compaction
/// generation it was made under. A compaction (and `/clear`) bumps the
/// generation, and from then on the stamp no longer describes the history.
#[derive(Clone, Copy)]
pub(super) struct Observation {
    generation: u64,
    prompt_tokens: u64,
    output_tokens: u64,
}

impl Agent {
    /// The provider answered a request with `usage`. One that reported no
    /// prompt size leaves nothing observed: the earlier report describes a
    /// shorter history than the one this agent now holds.
    pub(crate) fn note_request_usage(&self, usage: &Usage) {
        let prompt_tokens = usage.input_tokens.max(
            usage
                .cache_read_tokens
                .saturating_add(usage.cache_write_tokens),
        );
        *self.observed() = (prompt_tokens > 0).then_some(Observation {
            generation: self.compaction_generation(),
            prompt_tokens,
            output_tokens: usage.output_tokens,
        });
    }

    /// The last request's prompt as the provider counted it (cached prefix
    /// included), unless a compaction has rewritten the history since.
    pub(crate) fn observed_prompt_tokens(&self) -> Option<u64> {
        self.current_observation().map(|seen| seen.prompt_tokens)
    }

    /// What the model holds now, for the context gauge: the last request's
    /// prompt plus the reply appended to it, which is where the next request
    /// starts. With nothing current observed (no report yet, or a compaction
    /// since), the history estimate.
    pub(crate) fn context_tokens(&self) -> u32 {
        match self.current_observation() {
            Some(seen) => {
                let tokens = seen.prompt_tokens.saturating_add(seen.output_tokens);
                u32::try_from(tokens).unwrap_or(u32::MAX)
            }
            None => {
                self.history
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .estimated_tokens
            }
        }
    }

    fn current_observation(&self) -> Option<Observation> {
        let generation = self.compaction_generation();
        (*self.observed()).filter(|seen| seen.generation == generation)
    }

    fn observed(&self) -> std::sync::MutexGuard<'_, Option<Observation>> {
        self.observed_context
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
#[path = "observed_tests.rs"]
mod observed_tests;
