//! Is plain DNS (port 53) really reaching the provider?
//!
//! Routers, VPNs and ISPs transparently redirect port 53 to their own
//! resolver, so "Cloudflare · plain DNS · 1 ms" may not be Cloudflare at all
//! and must not win the automatic pick. Evidence, strongest first:
//!
//! 1. **Identity** (CHAOS `id.server` / `hostname.bind`, RFC 4892, see
//!    [`super::identity_wire`]): two different providers answering the same
//!    identity, or an identity that contradicts the provider's documented
//!    format, mean interception. Verified against each provider's DoH
//!    endpoint (the encrypted answer cannot be intercepted):
//!    - Cloudflare `id.server` → an IATA code with a number (`fra12`);
//!      `hostname.bind` is REFUSED.
//!    - Quad9 `id.server` = `hostname.bind` → `res722.fra` (PCH node + IATA,
//!      `.rrdns.pch.net` on some nodes).
//!    - Google: SERVFAIL for both. AdGuard and NextDNS: NXDOMAIN for both.
//!      Nothing is documented for them, so their answers are only compared
//!      with the others'.
//!
//!    A format match proves the answer is that provider's.
//! 2. **Timing**, when identity cannot decide (probe unsupported, silent):
//!    every undecided plain resolver of a different provider answers within
//!    [`PLAIN_SPREAD_MS`] of the others while their encrypted counterparts
//!    differ by [`ENCRYPTED_SPREAD_MS`] or more. Real resolvers do not answer
//!    in lockstep.
//! 3. Once identity proves interception somewhere on port 53, the remaining
//!    undecided trusted plain resolvers are not trusted either.
//!
//! Pure functions: the selector gathers the samples.

use std::collections::BTreeMap;

use super::identity_wire::Identity;

/// Plain resolvers whose answer times differ by at most this look like one box.
pub(crate) const PLAIN_SPREAD_MS: u32 = 1;
/// Encrypted counterparts at least this far apart are not one box.
pub(crate) const ENCRYPTED_SPREAD_MS: u32 = 20;

/// One trusted plain candidate whose latency probe answered.
#[derive(Clone, Debug)]
pub(crate) struct Sample {
    /// `cloudflare/plain`.
    pub id: String,
    /// `cloudflare` (the trusted-list id; the part before `/`).
    pub provider: String,
    pub name: String,
    pub identity: Identity,
    pub plain_ms: u32,
    /// Best round trip of the same provider's DoH / DoT candidates.
    pub encrypted_ms: Option<u32>,
}

/// Candidate id → why it is intercepted. Candidates not in the map are kept.
pub(crate) fn classify(samples: &[Sample]) -> BTreeMap<String, String> {
    let mut flagged: BTreeMap<String, String> = BTreeMap::new();

    // 1a. The same identity under different providers.
    let mut by_identity: BTreeMap<String, Vec<&Sample>> = BTreeMap::new();
    for sample in samples {
        if let Identity::Text(text) = &sample.identity {
            by_identity
                .entry(text.to_ascii_lowercase())
                .or_default()
                .push(sample);
        }
    }
    for group in by_identity.values() {
        let mut providers: Vec<&str> = group.iter().map(|s| s.provider.as_str()).collect();
        providers.sort_unstable();
        providers.dedup();
        if providers.len() < 2 {
            continue;
        }
        for sample in group {
            let Identity::Text(text) = &sample.identity else {
                continue;
            };
            let others: Vec<&str> = group
                .iter()
                .filter(|o| o.provider != sample.provider)
                .map(|o| o.name.as_str())
                .collect();
            flagged.insert(
                sample.id.clone(),
                format!(
                    "port 53 is intercepted: {} and {} answer the same server identity \"{text}\"",
                    sample.name,
                    others.join(", ")
                ),
            );
        }
    }

    // 1b. An identity in the wrong format for the provider.
    for sample in samples {
        if let Identity::Text(text) = &sample.identity
            && documented_format(&sample.provider).is_some_and(|matches| !matches(text))
        {
            flagged.entry(sample.id.clone()).or_insert_with(|| {
                format!(
                    "port 53 is intercepted: server identity \"{text}\" is not a {} server",
                    sample.name
                )
            });
        }
    }

    // Verified: the identity has the provider's documented format.
    let verified = |sample: &Sample| match &sample.identity {
        Identity::Text(text) => documented_format(&sample.provider).is_some_and(|m| m(text)),
        Identity::Unsupported | Identity::NoAnswer => false,
    };
    let undecided: Vec<&Sample> = samples
        .iter()
        .filter(|s| !flagged.contains_key(&s.id) && !verified(s))
        .collect();

    // 3. Interception proven somewhere: the unverified rest is not trusted.
    if !flagged.is_empty() {
        for sample in undecided {
            flagged.insert(
                sample.id.clone(),
                "port 53 is intercepted on this network (other plain resolvers failed the identity check)"
                    .to_string(),
            );
        }
        return flagged;
    }

    // 2. Timing, for what identity could not decide.
    if let Some(reason) = timing_reason(&undecided) {
        for sample in undecided {
            flagged.insert(sample.id.clone(), reason.clone());
        }
    }
    flagged
}

fn timing_reason(undecided: &[&Sample]) -> Option<String> {
    let mut providers: Vec<&str> = undecided.iter().map(|s| s.provider.as_str()).collect();
    providers.sort_unstable();
    providers.dedup();
    if providers.len() < 2 {
        return None;
    }
    let (plain_min, plain_max) = min_max(undecided.iter().map(|s| s.plain_ms))?;
    let (enc_min, enc_max) = min_max(undecided.iter().filter_map(|s| s.encrypted_ms))?;
    let encrypted = undecided
        .iter()
        .filter(|s| s.encrypted_ms.is_some())
        .count();
    if encrypted < 2
        || plain_max - plain_min > PLAIN_SPREAD_MS
        || enc_max - enc_min < ENCRYPTED_SPREAD_MS
    {
        return None;
    }
    Some(format!(
        "port 53 looks intercepted: every plain resolver answered in {} while their \
         encrypted endpoints took {enc_min}–{enc_max} ms",
        if plain_min == plain_max {
            format!("{plain_max} ms")
        } else {
            format!("{plain_min}–{plain_max} ms")
        }
    ))
}

fn min_max(values: impl Iterator<Item = u32>) -> Option<(u32, u32)> {
    values.fold(None, |acc, v| match acc {
        None => Some((v, v)),
        Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
    })
}

/// The identity format a provider documents (`None` = nothing documented).
fn documented_format(provider: &str) -> Option<fn(&str) -> bool> {
    match provider {
        "cloudflare" => Some(is_cloudflare_identity),
        "quad9" => Some(is_quad9_identity),
        _ => None,
    }
}

/// An IATA airport code, optionally numbered: `fra`, `FRA`, `fra12`.
fn is_cloudflare_identity(text: &str) -> bool {
    let text = text.trim();
    let letters = text.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = &text[letters..];
    letters == 3 && digits.len() <= 3 && digits.chars().all(|c| c.is_ascii_digit())
}

/// `res<N>.<iata>` with an optional `.rrdns.pch.net` tail.
fn is_quad9_identity(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    let mut labels = lower.split('.');
    let node = labels.next().unwrap_or_default();
    let airport = labels.next().unwrap_or_default();
    node.strip_prefix("res")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && airport.len() == 3
        && airport.chars().all(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
#[path = "intercept_tests.rs"]
mod intercept_tests;
