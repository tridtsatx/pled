//! `pled memory`: status of the semantic memory layer, the explicit download of the local
//! embedding model, and the rebuild of the vector index. Nothing here runs unless the user
//! types it: the download never starts by itself, and enabling `[memory] embedder` only
//! reads settings.

use std::io::Write;
use std::sync::Arc;

use anyhow::Context;
use clap::Subcommand;
use pled_harness_config::Paths;
use pled_harness_embed::local::{self, catalog};
use pled_harness_embed::{EmbedError, LocalError};
use pled_harness_i18n::t;
use pled_harness_memory::{Embedder, MemoryError, MemoryStore, Scope};
use pled_harness_provider::{ProviderError, ProviderRegistry, ResponseStage};
use pled_harness_types::{Config, MemoryEmbedder};

#[cfg(test)]
#[path = "memory_cmd_tests.rs"]
mod memory_cmd_tests;

#[derive(Subcommand, Debug, PartialEq)]
pub enum MemoryAction {
    #[command(about = t!("cli-memory-help-status"), long_about = None)]
    Status,

    #[command(about = t!("cli-memory-help-download"), long_about = None)]
    Download {
        #[arg(help = t!("cli-memory-help-model"))]
        model: Option<String>,
    },

    #[command(about = t!("cli-memory-help-reindex"), long_about = None)]
    Reindex,
}

pub fn run(action: Option<MemoryAction>, config: &Config, paths: &Paths) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .context(t!("cli-memory-runtime-failed"))?;
    let mut out = std::io::stdout();
    match action.unwrap_or(MemoryAction::Status) {
        MemoryAction::Status => rt.block_on(status(config, paths, &mut out)),
        MemoryAction::Download { model } => rt.block_on(download(model, config, paths, &mut out)),
        MemoryAction::Reindex => rt.block_on(reindex(config, paths, &mut out)),
    }
}

fn store_for(paths: &Paths) -> anyhow::Result<Arc<MemoryStore>> {
    let config_dir = paths
        .config_file
        .parent()
        .unwrap_or(std::path::Path::new(""));
    let cwd = std::env::current_dir().context(t!("cli-memory-cwd-failed"))?;
    Ok(pled_harness_tools::builtin::memory::store_for_dirs(
        config_dir, &cwd,
    ))
}

fn registry(config: &Config, paths: &Paths) -> anyhow::Result<ProviderRegistry> {
    let api_keys = config
        .providers
        .iter()
        .map(|(id, p)| (id.clone(), pled_harness_config::resolve_api_key(p)))
        .collect();
    ProviderRegistry::from_config_at_paths(config, &api_keys, paths)
        .map_err(|e| anyhow::anyhow!("{}", provider_error(&e)))
}

async fn embedder(config: &Config, paths: &Paths) -> anyhow::Result<Option<Arc<dyn Embedder>>> {
    if config.memory.embedder == MemoryEmbedder::Off {
        local::release();
        return Ok(None);
    }
    let registry = registry(config, paths)?;
    let models_dir = local::models_dir(&paths.data_dir);
    let env = pled_harness_embed::ResolveEnv {
        registry: &registry,
        models_dir: &models_dir,
        runtime: tokio::runtime::Handle::current(),
    };
    pled_harness_embed::resolve(&config.memory, &env)
        .await
        .map_err(|e| anyhow::anyhow!("{}", embed_error(&e)))
}

