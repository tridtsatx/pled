//! `pled calibrate <provider/model>` (hidden): the scenarios of `pled-harness-calibrate` against
//! one route, through the registry the daemon would build from the same config and
//! credentials. Developer tool: its messages are English, like `remote connect`.
//!
//! Output, in `<out>/<provider>_<model>_<stamp>/`: `records.jsonl` (one line per request:
//! counts and timings, never prompt text), `profile.toml` (a row for `cache_priors.toml`),
//! `summary.txt`, and `quality.json` when the quality test ran.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use pled_harness_calibrate::estimate::estimate;
use pled_harness_calibrate::loop_target::LoopTarget;
use pled_harness_calibrate::{JsonlSink, Options, ProviderTarget, Report, Target, now_stamp};
use pled_harness_config::Paths;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::cache_priors::{CachePriors, Channel};
use pled_harness_transport::McpServerSpec;
use pled_harness_types::{Config, ModelInfo, ModelRoute};

#[cfg(test)]
#[path = "calibrate_cmd_tests.rs"]
mod calibrate_cmd_tests;

pub struct CalibrateArgs {
    pub route: String,
    pub ttl: bool,
    pub quality: bool,
    pub out: Option<PathBuf>,
    pub tokens: u32,
    pub window: Option<u32>,
    pub seeds: u32,
    pub max_output: u32,
}

/// File-name safe: letters, digits, `.`, `-` stay; everything else becomes `_`.
fn safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn run(args: CalibrateArgs, paths: &Paths, config: &Config) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;
    rt.block_on(calibrate(args, paths, config))
}

async fn calibrate(args: CalibrateArgs, paths: &Paths, config: &Config) -> anyhow::Result<()> {
    let mut api_keys = BTreeMap::new();
    for (id, provider) in &config.providers {
        api_keys.insert(id.clone(), pled_harness_config::resolve_api_key(provider));
    }
    let registry = ProviderRegistry::from_config_at_paths(config, &api_keys, paths)
        .context("building the providers from the config")?;
    // Unlike the model picker, never reinterpret an unknown provider as a model prefix.
    let route = ModelRoute::parse_lossy(&args.route)
        .filter(|r| !r.model.contains('*') && !r.model.trim().is_empty())
        .with_context(|| format!("'{}' is not a provider/model route", args.route))?;
    let provider = registry
        .resolve(&route)
        .await
        .with_context(|| format!("no usable provider for {route}"))?;
    // A fallback to another provider would measure something else under this route's name.
    if provider.id() != route.provider {
        bail!(
            "{} is not available here (the registry offered '{}' instead): sign in or fix its config first",
            route,
            provider.id()
        );
    }
    // A configured override can reuse a builtin id for a different endpoint.
    if pled_harness_provider::find_builtin(&route.provider).is_some()
        && provider.telemetry_provider() != Some(route.provider.as_str())
    {
        bail!("{route}: cannot verify the builtin endpoint");
    }
    if route.provider == "openai" && api_keys.get("openai").is_some_and(Option::is_some) {
        bail!("{route}: use openai-api for a metered key, not the Codex subscription route");
    }
    let mut info = provider.model_info(&route.model);
    if info.route != route {
        bail!(
            "requested {route}, provider identified the model as {}",
            info.route
        );
    }
    registry.enrich_models(std::slice::from_mut(&mut info));
    let window = args.window.or_else(|| registry.context_window(&route));
    let transport = provider.loop_transport();
    let (today, stamp) = now_stamp();
    let mut options = Options::new(pled_harness_types::now_ms(), today);
    options.history_tokens = args.tokens;
    options.max_output_tokens = args.max_output;
    options.ttl = args.ttl;
    options.quality = args.quality;
    options.quality_seeds = args.seeds;
    let plan = preview(&info, transport.as_ref().map(|t| t.id()), &options, window)?;
    confirm(&plan, std::io::stdin().lock(), std::io::stderr().lock())?;

    let target: Box<dyn Target> = match transport {
        Some(transport) => {
            let exe = std::env::current_exe().context("the path of this program")?;
            // HACK: a stub MCP server entry. The CLI wants one for Pled Harness's tools; none
            // are offered here, so the bridge's socket does not exist. Remove when a transport
            // can open a session without MCP.
            let mcp = McpServerSpec {
                command: exe,
                args: vec![
                    "mcp-bridge".into(),
                    "--socket".into(),
                    paths
                        .runtime_dir
                        .join("calibrate-none.sock")
                        .display()
                        .to_string(),
                ],
                tools: Vec::new(),
            };
            Box::new(LoopTarget::new(
                transport,
                route.model.clone(),
                None,
                mcp,
                std::env::current_dir()?,
            ))
        }
        None => Box::new(ProviderTarget::new(provider, route.model.clone())),
    };

    let base = args
        .out
        .unwrap_or_else(|| paths.state_dir.join("calibration"));
    let dir = base.join(format!(
        "{}_{}_{stamp}",
        safe(&route.provider),
        safe(&route.model)
    ));
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let records =
        std::fs::File::create(dir.join("records.jsonl")).context("creating records.jsonl")?;
    eprintln!("calibrating {route}: records go to {}", dir.display());

    let report = pled_harness_calibrate::run(
        target.as_ref(),
        &options,
        Arc::new(JsonlSink::new(records)),
        window,
        &|step| eprintln!("  {step}"),
    )
    .await;
    write_outputs(&dir, &route, &report)?;
    println!("{}", report.summary());
    println!("wrote {}", dir.display());
    Ok(())
}

