//! The cache scenarios: density, a cold prime, repeats, appends, cuts and one-char edits at
//! known depths, cold latency and the smallest cacheable prompt. Each request is one of a
//! family of prompts built from a single dialog, so what the provider reads back says where
//! its cache can resume.

use std::time::Duration;

use pled_harness_types::Message;

use crate::history::{Dialog, Rng, short_hash};
use crate::measure::{CacheRun, CutSample, Hit, LatencyPoint, MinProbe};
use crate::options::Options;
use crate::record::Recorder;
use crate::target::{Probe, Reading, SendError, Target};

#[cfg(test)]
#[path = "scenarios_tests.rs"]
pub(crate) mod scenarios_tests;

/// The question that ends a boundary probe: short, so the tokens before it are the dialog's.
pub const ASK: &str = "Reply OK.";
/// Tokens the question and the wire's frame add after the last dialog message (an estimate
/// the analysis tolerates: the exactness bar is 16 tokens).
const ASK_SLACK: u64 = 6;
/// Tokens of a base dialog pair: a user message and the reply to it.
pub(crate) const USER_TOKENS: usize = 1_600;
pub(crate) const REPLY_TOKENS: usize = 400;
/// Pause between requests that must find the previous one already cached.
const SETTLE: Duration = Duration::from_secs(2);
/// Where in the base dialog the edits go, as percent of its pairs.
pub(crate) const DEEP_PCT: usize = 15;
pub(crate) const TAIL_PCT: usize = 85;
pub(crate) const EDIT_PCTS: [usize; 3] = [25, 50, 75];
/// Cold sizes of the latency requests, as parts of the base prompt.
pub(crate) const LATENCY_DIVISORS: [usize; 3] = [32, 8, 3];
/// Prompt sizes (tokens) probed for the smallest cacheable one: just under and just over the
/// thresholds vendors state (512, 1024, 2048, 4096).
pub(crate) const MIN_SIZES: [usize; 5] = [300, 520, 1_030, 2_060, 4_110];

/// What every scenario needs.
pub struct Ctx<'a> {
    pub target: &'a dyn Target,
    pub rec: &'a Recorder,
    pub opts: &'a Options,
    pub log: &'a (dyn Fn(&str) + Send + Sync),
}

impl Ctx<'_> {
    pub(crate) fn nonce(&self, scenario: &str) -> String {
        format!("{:x}-{scenario}", self.opts.run_seed)
    }

    pub(crate) fn rng(&self, salt: u64) -> Rng {
        Rng::new(self.opts.run_seed ^ salt)
    }

    pub(crate) fn probe(&self, dialog: &Dialog, messages: Vec<Message>) -> Probe {
        Probe {
            system: dialog.system.clone(),
            messages,
            effort: None,
            max_output_tokens: self.opts.max_output_tokens,
            // One key per dialog: its cuts and edits share the cache of the dialog itself.
            cache_key: format!("cal-{:x}", short_hash(&dialog.system)),
        }
    }

    pub(crate) async fn send(
        &self,
        scenario: &str,
        label: &str,
        probe: &Probe,
    ) -> Result<Reading, SendError> {
        (self.log)(&format!("{scenario}: {label}"));
        self.rec.send(self.target, scenario, label, probe).await
    }
}

pub(crate) fn chars(tokens: usize, chars_per_token: f64) -> usize {
    (tokens as f64 * chars_per_token).round().max(1.0) as usize
}

/// Characters per token of our filler on this tokenizer, and the prompt tokens of an empty
/// dialog (the system prompt, a short question and the wire's frame). Two small requests.
pub async fn density(ctx: &Ctx<'_>) -> Result<(f64, u64), SendError> {
    let mut rng = ctx.rng(0xD);
    let dialog = Dialog::new(&ctx.nonce("density"), &mut rng, 6_000);
    let empty = ctx
        .send(
            "density",
            "question only",
            &ctx.probe(&dialog, dialog.prefix(0, ASK)),
        )
        .await?;
    let one = ctx
        .send(
            "density",
            "6000 characters",
            &ctx.probe(&dialog, dialog.all()),
        )
        .await?;
    let (a0, a1) = (empty.usage.input_tokens, one.usage.input_tokens);
    if a0 == 0 || a1 <= a0 {
        return Err(SendError::Failed(
            "the provider reported no prompt size (input_tokens), so no scenario can be read"
                .into(),
        ));
    }
    let filler = dialog.tail.len().saturating_sub(ASK.len());
    Ok((filler as f64 / (a1 - a0) as f64, a0))
}