pub async fn status(config: &Config, paths: &Paths, out: &mut impl Write) -> anyhow::Result<()> {
    let m = &config.memory;
    let setting = match m.embedder {
        MemoryEmbedder::Off => t!("cli-memory-embedder-off"),
        MemoryEmbedder::Local => t!("cli-memory-embedder-local"),
        MemoryEmbedder::Provider => t!("cli-memory-embedder-provider"),
    };
    writeln!(
        out,
        "{}",
        t!("cli-memory-status-embedder", setting = setting)
    )?;
    if m.embedder == MemoryEmbedder::Provider {
        writeln!(
            out,
            "{}",
            t!("cli-memory-status-model", model = &m.embedding_model)
        )?;
    }
    let models_dir = local::models_dir(&paths.data_dir);
    for spec in catalog::all() {
        let state = if spec.is_installed(&models_dir) {
            t!("cli-memory-installed")
        } else {
            t!("cli-memory-not-downloaded")
        };
        writeln!(
            out,
            "{}",
            t!(
                "cli-memory-status-local",
                model = &spec.id,
                size = human_bytes(spec.total_bytes()),
                license = &spec.license,
                state = state
            )
        )?;
    }
    let emb = match embedder(config, paths).await {
        Ok(e) => e,
        Err(e) => {
            writeln!(
                out,
                "{}",
                t!("cli-memory-unavailable", error = e.to_string())
            )?;
            None
        }
    };
    let store = store_for(paths)?;
    let id = emb.as_ref().map(|e| e.id().to_string());
    let status = tokio::task::spawn_blocking(move || store.index_status(id.as_deref()))
        .await
        .context(t!("cli-memory-status-failed"))?
        .map_err(|e| anyhow::anyhow!("{}", memory_error(&e)))?;
    for s in status {
        let stale = if s.stale_vectors > 0 {
            t!("cli-memory-status-stale", count = s.stale_vectors)
        } else {
            String::new()
        };
        writeln!(
            out,
            "{}",
            t!(
                "cli-memory-status-scope",
                scope = scope_name(s.scope),
                entries = s.entries,
                vectors = s.vectors,
                stale = stale
            )
        )?;
    }
    Ok(())
}

pub async fn download(
    model: Option<String>,
    config: &Config,
    paths: &Paths,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let wanted = model.unwrap_or_else(|| config.memory.local_model.clone());
    let spec = catalog::find(&wanted).with_context(|| {
        let known: Vec<String> = catalog::all().into_iter().map(|m| m.id).collect();
        t!(
            "cli-memory-unknown-model",
            model = &wanted,
            known = known.join(", ")
        )
    })?;
    if config.memory.embedder == MemoryEmbedder::Off {
        anyhow::bail!("{}", t!("cli-memory-download-off"));
    }
    let models_dir = local::models_dir(&paths.data_dir);
    if spec.is_installed(&models_dir) {
        writeln!(
            out,
            "{}",
            t!("cli-memory-already-installed", model = &spec.id)
        )?;
        return Ok(());
    }
    writeln!(
        out,
        "{}",
        t!(
            "cli-memory-downloading",
            model = &spec.id,
            size = human_bytes(spec.total_bytes()),
            license = &spec.license,
            url = &spec.base_url
        )
    )?;
    let client = local::download::http_client(config.provider.proxy.as_deref())
        .map_err(|e| anyhow::anyhow!("{}", local_error(&e)))?;
    let mut last_pct = 101;
    let dir = local::download::download(&spec, &models_dir, &client, &mut |p| {
        let pct = (p.done * 100).checked_div(p.total).unwrap_or(100);
        if pct != last_pct {
            last_pct = pct;
            eprint!(
                "\r{}   ",
                t!("cli-memory-progress", percent = pct, file = p.file)
            );
        }
    })
    .await
    .map_err(|e| anyhow::anyhow!("{}", local_error(&e)))?;
    eprintln!();
    writeln!(
        out,
        "{}",
        t!(
            "cli-memory-install-done",
            model = &spec.id,
            dir = dir.display().to_string()
        )
    )?;
    writeln!(out, "{}", t!("cli-memory-enable-hint"))?;
    Ok(())
}

pub async fn reindex(config: &Config, paths: &Paths, out: &mut impl Write) -> anyhow::Result<()> {
    let Some(emb) = embedder(config, paths).await? else {
        anyhow::bail!("{}", t!("cli-memory-reindex-off"));
    };
    reindex_store(store_for(paths)?, emb, out).await
}

async fn reindex_store(
    store: Arc<MemoryStore>,
    emb: Arc<dyn Embedder>,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let id = emb.id().to_string();
    // The embedder blocks (network or CPU): a blocking thread, not the async worker.
    let reports = tokio::task::spawn_blocking(move || store.reindex(emb.as_ref()))
        .await
        .context(t!("cli-memory-reindex-failed"))?
        .map_err(|e| anyhow::anyhow!("{}", memory_error(&e)))?;
    for r in reports {
        writeln!(
            out,
            "{}",
            t!(
                "cli-memory-reindex-scope",
                scope = scope_name(r.scope),
                embedded = r.embedded,
                purged = r.purged,
                unindexed = r.unindexed
            )
        )?;
    }
    writeln!(out, "{}", t!("cli-memory-reindex-done", model = id))?;
    Ok(())
}

