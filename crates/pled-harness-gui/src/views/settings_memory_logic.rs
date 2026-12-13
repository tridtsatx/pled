//! Settings › Context › Memory: what the status block shows, built from the daemon's
//! [`MemoryStatus`] without any widget so it can be tested directly, and the embedding-model
//! choices drawn from the model catalog.

use std::collections::HashMap;
use std::path::Path;

use gpui::SharedString;
use pled_harness_i18n::t;
use pled_harness_types::{
    Config, MemoryEmbedder, MemoryJob, MemoryStatus, ModelFlags, ModelInfo, ModelKind,
    ProviderAuthInfo, ZdrMode,
};

use crate::overlays::models::logic::{is_zdr_model, provider_usable};

use super::settings_logic::SelectOptionItem;

/// The key of the embedding model setting, whose free text the catalog picker replaces.
pub const EMBEDDING_MODEL_KEY: &str = "memory.embedding_model";

/// A download in flight.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// 0.0..=1.0.
    pub ratio: f32,
    /// `37% · model.safetensors`.
    pub label: String,
}

/// How the last finished job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeLine {
    pub ok: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryPageModel {
    /// `local · potion-base-8M`, `provider · opencode-go/text-embedding-3-small`, `off`.
    pub embedder: String,
    /// Whether recall uses embeddings right now, or why it does not.
    pub in_use: Option<String>,
    /// `global: 12 entries, 12 vectors` per scope that has a database.
    pub index: Vec<String>,
    /// `potion-base-8M · 31 MB · MIT · not downloaded`.
    pub local_model: Option<String>,
    /// The download button is offered (the model is not installed).
    pub show_download: bool,
    /// `Download local model (≈31 MB)`.
    pub download_label: String,
    pub can_download: bool,
    pub can_reindex: bool,
    /// Only this project's job can be cancelled; the id protects a later replacement.
    pub cancel_job_id: Option<u64>,
    pub progress: Option<Progress>,
    /// A rebuild is running.
    pub reindexing: bool,
    pub outcome: Option<OutcomeLine>,
}

/// `≈31 MB`: whole decimal megabytes, the way the model's size is quoted.
fn approx_mb(bytes: u64) -> String {
    t!(
        "settings-memory-approx-size",
        size = bytes.div_ceil(1_000_000).max(1)
    )
}