/// Prime, repeats, appends, cuts and edits, then their boundary probes, on one base dialog, into `run`
/// (which already knows the density); what was measured before a failure stays in it.
pub async fn cache(ctx: &Ctx<'_>, run: &mut CacheRun) -> Result<(), SendError> {
    let chars_per_token = run.chars_per_token;
    let (user_chars, reply_chars) = (
        chars(USER_TOKENS, chars_per_token),
        chars(REPLY_TOKENS, chars_per_token),
    );
    let pairs = (ctx.opts.history_tokens as usize / (USER_TOKENS + REPLY_TOKENS)).max(8);
    let mut rng = ctx.rng(0xCAFE);
    let mut dialog = Dialog::new(&ctx.nonce("cache"), &mut rng, user_chars);
    for _ in 0..pairs {
        dialog.extend(&mut rng, reply_chars, user_chars);
    }
    run.points.push(run.overhead_tokens);

    // Cold: a fresh nonce means nothing of it can be cached yet.
    let probe = ctx.probe(&dialog, dialog.all());
    let prime = ctx.send("prime", "cold base", &probe).await?;
    let mut last_input = prime.usage.input_tokens;
    run.points.push(last_input);
    run.latency.push(point(&prime));

    for i in 0..ctx.opts.repeats {
        tokio::time::sleep(SETTLE).await;
        let r = ctx
            .send("repeat", &format!("identical #{}", i + 1), &probe)
            .await?;
        run.repeats.push(Hit {
            expected: last_input,
            read: r.usage.cache_read_tokens,
        });
    }

    for _ in 0..ctx.opts.appends {
        tokio::time::sleep(SETTLE).await;
        dialog.extend(&mut rng, reply_chars / 4, user_chars / 4);
        let label = format!("pair {}", dialog.turns());
        let r = ctx
            .send("append", &label, &ctx.probe(&dialog, dialog.all()))
            .await?;
        run.appends.push(Hit {
            expected: last_input,
            read: r.usage.cache_read_tokens,
        });
        last_input = r.usage.input_tokens;
        run.points.push(last_input);
    }
    run.base_tokens = last_input;

    if ctx.target.can_cut() {
        cuts(ctx, &dialog, run).await?;
    } else {
        run.skipped
            .push("cut and edit scenarios: the target owns the history".to_string());
    }
    Ok(())
}

async fn cuts(ctx: &Ctx<'_>, dialog: &Dialog, run: &mut CacheRun) -> Result<(), SendError> {
    let last = dialog.turns().saturating_sub(1).max(1);
    let at = |pct: usize| (dialog.turns() * pct / 100).clamp(1, last);
    let mut plan = vec![
        (
            "cut deep".to_string(),
            at(DEEP_PCT),
            dialog.without_pair(at(DEEP_PCT)),
        ),
        (
            "cut near tail".to_string(),
            at(TAIL_PCT),
            dialog.without_pair(at(TAIL_PCT)),
        ),
    ];
    for pct in EDIT_PCTS {
        plan.push((
            format!("one char at {pct}%"),
            at(pct),
            dialog.with_char_edit(at(pct)),
        ));
    }
    // Every change first, every boundary after: a boundary probe is the prompt up to a
    // change, and sent before it, it would refresh (or, on a cache that keeps whole
    // requests, create) an entry ending right where the change reads back to.
    let mut sent = Vec::with_capacity(plan.len());
    for (label, pairs_before, variant) in plan {
        tokio::time::sleep(SETTLE).await;
        let r = ctx
            .send("cut", &label, &ctx.probe(&variant, variant.all()))
            .await?;
        sent.push((label, pairs_before, r));
    }
    for (label, pairs_before, r) in sent {
        // Where the change starts, in tokens: the prompt up to it. Only its size is read.
        tokio::time::sleep(SETTLE).await;
        let prefix = ctx
            .send(
                "boundary",
                &format!("pairs before {label}"),
                &ctx.probe(dialog, dialog.prefix(pairs_before, ASK)),
            )
            .await?;
        run.cuts.push(CutSample {
            label,
            kept: prefix.usage.input_tokens.saturating_sub(ASK_SLACK),
            read: r.usage.cache_read_tokens,
            input: r.usage.input_tokens,
        });
    }
    Ok(())
}

fn point(reading: &Reading) -> LatencyPoint {
    LatencyPoint {
        uncached: reading
            .usage
            .input_tokens
            .saturating_sub(reading.usage.cache_read_tokens),
        ttft_ms: reading.ttft_ms.unwrap_or(0),
    }
}

/// Cold requests of growing size (each with its own nonce): first-token time against
/// uncached tokens, whose slope is the prefill speed.
pub async fn latency(ctx: &Ctx<'_>, run: &mut CacheRun) -> Result<(), SendError> {
    let chars_per_token = run.chars_per_token;
    let mut rng = ctx.rng(0x1A7);
    for (i, divisor) in LATENCY_DIVISORS.into_iter().enumerate() {
        let tokens = ctx.opts.history_tokens as usize / divisor;
        let dialog = Dialog::new(
            &ctx.nonce(&format!("latency{i}")),
            &mut rng,
            chars(tokens, chars_per_token),
        );
        let r = ctx
            .send(
                "latency",
                &format!("cold ~{tokens} tokens"),
                &ctx.probe(&dialog, dialog.all()),
            )
            .await?;
        run.latency.push(point(&r));
    }
    Ok(())
}

/// Each size is sent twice; the smallest whose second request read anything is the minimum.
pub async fn min_cacheable(ctx: &Ctx<'_>, run: &mut CacheRun) -> Result<(), SendError> {
    let chars_per_token = run.chars_per_token;
    let mut rng = ctx.rng(0x3C);
    for (i, size) in MIN_SIZES.into_iter().enumerate() {
        let dialog = Dialog::new(
            &ctx.nonce(&format!("min{i}")),
            &mut rng,
            chars(size, chars_per_token),
        );
        let probe = ctx.probe(&dialog, dialog.all());
        let first = ctx
            .send("min", &format!("~{size} tokens, first"), &probe)
            .await?;
        tokio::time::sleep(SETTLE).await;
        let second = ctx
            .send("min", &format!("~{size} tokens, second"), &probe)
            .await?;
        let result = MinProbe {
            tokens: first.usage.input_tokens,
            read: second.usage.cache_read_tokens,
        };
        run.min_probes.push(result);
        if result.read > 0 {
            break;
        }
    }
    Ok(())
}