fn preview(
    info: &ModelInfo,
    loop_id: Option<&str>,
    opts: &Options,
    window: Option<u32>,
) -> anyhow::Result<String> {
    let route = &info.route;
    let channel = Channel::for_provider(&route.provider);
    if channel == Channel::Unknown
        || (channel == Channel::Cli) != loop_id.is_some()
        || loop_id.is_some_and(|id| id != route.provider)
    {
        bail!("{route}: unknown or mismatched channel; a third-party CLI is not an API");
    }
    if CachePriors::builtin()
        .quality_matrix()
        .get(&route.to_string())
        .is_some_and(|q| q.pending_id)
    {
        bail!("{route}: unconfirmed model id");
    }
    let direct = channel != Channel::Cli;
    let scenarios = if direct {
        "density, prime/repeat/append, deep/tail cuts, one-char edits, boundaries, latency, minimum cacheable, mid-edit"
    } else {
        "CLI sessions: prime and appended turns only (not API probes)"
    };
    let mut text = format!(
        "{route} ({channel:?}): {scenarios}; ~{} history tokens",
        opts.history_tokens
    );
    if opts.ttl {
        text.push_str("\nTTL: 3/6/16/40/65 min + possible refinement");
    }
    if opts.quality {
        let w = window
            .filter(|w| *w > 0)
            .context("quality needs a known window (pass --window)")?
            .min(opts.quality_max_tokens);
        if opts.quality_seeds == 0 {
            bail!("quality needs at least one seed");
        }
        text.push_str(&format!(
            "\nQuality: needle + multi-hop, 25/50/75/90% of {w}, {} seeds each",
            opts.quality_seeds
        ));
    }
    let tariff = info
        .pricing
        .filter(|_| channel == Channel::ApiKey && info.price_kind.is_api());
    let budget = estimate(opts, direct, window, tariff);
    let cost = match channel {
        Channel::ApiKey => budget
            .usd
            .map_or_else(|| "USD unknown".into(), |usd| format!("~{usd:.4} USD")),
        Channel::Subscription => "subscription quota".into(),
        Channel::Cli => "CLI quota; output and extra turns not controlled by Pled".into(),
        Channel::Unknown => bail!("unknown channel"),
    };
    let output = if direct {
        format!("{} capped output", budget.output)
    } else {
        "unknown output".into()
    };
    Ok(format!(
        "{text}\nEstimate: up to {} probes, ~{} input + {output} tokens, {cost} (no cache savings; framing and retries excluded)",
        budget.requests, budget.input
    ))
}

fn confirm(plan: &str, mut input: impl BufRead, mut output: impl Write) -> anyhow::Result<()> {
    writeln!(
        output,
        "{plan}\nSpend tokens on this run? Type yes to proceed:"
    )?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim() != "yes" {
        bail!("calibration cancelled");
    }
    Ok(())
}

fn write_outputs(dir: &Path, route: &ModelRoute, report: &Report) -> anyhow::Result<()> {
    let profile = report
        .profile_toml(&route.provider, &route.model)
        .context("rendering profile.toml")?;
    std::fs::write(dir.join("profile.toml"), profile).context("writing profile.toml")?;
    std::fs::write(dir.join("summary.txt"), report.summary()).context("writing summary.txt")?;
    if let Some(quality) = &report.measured.quality {
        let json = serde_json::to_string_pretty(quality).context("rendering quality.json")?;
        std::fs::write(dir.join("quality.json"), json).context("writing quality.json")?;
    }
    Ok(())
}
