//! From what the scenarios measured to a [`CacheProfile`]. Pure: every rule here is a
//! comparison of numbers the provider reported, with its bar written next to it. A field no
//! scenario measured stays at [`CacheProfile::default`] and is listed in `unknown`.

use pled_harness_types::cache_evidence::{EXACT_SLACK_TOKENS, share};
use pled_harness_types::{CacheGranularity, CacheProfile, MidEditLoss};

use crate::measure::{CacheRun, CutSample, LatencyPoint, Measurements, MidEdit, Outcome, TtlProbe};

#[cfg(test)]
#[path = "analyze_tests.rs"]
mod analyze_tests;

/// The profile, what it rests on and what is still unknown.
#[derive(Clone, Debug)]
pub struct Calibrated {
    pub profile: CacheProfile,
    /// One line per measured fact, with its numbers.
    pub findings: Vec<String>,
    /// Profile fields no scenario of this run measured.
    pub unknown: Vec<String>,
}

/// A cut reads at a point within this many tokens (or 2%) of a place the cache could resume.
const POINT_SLACK: u64 = 128;
/// Step sizes a partial reuse is rounded up to.
const STEPS: [u32; 6] = [32, 64, 128, 256, 512, 1024];
/// Anthropic documents 20 blocks and 4 breakpoints; a run cannot measure either.
const DOCUMENTED_BREAKPOINTS: CacheGranularity = CacheGranularity::Breakpoints {
    lookback_blocks: 20,
    max_breakpoints: 4,
};
/// The prefill-speed fit needs a spread of uncached sizes at least this wide, in tokens.
const MIN_LATENCY_SPREAD: u64 = 4_000;

pub fn calibrate(m: &Measurements) -> Calibrated {
    let mut out = Calibrated {
        profile: CacheProfile::default(),
        findings: Vec::new(),
        unknown: Vec::new(),
    };
    match &m.cache {
        Some(cache) => cache_fields(cache, &mut out),
        None => {
            for f in [
                "p_hit",
                "granularity",
                "rewrite_tokens_per_s",
                "min_cacheable_tokens",
            ] {
                out.unknown.push(f.to_string());
            }
        }
    }
    if m.ttl.is_empty() {
        out.unknown.push("ttl_secs".into());
    } else {
        ttl_field(&m.ttl, &mut out);
    }
    match &m.mid_edit {
        Some(mid) => mid_edit_field(mid, &mut out),
        None => out.unknown.push("mid_edit".into()),
    }
    if let Some(threshold) = m.quality.as_ref().and_then(|q| q.threshold()) {
        out.profile.quality_threshold_tokens = threshold.tokens;
        out.findings.push(threshold.finding);
    }
    if out.profile.quality_threshold_tokens.is_some() {
        out.profile.quality_source = Some("pled calibrate".to_string());
    } else {
        out.unknown.push("quality_threshold_tokens".into());
    }
    // Lifetimes a client can ask for are a vendor's document, not a measurement.
    out.unknown.push("ttl_long_secs".into());
    out
}

fn cache_fields(cache: &CacheRun, out: &mut Calibrated) {
    let n = cache.repeats.len() + cache.appends.len();
    if n >= 3 {
        let sum = cache
            .repeats
            .iter()
            .chain(&cache.appends)
            .map(|h| f64::from(share(h.read, h.expected)))
            .sum::<f64>();
        out.profile.p_hit = (sum / n as f64) as f32;
        out.findings.push(format!(
            "p_hit {:.0}% (mean share read across {n} repeated and extended requests)",
            out.profile.p_hit * 100.0
        ));
    } else {
        out.unknown.push("p_hit".into());
    }
    match granularity(&cache.cuts, &cache.points) {
        Some((granularity, why)) => {
            out.profile.granularity = granularity;
            out.findings
                .push(format!("granularity {granularity:?}: {why}"));
        }
        None => out.unknown.push("granularity".into()),
    }
    match prefill_speed(&cache.latency) {
        Some(tps) => {
            out.profile.rewrite_tokens_per_s = Some(tps);
            out.findings.push(format!(
                "prefill {tps} tokens/s (first-token time against uncached tokens)"
            ));
        }
        None => out.unknown.push("rewrite_tokens_per_s".into()),
    }
    match min_cacheable(cache) {
        Some((tokens, why)) => {
            out.profile.min_cacheable_tokens = tokens;
            out.findings.push(why);
        }
        None => out.unknown.push("min_cacheable_tokens".into()),
    }
}

