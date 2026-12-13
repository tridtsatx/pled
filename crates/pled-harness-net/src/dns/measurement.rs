//! One measurement round: probe every candidate at once, ask the trusted plain
//! ones for their identity, mark the intercepted ones and rank everything.

use std::time::Duration;

use super::candidates::Candidate;
use super::identity_wire::Identity;
use super::intercept::{self, Sample};
use super::pick_cache::Ranked;
use super::selector::{Backend, MAX_ERROR_CHARS, PROBE_TIMEOUT};

/// Probe `candidates` and return the ranking: trusted answers by latency, then
/// intercepted ones, then failures (in probe order).
pub(super) async fn measure<B: Backend>(backend: &B, candidates: &[Candidate]) -> Vec<Ranked> {
    let probes = candidates.iter().map(|candidate| async move {
        let result = match tokio::time::timeout(PROBE_TIMEOUT, backend.probe(candidate)).await {
            Ok(result) => result,
            Err(_) => Err(format!("no answer within {}s", PROBE_TIMEOUT.as_secs())),
        };
        // After the latency probe, so the extra queries never skew it. Bounded
        // by the identity probe's own timeout.
        let identity = if result.is_ok() && candidate.is_trusted_plain() {
            Some(backend.identity(candidate).await)
        } else {
            None
        };
        (candidate.id.clone(), result, identity)
    });
    let results = futures::future::join_all(probes).await;
    let intercepted = intercepted(candidates, &results);
    for (id, reason) in &intercepted {
        log::warn!("dns: {id} is intercepted: {reason}");
    }
    rank(results, &intercepted)
}

type Probed = (String, Result<Duration, String>, Option<Identity>);

fn latency_ms(rtt: Duration) -> u32 {
    u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX).max(1)
}

fn intercepted(
    candidates: &[Candidate],
    results: &[Probed],
) -> std::collections::BTreeMap<String, String> {
    let best_encrypted = |provider: &str| {
        results
            .iter()
            .filter(|(id, _, _)| {
                candidates
                    .iter()
                    .any(|c| &c.id == id && c.provider() == provider && c.protocol.is_encrypted())
            })
            .filter_map(|(_, result, _)| result.as_ref().ok().map(|rtt| latency_ms(*rtt)))
            .min()
    };
    let samples: Vec<Sample> = results
        .iter()
        .filter_map(|(id, result, identity)| {
            let candidate = candidates.iter().find(|c| &c.id == id)?;
            let rtt = result.as_ref().ok()?;
            Some(Sample {
                id: id.clone(),
                provider: candidate.provider().to_string(),
                name: candidate.name.clone(),
                identity: identity.clone()?,
                plain_ms: latency_ms(*rtt),
                encrypted_ms: best_encrypted(candidate.provider()),
            })
        })
        .collect();
    intercept::classify(&samples)
}

fn rank(
    results: Vec<Probed>,
    intercepted: &std::collections::BTreeMap<String, String>,
) -> Vec<Ranked> {
    let mut ranking: Vec<Ranked> = results
        .into_iter()
        .map(|(id, result, _)| match result {
            Ok(rtt) => Ranked {
                intercepted: intercepted.get(&id).map(|reason| truncate(reason)),
                id,
                latency_ms: Some(latency_ms(rtt)),
                error: None,
            },
            Err(error) => Ranked {
                id,
                latency_ms: None,
                error: Some(truncate(&error)),
                intercepted: None,
            },
        })
        .collect();
    ranking.sort_by_key(Ranked::order_key);
    ranking
}

pub(super) fn truncate(text: &str) -> String {
    text.chars().take(MAX_ERROR_CHARS).collect()
}