pub fn page_model(
    status: Option<&MemoryStatus>,
    cwd: &Path,
    routes: &[SelectOptionItem],
) -> MemoryPageModel {
    let Some(s) = status.filter(|s| s.cwd == cwd) else {
        return MemoryPageModel {
            embedder: t!("settings-memory-waiting"),
            in_use: None,
            index: Vec::new(),
            local_model: None,
            show_download: false,
            download_label: t!("settings-memory-download"),
            can_download: false,
            can_reindex: false,
            cancel_job_id: None,
            progress: None,
            reindexing: false,
            outcome: None,
        };
    };
    let enabled = s.embedder != MemoryEmbedder::Off;
    let embedder = match s.embedder {
        MemoryEmbedder::Off => t!("settings-memory-off"),
        MemoryEmbedder::Provider if s.embedding_model.is_empty() => {
            t!("settings-memory-provider-no-model")
        }
        MemoryEmbedder::Provider => t!("settings-memory-provider", model = &s.embedding_model),
        MemoryEmbedder::Local => t!("settings-memory-local", model = &s.local_model),
    };
    let in_use = if !enabled {
        Some(t!("settings-memory-keyword-only"))
    } else {
        match (&s.active_embedder, &s.unavailable) {
            (Some(id), _) => Some(t!("settings-memory-in-use", model = id)),
            (None, Some(reason)) => Some(t!("settings-memory-unavailable", reason = reason)),
            (None, None) => None,
        }
    };
    let index = s
        .scopes
        .iter()
        .map(|scope| {
            let name = match scope.scope.as_str() {
                "global" => t!("settings-memory-scope-global"),
                "project" => t!("settings-memory-scope-project"),
                other => other.to_owned(),
            };
            let line = t!(
                "settings-memory-index",
                scope = name,
                entries = scope.entries,
                vectors = scope.vectors,
            );
            if scope.stale > 0 {
                t!(
                    "settings-memory-index-stale",
                    index = line,
                    count = scope.stale
                )
            } else {
                line
            }
        })
        .collect();
    let local = s.local();
    let local_model = local.map(|m| {
        let mb = m.bytes as f64 / 1_000_000.0;
        let state = if m.installed {
            t!("settings-memory-installed")
        } else {
            t!("settings-memory-not-downloaded")
        };
        t!(
            "settings-memory-local-details",
            model = &m.id,
            size = format!("{mb:.1}"),
            license = &m.license,
            state = state,
        )
    });
    let busy = s.busy || s.job.is_some();
    let progress = match &s.job {
        Some(MemoryJob::Download {
            file, done, total, ..
        }) => {
            let ratio = if *total == 0 {
                1.0
            } else {
                (*done as f64 / *total as f64).clamp(0.0, 1.0) as f32
            };
            Some(Progress {
                ratio,
                label: t!(
                    "settings-memory-progress",
                    percent = format!("{:.0}", ratio * 100.0),
                    file = file,
                ),
            })
        }
        Some(MemoryJob::Reindex) | None => None,
    };
    MemoryPageModel {
        embedder,
        in_use,
        index,
        show_download: enabled && local.is_some_and(|m| !m.installed),
        download_label: match local {
            Some(m) => t!("settings-memory-download-size", size = approx_mb(m.bytes)),
            None => t!("settings-memory-download"),
        },
        can_download: enabled && !busy && local.is_some_and(|m| !m.installed),
        can_reindex: enabled
            && !busy
            && s.active_embedder.is_some()
            && (s.embedder != MemoryEmbedder::Provider
                || routes.iter().any(|option| {
                    !option.value.is_empty() && option.value.as_ref() == s.embedding_model
                })),
        cancel_job_id: s.job.as_ref().map(|_| s.job_id),
        local_model,
        progress,
        reindexing: matches!(s.job, Some(MemoryJob::Reindex)),
        outcome: s.outcome.as_ref().map(|o| OutcomeLine {
            ok: o.ok,
            text: o.message.clone(),
        }),
    }
}

/// Available embedding routes under the current session and strict ZDR policy.
/// A saved route never bypasses these filters.
pub fn embedding_model_options(
    models: &[ModelInfo],
    providers: &[ProviderAuthInfo],
    flags: &HashMap<String, ModelFlags>,
    session_zdr: bool,
    config: &Config,
) -> Vec<SelectOptionItem> {
    let strict_zdr = config.privacy.zdr_only;
    let require_zdr = strict_zdr || session_zdr || config.zdr == ZdrMode::Always;
    let mut out = vec![SelectOptionItem {
        value: SharedString::default(),
        label: SharedString::from(t!("settings-memory-not-set")),
    }];
    let mut routes: Vec<(String, String)> = models
        .iter()
        .filter(|m| m.kind == ModelKind::Embedding && config.is_model_allowed(&m.route))
        .filter_map(|m| {
            let provider = m.route.provider.as_str();
            let auth = providers.iter().find(|p| p.id == provider).or_else(|| {
                let canonical = pled_harness_auth::catalog::find(provider)?.id;
                providers.iter().find(|p| p.id == canonical)
            })?;
            let route = m.route.to_string();
            let flagged = flags.get(&route).is_some_and(|f| f.zdr_capable);
            (provider_usable(provider, Some(auth))
                && (!require_zdr || is_zdr_model(m, flagged, strict_zdr)))
            .then(|| (route, m.display_name.clone()))
        })
        .collect();
    routes.sort();
    routes.dedup_by(|a, b| a.0 == b.0);
    for (route, name) in routes {
        let label = if name.is_empty() || route.ends_with(&name) {
            route.clone()
        } else {
            format!("{route} · {name}")
        };
        out.push(SelectOptionItem {
            value: SharedString::from(route),
            label: SharedString::from(label),
        });
    }
    out
}

#[cfg(test)]
#[path = "settings_memory_logic_tests.rs"]
mod settings_memory_logic_tests;