/// How a cut's reuse relates to the cut position. The bars, in order: every cut read to
/// within [`EXACT_SLACK_TOKENS`] of its position (exact); every cut read something and fell
/// short by less than 1024 (a step); every cut read where an earlier request had ended
/// (breakpoints); otherwise no promise.
pub fn granularity(cuts: &[CutSample], points: &[u64]) -> Option<(CacheGranularity, String)> {
    if cuts.len() < 3 {
        return None;
    }
    let lost = |c: &CutSample| c.kept.saturating_sub(c.read);
    let max_lost = cuts.iter().map(lost).max().unwrap_or(0);
    let overshoot = cuts.iter().any(|c| c.read > c.kept + EXACT_SLACK_TOKENS);
    if !overshoot && max_lost <= EXACT_SLACK_TOKENS {
        return Some((
            CacheGranularity::ExactToken,
            format!(
                "every cut read to within {EXACT_SLACK_TOKENS} tokens of its position (worst {max_lost})"
            ),
        ));
    }
    if !overshoot
        && cuts.iter().all(|c| c.read > 0)
        && let Some(tokens) = STEPS.iter().copied().find(|s| u64::from(*s) > max_lost)
    {
        return Some((
            CacheGranularity::Step { tokens },
            format!("every cut read something and fell short by at most {max_lost} tokens"),
        ));
    }
    let resumes_at_a_point = cuts.iter().all(|c| {
        let point = points
            .iter()
            .copied()
            .filter(|p| *p <= c.kept + POINT_SLACK)
            .max()
            .unwrap_or(0);
        c.read.abs_diff(point) <= POINT_SLACK.max(point / 50)
    });
    if resumes_at_a_point {
        return Some((
            DOCUMENTED_BREAKPOINTS,
            "every cut read up to the end of an earlier request or the system prompt; \
             lookback and breakpoint count are the vendor's documented 20 and 4, not measured"
                .to_string(),
        ));
    }
    Some((
        CacheGranularity::BestEffort,
        "cuts read neither up to their position nor up to an earlier request's end".to_string(),
    ))
}

/// Least-squares slope of first-token time over uncached tokens, as tokens per second.
pub fn prefill_speed(points: &[LatencyPoint]) -> Option<u32> {
    let pts: Vec<(f64, f64)> = points
        .iter()
        .filter(|p| p.ttft_ms > 0)
        .map(|p| (p.uncached as f64, p.ttft_ms as f64))
        .collect();
    let (lo, hi) = pts.iter().fold((f64::MAX, 0.0f64), |(lo, hi), (x, _)| {
        (lo.min(*x), hi.max(*x))
    });
    if pts.len() < 3 || hi - lo < MIN_LATENCY_SPREAD as f64 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my) = (
        pts.iter().map(|p| p.0).sum::<f64>() / n,
        pts.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let var: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let cov: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let ms_per_token = cov / var;
    if !ms_per_token.is_finite() || ms_per_token <= 0.0 {
        return None;
    }
    // Rounded to hundreds: the fit is not that exact.
    Some(((1000.0 / ms_per_token / 100.0).round() * 100.0) as u32)
}

