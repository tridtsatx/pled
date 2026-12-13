//! One calibration run: the scenarios in order, each failure kept as an error line instead of
//! ending the run (a measurement that cost money keeps what it has).

use std::sync::Arc;

use crate::analyze::{Calibrated, calibrate};
use crate::measure::{CacheRun, Measurements};
use crate::options::Options;
use crate::record::{Recorder, Sink};
use crate::scenarios::{self, Ctx};
use crate::target::Target;
use crate::{mid_edit, quality, ttl};

/// A target whose tokenizer cannot be measured (the CLI frames every message) is sized by
/// this guess; the scenarios read real token counts from usage either way.
const ASSUMED_CHARS_PER_TOKEN: f64 = 4.0;

/// Everything a run produced.
pub struct Report {
    pub label: String,
    pub options: Options,
    pub measured: Measurements,
    pub calibrated: Calibrated,
}

/// Runs the scenarios `opts` asks for against `target`. `window` is the model's context
/// window, needed by the quality test. `log` hears each step as it starts.
pub async fn run(
    target: &dyn Target,
    opts: &Options,
    sink: Arc<dyn Sink>,
    window: Option<u32>,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Report {
    let rec = Recorder::new(sink);
    let ctx = Ctx {
        target,
        rec: &rec,
        opts,
        log,
    };
    let mut measured = Measurements::default();
    let mut cache = CacheRun::default();
    cache_scenarios(&ctx, &mut cache, &mut measured).await;
    measured.cache = Some(cache);

    if target.can_cut() {
        match mid_edit::run(&ctx).await {
            Ok(mid) => measured.mid_edit = Some(mid),
            Err(err) => measured.errors.push(format!("mid edit: {err}")),
        }
    } else if let Some(cache) = measured.cache.as_mut() {
        cache
            .skipped
            .push("mid-history edit: the target owns the history".to_string());
    }

    target.close_sessions().await;
    if opts.ttl {
        let chars_per_token = measured
            .cache
            .as_ref()
            .map_or(ASSUMED_CHARS_PER_TOKEN, |c| c.chars_per_token);
        let run = ttl::run(&ctx, chars_per_token).await;
        target.close_sessions().await;
        measured.ttl = run.probes;
        measured
            .errors
            .extend(run.errors.into_iter().map(|e| format!("ttl: {e}")));
    }

    if opts.quality {
        match window {
            Some(window) => match quality::run(target, &rec, opts, window, log).await {
                Ok(run) => measured.quality = Some(run),
                Err(err) => measured.errors.push(format!("quality: {err}")),
            },
            None => measured
                .errors
                .push("quality: the model's context window is unknown (pass --window)".to_string()),
        }
    }
    let calibrated = calibrate(&measured);
    Report {
        label: target.label(),
        options: opts.clone(),
        measured,
        calibrated,
    }
}

async fn cache_scenarios(ctx: &Ctx<'_>, cache: &mut CacheRun, measured: &mut Measurements) {
    let mut fail =
        |what: &str, err: crate::target::SendError| measured.errors.push(format!("{what}: {err}"));
    if ctx.target.can_cut() {
        match scenarios::density(ctx).await {
            Ok((chars_per_token, overhead)) => {
                cache.chars_per_token = chars_per_token;
                cache.overhead_tokens = overhead;
            }
            Err(err) => return fail("density", err),
        }
    } else {
        cache.chars_per_token = ASSUMED_CHARS_PER_TOKEN;
    }
    if let Err(err) = scenarios::cache(ctx, cache).await {
        fail("cache scenarios", err);
    }
    if ctx.target.can_cut() {
        if let Err(err) = scenarios::latency(ctx, cache).await {
            fail("latency", err);
        }
        if let Err(err) = scenarios::min_cacheable(ctx, cache).await {
            fail("minimum cacheable size", err);
        }
    }
}