fn scope_name(scope: Scope) -> String {
    match scope {
        Scope::Global => t!("cli-memory-scope-global"),
        Scope::Project => t!("cli-memory-scope-project"),
    }
}

fn embed_error(error: &EmbedError) -> String {
    match error {
        EmbedError::NoModel => t!("cli-memory-no-model"),
        EmbedError::UnknownRoute(route) => t!("cli-memory-unknown-route", route = route),
        EmbedError::NotEmbeddingModel(route) => t!("cli-memory-not-embedding", route = route),
        EmbedError::Provider(e) => provider_error(e),
        EmbedError::Local(e) => local_error(e),
    }
}

fn local_error(error: &LocalError) -> String {
    match error {
        LocalError::Io(e) => t!("cli-memory-io-error", error = e.to_string()),
        LocalError::Http(e) => t!("cli-memory-http-error", error = e),
        LocalError::SizeMismatch {
            file,
            expected,
            got,
        } => t!(
            "cli-memory-size-mismatch",
            file = file,
            expected = *expected,
            got = *got
        ),
        LocalError::ChecksumMismatch {
            file,
            expected,
            got,
        } => t!(
            "cli-memory-checksum-mismatch",
            file = file,
            expected = expected,
            got = got
        ),
        LocalError::Model(e) => t!("cli-memory-model-error", error = e),
        LocalError::Unknown(model) => t!("cli-memory-unknown-local", model = model),
        LocalError::NotDownloaded { model } => t!("cli-memory-model-not-downloaded", model = model),
    }
}

fn provider_error(error: &ProviderError) -> String {
    match error {
        ProviderError::Config(e) => t!("cli-memory-provider-config", error = e),
        ProviderError::Auth(e) => t!("cli-memory-provider-auth", error = e),
        ProviderError::RateLimited(e) => t!("cli-memory-provider-rate-limit", error = e),
        ProviderError::UsageLimit { message, .. } => {
            t!("cli-memory-provider-usage-limit", error = message)
        }
        ProviderError::Http { status, message } => t!(
            "cli-memory-provider-http",
            status = *status,
            error = message
        ),
        ProviderError::Transport(e) => t!("cli-memory-provider-transport", error = e),
        ProviderError::IdleTimeout(seconds) => t!("cli-memory-provider-idle", seconds = *seconds),
        ProviderError::ContentPolicy(e) => t!("cli-memory-provider-content-policy", error = e),
        ProviderError::ContextLength(e) => t!("cli-memory-provider-context-length", error = e),
        ProviderError::Rejected(e) => t!("cli-memory-provider-rejected", error = e),
        ProviderError::Malformed(e) => t!("cli-memory-provider-malformed", error = e),
        ProviderError::Cancelled => t!("cli-memory-cancelled"),
        ProviderError::RegionBlocked { provider } => {
            t!("cli-memory-provider-region", provider = provider)
        }
        ProviderError::NoResponse {
            provider,
            stage,
            secs,
        } => {
            let stage = match stage {
                ResponseStage::Headers => t!("cli-memory-response-headers"),
                ResponseStage::FirstByte => t!("cli-memory-response-first-byte"),
            };
            t!(
                "cli-memory-provider-no-response",
                provider = provider,
                stage = stage,
                seconds = *secs
            )
        }
    }
}

fn memory_error(error: &MemoryError) -> String {
    match error {
        MemoryError::Sqlite(e) => t!("cli-memory-db-error", error = e.to_string()),
        MemoryError::Io(e) => t!("cli-memory-io-error", error = e.to_string()),
        MemoryError::Invalid(e) => t!("cli-memory-invalid", error = e),
        MemoryError::NotFound(id) => t!("cli-memory-not-found", id = id),
        MemoryError::Embedder(e) => t!("cli-memory-embedding-error", error = e),
    }
}

fn human_bytes(n: u64) -> String {
    if n >= 1_000_000 {
        t!(
            "cli-memory-size-mb",
            size = format!("{:.1}", n as f64 / 1_000_000.0)
        )
    } else {
        t!("cli-memory-size-kb", size = n.div_ceil(1000))
    }
}