fn min_cacheable(cache: &CacheRun) -> Option<(u32, String)> {
    let probes = &cache.min_probes;
    let hit = probes.iter().find(|p| p.read > 0)?;
    let below = probes
        .iter()
        .rev()
        .find(|p| p.read == 0 && p.tokens < hit.tokens);
    let tokens = u32::try_from(hit.tokens).unwrap_or(u32::MAX);
    let why = match below {
        Some(miss) => format!(
            "min_cacheable_tokens between {} (read nothing) and {} (read {}): {tokens} used",
            miss.tokens, hit.tokens, hit.read
        ),
        None => format!(
            "a {} token prompt was already read back: min_cacheable_tokens at most {tokens}",
            hit.tokens
        ),
    };
    Some((tokens, why))
}

/// The longest gap before the first miss, and that miss: the lifetime lies between them.
pub fn ttl_bracket(probes: &[TtlProbe]) -> (Option<u32>, Option<u32>) {
    let mut sorted = probes.to_vec();
    sorted.sort_by_key(|p| p.gap_secs);
    match sorted.iter().position(|p| !p.hit.is_hit()) {
        Some(i) => (
            i.checked_sub(1).map(|j| sorted[j].gap_secs),
            Some(sorted[i].gap_secs),
        ),
        None => (sorted.last().map(|p| p.gap_secs), None),
    }
}

/// The lifetime is the longest gap before the first miss. A hit after a miss is reported as
/// it is: the cache is not a plain timer there.
fn ttl_field(probes: &[TtlProbe], out: &mut Calibrated) {
    let (lo, miss) = ttl_bracket(probes);
    let line = |g: u32| format!("{}m{:02}s", g / 60, g % 60);
    let hit = lo.map_or("none of the gaps".to_string(), line);
    out.findings.push(match miss {
        Some(gap) => format!("ttl: read after {hit}, not after {}", line(gap)),
        None => format!("ttl: read after {hit} (lower bound; no miss observed)"),
    });
    out.profile.ttl_secs = lo;
    if lo.is_none() {
        out.unknown.push("ttl_secs".into());
    }
    let later_hit = miss.is_some_and(|m| probes.iter().any(|p| p.gap_secs > m && p.hit.is_hit()));
    if later_hit {
        out.findings.push(
            "ttl: a longer gap hit after a shorter one missed: the cache is not a plain timer"
                .into(),
        );
    }
}

fn mid_edit_field(mid: &MidEdit, out: &mut Calibrated) {
    let MidEdit::Measured {
        baseline,
        edit_user,
        edit_reply,
        stripped,
        reasoning_chars,
    } = mid
    else {
        out.unknown.push("mid_edit".into());
        out.findings
            .push("mid edit: the model returned no reasoning to keep".into());
        return;
    };
    let rejected = |o: &Outcome| matches!(o, Outcome::Rejected { .. });
    let describe = |o: &Outcome| match o {
        Outcome::Ok { input_tokens } => format!("accepted ({input_tokens} prompt tokens)"),
        Outcome::Rejected { status, message } => format!("rejected {status}: {message}"),
        Outcome::Failed { message } => format!("failed: {message}"),
    };
    out.findings.push(format!(
        "mid edit: baseline {}; user message edited, later reasoning kept {}; reply edited, later reasoning kept {}; reasoning removed {}",
        describe(baseline), describe(edit_user), describe(edit_reply), describe(stripped)
    ));
    let loss = if !matches!(baseline, Outcome::Ok { .. }) {
        None
    } else if rejected(stripped) {
        Some(MidEditLoss::RequiresReasoning)
    } else if rejected(edit_user) || rejected(edit_reply) {
        Some(MidEditLoss::Rejected)
    } else if let (
        Outcome::Ok { input_tokens: with },
        Outcome::Ok {
            input_tokens: without,
        },
    ) = (baseline, stripped)
    {
        // Reasoning that is counted is reasoning that is sent: ~4 chars a token, and at
        // least a quarter of it must show in the count to say it was carried.
        let counted = with.saturating_sub(*without);
        Some(if counted * 4 * 4 >= *reasoning_chars {
            MidEditLoss::None
        } else {
            MidEditLoss::SilentDrop
        })
    } else {
        None
    };
    match loss {
        Some(loss) => out.profile.mid_edit = loss,
        None => out.unknown.push("mid_edit".into()),
    }
}
