//! How long a cached prefix lives: each gap of the grid gets its own freshly cached prompt,
//! primed together, so every gap is measured from a prefix that was used just before the
//! clock started, and the whole grid takes as long as its longest gap.

use std::time::Duration;

use futures::future::join_all;
use tokio::time::Instant;

use crate::analyze::ttl_bracket;
use crate::history::{Dialog, Rng};
use crate::measure::{Hit, TtlProbe};
use crate::scenarios::{Ctx, chars};
use crate::target::SendError;

/// Bracket narrower than this is not probed again.
const REFINE_BELOW: Duration = Duration::from_secs(90);
const SETTLE: Duration = Duration::from_secs(2);

/// A prompt that is cached now and extended after `gap`.
struct Branch {
    dialog: Dialog,
    rng: Rng,
    gap: Duration,
    primed_at: Instant,
    /// Prompt tokens that were cached.
    expected: u64,
}

pub struct TtlRun {
    pub probes: Vec<TtlProbe>,
    /// Branches that could not be primed or probed, with the reason.
    pub errors: Vec<String>,
}

/// Caches a fresh prompt (sent twice: the second must read the first) and starts its clock.
async fn prime(
    ctx: &Ctx<'_>,
    chars_per_token: f64,
    label: &str,
    gap: Duration,
) -> Result<Branch, SendError> {
    let mut rng = ctx.rng(0x771 ^ gap.as_secs());
    let dialog = Dialog::new(
        &ctx.nonce(&format!("ttl-{label}")),
        &mut rng,
        chars(ctx.opts.ttl_tokens as usize, chars_per_token),
    );
    let probe = ctx.probe(&dialog, dialog.all());
    let first = ctx
        .send("ttl-prime", &format!("{label} cold"), &probe)
        .await?;
    tokio::time::sleep(SETTLE).await;
    let second = ctx
        .send("ttl-prime", &format!("{label} warm"), &probe)
        .await?;
    let hit = Hit {
        expected: first.usage.input_tokens,
        read: second.usage.cache_read_tokens,
    };
    if !hit.is_hit() {
        return Err(SendError::Failed(format!(
            "{label}: the prompt was not read back {SETTLE:?} after it was sent, so a later miss would prove nothing"
        )));
    }
    Ok(Branch {
        dialog,
        rng,
        gap,
        primed_at: Instant::now(),
        expected: second.usage.input_tokens,
    })
}

/// Waits out the branch's gap, then extends its prompt and reads what came back.
async fn probe(
    ctx: &Ctx<'_>,
    mut branch: Branch,
    chars_per_token: f64,
) -> Result<TtlProbe, SendError> {
    tokio::time::sleep_until(branch.primed_at + branch.gap).await;
    let small = chars(200, chars_per_token);
    branch.dialog.extend(&mut branch.rng, small, small);
    let gap_secs = u32::try_from(branch.gap.as_secs()).unwrap_or(u32::MAX);
    let label = format!("after {}m{:02}s", gap_secs / 60, gap_secs % 60);
    let r = ctx
        .send(
            "ttl-probe",
            &label,
            &ctx.probe(&branch.dialog, branch.dialog.all()),
        )
        .await?;
    Ok(TtlProbe {
        gap_secs,
        hit: Hit {
            expected: branch.expected,
            read: r.usage.cache_read_tokens,
        },
    })
}

async fn round(ctx: &Ctx<'_>, chars_per_token: f64, gaps: &[Duration], run: &mut TtlRun) {
    let mut branches = Vec::new();
    for gap in gaps {
        let label = format!("{}s", gap.as_secs());
        match prime(ctx, chars_per_token, &label, *gap).await {
            Ok(branch) => branches.push(branch),
            Err(err) => run.errors.push(err.to_string()),
        }
    }
    (ctx.log)(&format!(
        "ttl: {} prompts cached, waiting for their gaps",
        branches.len()
    ));
    for result in join_all(branches.into_iter().map(|b| probe(ctx, b, chars_per_token))).await {
        match result {
            Ok(p) => run.probes.push(p),
            Err(err) => run.errors.push(err.to_string()),
        }
    }
}

/// The grid of `opts.ttl_gaps`, then (when asked) one probe between the longest hit and the
/// shortest miss.
pub async fn run(ctx: &Ctx<'_>, chars_per_token: f64) -> TtlRun {
    let mut run = TtlRun {
        probes: Vec::new(),
        errors: Vec::new(),
    };
    round(ctx, chars_per_token, &ctx.opts.ttl_gaps, &mut run).await;
    if ctx.opts.ttl_refine
        && let (lo, Some(hi)) = ttl_bracket(&run.probes)
    {
        let lo = lo.unwrap_or(0);
        if Duration::from_secs(u64::from(hi - lo)) > REFINE_BELOW {
            let mid = Duration::from_secs(u64::from(lo + (hi - lo) / 2));
            round(ctx, chars_per_token, &[mid], &mut run).await;
        }
    }
    run
}
