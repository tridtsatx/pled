//! Settings › Context › Memory. One model download or full rebuild at a time.
//! Each connection watches its own project; only invalidations are shared.

mod messages;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use pled_harness_embed::local::{self, catalog};
use pled_harness_i18n::key;
use pled_harness_memory::{Embedder, MemoryError, MemoryStore};
use pled_harness_types::{
    LocalModelStatus, MAX_LOCAL_MODELS, MEMORY_STATUS_TEXT_MAX, MemoryEmbedder, MemoryJob,
    MemoryOp, MemoryOutcome, MemoryScopeStatus, MemoryStatus, Reply, now_ms,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::Core;

struct Running {
    id: u64,
    job: MemoryJob,
    cancel: CancellationToken,
}

pub(crate) struct MemorySlot {
    project: PathBuf,
    running: Option<Running>,
    outcome: Option<MemoryOutcome>,
    revision: u64,
    /// Revision of the last change that needs fresh counts, not just progress.
    changes: watch::Sender<u64>,
}

impl Default for MemorySlot {
    fn default() -> Self {
        let revision = now_ms();
        Self {
            project: PathBuf::new(),
            running: None,
            outcome: None,
            revision,
            changes: watch::Sender::new(revision),
        }
    }
}

impl MemorySlot {
    fn notify(&mut self, refresh: bool) {
        self.revision = now_ms().max(self.revision + 1);
        self.changes.send_modify(|base| {
            if refresh {
                *base = self.revision;
            }
        });
    }

    fn stamp(&self, status: &mut MemoryStatus) {
        let own = self.project == status.cwd;
        let running = self.running.as_ref().filter(|_| own);
        status.revision = self.revision;
        status.busy = self.running.is_some();
        status.job_id = running.map_or(0, |r| r.id);
        status.job = running.map(|r| r.job.clone());
        status.outcome = if own { self.outcome.clone() } else { None };
    }
}

/// One receiver per connection, dropped on disconnect or project switch. A slow
/// reader skips intermediate percentages, never the final state.
pub struct MemoryWatch {
    cwd: PathBuf,
    changes: watch::Receiver<u64>,
    base: Option<MemoryStatus>,
}

impl MemoryWatch {
    pub async fn changed(&mut self, core: &Core) -> Option<MemoryStatus> {
        loop {
            self.changes.changed().await.ok()?;
            {
                let slot = lock(&core.memory_slot);
                let refresh = *self.changes.borrow_and_update();
                if let Some(base) = &mut self.base
                    && base.revision >= refresh
                {
                    // Only the owning project needs progress. A full invalidation
                    // must not race the stamp and leave stale counts at a newer revision.
                    if base.job.is_none() {
                        continue;
                    }
                    slot.stamp(base);
                    return Some(base.clone());
                }
            }
            let status = core.memory_status(&self.cwd).await;
            self.base = status.busy.then(|| status.clone());
            return Some(status);
        }
    }
}

fn lock(slot: &Mutex<MemorySlot>) -> MutexGuard<'_, MemorySlot> {
    slot.lock().unwrap_or_else(|p| p.into_inner())
}

fn clip(text: &str) -> String {
    text.chars().take(MEMORY_STATUS_TEXT_MAX).collect()
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn error(message: String) -> Reply {
    Reply::Error {
        message: clip(&message),
    }
}

impl Core {
    pub fn watch_memory(&self, cwd: PathBuf) -> MemoryWatch {
        MemoryWatch {
            cwd,
            changes: lock(&self.memory_slot).changes.subscribe(),
            base: None,
        }
    }

    pub(super) fn memory_job_running(&self) -> bool {
        lock(&self.memory_slot).running.is_some()
    }

    pub(crate) fn push_memory_status(&self) {
        let mut slot = lock(&self.memory_slot);
        if let Some(running) = &slot.running {
            running.cancel.cancel();
        }
        slot.notify(true);
    }

    pub(crate) async fn handle_memory(&self, op: &MemoryOp, cwd: &Path) -> Reply {
        match op {
            MemoryOp::Status => Reply::MemoryStatus(Box::new(self.memory_status(cwd).await)),
            MemoryOp::Download { model } => self.start_memory_download(model.as_deref(), cwd).await,
            MemoryOp::Reindex => self.start_memory_reindex(cwd).await,
            MemoryOp::Cancel { job_id } => {
                let slot = lock(&self.memory_slot);
                if let Some(running) = &slot.running
                    && slot.project == cwd
                    && running.id == *job_id
                {
                    running.cancel.cancel();
                    return Reply::Ok;
                }
                drop(slot);
                error(self.memory_messages().text(key!("app-memory-no-job"), &[]))
            }
        }
    }

    fn memory_store(&self, cwd: &Path) -> Arc<MemoryStore> {
        let dir = self
            .deps
            .paths
            .config_file
            .parent()
            .unwrap_or(Path::new(""));
        pled_harness_tools::builtin::memory::store_for_dirs(dir, cwd)
    }

    fn models_dir(&self) -> PathBuf {
        local::models_dir(&self.deps.paths.data_dir)
    }

    async fn memory_status(&self, cwd: &Path) -> MemoryStatus {
        self.memory_snapshot(cwd).await.0
    }

    async fn memory_snapshot(&self, cwd: &Path) -> (MemoryStatus, Option<Arc<dyn Embedder>>) {
        let config = self.config();
        let cfg = &config.memory;
        let models_dir = self.models_dir();
        let mut status = MemoryStatus {
            cwd: cwd.to_owned(),
            revision: 0,
            busy: false,
            job_id: 0,
            job: None,
            outcome: None,
            embedder: cfg.embedder,
            embedding_model: clip(&cfg.embedding_model),
            local_model: catalog::find(&cfg.local_model)
                .map_or_else(|| clip(&cfg.local_model), |spec| spec.id),
            local_models: Vec::new(),
            active_embedder: None,
            unavailable: None,
            scopes: Vec::new(),
        };
        // Stamp before any await: a slow query must not outrank a later job result.
        lock(&self.memory_slot).stamp(&mut status);
        status.local_models = catalog::all()
            .iter()
            .take(MAX_LOCAL_MODELS)
            .map(|spec| LocalModelStatus {
                id: spec.id.clone(),
                bytes: spec.total_bytes(),
                license: clip(&spec.license),
                installed: spec.is_installed(&models_dir),
            })
            .collect();
        let providers = self.providers();
        let env = pled_harness_embed::ResolveEnv {
            registry: &providers,
            models_dir: &models_dir,
            runtime: tokio::runtime::Handle::current(),
        };
        let embedder = match pled_harness_embed::resolve(cfg, &env).await {
            Ok(embedder) => embedder,
            Err(e) => {
                status.unavailable = Some(clip(&self.memory_messages().embed_error(e)));
                None
            }
        };
        status.active_embedder = embedder.as_ref().map(|e| e.id().to_owned());
        let store = self.memory_store(cwd);
        let id = status.active_embedder.clone();
        status.scopes = tokio::task::spawn_blocking(move || store.index_status(id.as_deref()))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
            .map(|scopes| {
                scopes
                    .into_iter()
                    .map(|s| MemoryScopeStatus {
                        scope: s.scope.as_str().to_string(),
                        entries: count(s.entries),
                        vectors: count(s.vectors),
                        stale: count(s.stale_vectors),
                    })
                    .collect()
            })
            .unwrap_or_else(|e| {
                log::warn!("memory index status unavailable: {e}");
                Vec::new()
            });
        (status, embedder)
    }

    // No await between reserving the slot and spawning its owner: dropping a
    // request during an attachment transition cannot strand a running job.
    fn begin_memory_job(
        &self,
        status: &mut MemoryStatus,
        job: MemoryJob,
    ) -> Result<CancellationToken, &'static str> {
        let mut slot = lock(&self.memory_slot);
        if self.closing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(key!("app-memory-shutdown"));
        }
        if slot.running.is_some() {
            return Err(key!("app-memory-busy"));
        }
        if self.config().memory.embedder == MemoryEmbedder::Off {
            return Err(key!("app-memory-off"));
        }
        if slot.revision != status.revision {
            return Err(key!("app-memory-changed"));
        }
        let cancel = CancellationToken::new();
        slot.project.clone_from(&status.cwd);
        slot.outcome = None;
        slot.notify(true);
        slot.running = Some(Running {
            id: slot.revision,
            job,
            cancel: cancel.clone(),
        });
        slot.stamp(status);
        self.activity.notify_one();
        Ok(cancel)
    }

    fn finish_memory_job(&self, ok: bool, message: String) {
        let mut slot = lock(&self.memory_slot);
        slot.running = None;
        slot.outcome = Some(MemoryOutcome {
            ok,
            message: clip(&message),
        });
        slot.notify(true);
        self.activity.notify_one();
    }

    fn arc(&self) -> Option<Arc<Core>> {
        self.self_weak.get().and_then(std::sync::Weak::upgrade)
    }

    async fn start_memory_download(&self, model: Option<&str>, cwd: &Path) -> Reply {
        let config = self.config();
        let wanted = model.unwrap_or(&config.memory.local_model);
        let Some(spec) = catalog::find(wanted) else {
            return error(self.memory_messages().text(
                key!("app-memory-unknown-local"),
                &[("model", wanted.into())],
            ));
        };
        if config.memory.embedder == MemoryEmbedder::Off {
            return error(self.memory_messages().text(key!("app-memory-off"), &[]));
        }
        let mut status = self.memory_status(cwd).await;
        if spec.is_installed(&self.models_dir()) {
            return Reply::MemoryStatus(Box::new(status));
        }
        let client = match local::download::http_client(config.provider.proxy.as_deref()) {
            Ok(client) => client,
            Err(e) => return error(self.memory_messages().local_error(e)),
        };
        let Some(core) = self.arc() else {
            return error(
                self.memory_messages()
                    .text(key!("app-memory-shutdown"), &[]),
            );
        };
        let job = MemoryJob::Download {
            model: spec.id.clone(),
            file: spec
                .files
                .first()
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            done: 0,
            total: spec.total_bytes(),
        };
        let cancel = match self.begin_memory_job(&mut status, job) {
            Ok(token) => token,
            Err(key) => return error(self.memory_messages().text(key, &[])),
        };
        tokio::spawn(async move { core.run_download(spec, client, cancel).await });
        Reply::MemoryStatus(Box::new(status))
    }

    async fn run_download(
        &self,
        spec: catalog::ModelSpec,
        client: pled_harness_net::HttpClient,
        cancel: CancellationToken,
    ) {
        let models_dir = self.models_dir();
        let mut last_pct = 0;
        let mut progress = |p: &local::download::Progress<'_>| {
            let pct = (p.done * 100).checked_div(p.total).unwrap_or(100);
            if pct != last_pct {
                last_pct = pct;
                let mut slot = lock(&self.memory_slot);
                if let Some(Running {
                    job: MemoryJob::Download { file, done, .. },
                    ..
                }) = &mut slot.running
                {
                    *file = clip(p.file);
                    *done = p.done;
                    slot.notify(false);
                }
            }
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                self.finish_memory_job(false, self.memory_messages().text(key!("app-memory-download-cancelled"), &[]));
                return;
            }
            result = local::download::download(&spec, &models_dir, &client, &mut progress) => result,
        };
        let messages = self.memory_messages();
        let model = ("model", (&spec.id).into());
        match result {
            Ok(_) => self.finish_memory_job(
                true,
                messages.text(
                    key!("app-memory-installed"),
                    &[
                        model,
                        (
                            "size",
                            pled_harness_types::format_bytes(
                                usize::try_from(spec.total_bytes()).unwrap_or(usize::MAX),
                            )
                            .into(),
                        ),
                    ],
                ),
            ),
            Err(e) => self.finish_memory_job(
                false,
                messages.text(
                    key!("app-memory-download-failed"),
                    &[model, ("error", messages.local_error(e).into())],
                ),
            ),
        }
    }

    async fn start_memory_reindex(&self, cwd: &Path) -> Reply {
        let (mut status, embedder) = self.memory_snapshot(cwd).await;
        let Some(embedder) = embedder else {
            return error(
                status
                    .unavailable
                    .unwrap_or_else(|| self.memory_messages().text(key!("app-memory-off"), &[])),
            );
        };
        let Some(core) = self.arc() else {
            return error(
                self.memory_messages()
                    .text(key!("app-memory-shutdown"), &[]),
            );
        };
        let store = self.memory_store(cwd);
        let cancel = match self.begin_memory_job(&mut status, MemoryJob::Reindex) {
            Ok(token) => token,
            Err(key) => return error(self.memory_messages().text(key, &[])),
        };
        tokio::spawn(async move { core.run_reindex(store, embedder, cancel).await });
        Reply::MemoryStatus(Box::new(status))
    }

    async fn run_reindex(
        &self,
        store: Arc<MemoryStore>,
        embedder: Arc<dyn Embedder>,
        cancel: CancellationToken,
    ) {
        let id = embedder.id().to_owned();
        let model = Cancellable {
            embedder,
            cancel: cancel.clone(),
        };
        // Never release the slot while a blocking writer can still commit a batch.
        let result = tokio::task::spawn_blocking(move || store.reindex(&model)).await;
        let messages = self.memory_messages();
        match result {
            Ok(Ok(reports)) => self.finish_memory_job(true, messages.rebuilt(id, reports)),
            Ok(Err(_)) if cancel.is_cancelled() => self.finish_memory_job(
                false,
                messages.text(key!("app-memory-reindex-cancelled"), &[]),
            ),
            Ok(Err(e)) => self.finish_memory_job(
                false,
                messages.text(
                    key!("app-memory-reindex-failed"),
                    &[("error", e.to_string().into())],
                ),
            ),
            Err(e) => self.finish_memory_job(
                false,
                messages.text(
                    key!("app-memory-reindex-stopped"),
                    &[("error", e.to_string().into())],
                ),
            ),
        }
    }
}

struct Cancellable {
    embedder: Arc<dyn Embedder>,
    cancel: CancellationToken,
}

impl Embedder for Cancellable {
    fn id(&self) -> &str {
        self.embedder.id()
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        let check = || {
            if self.cancel.is_cancelled() {
                Err(MemoryError::Embedder("cancelled".into()))
            } else {
                Ok(())
            }
        };
        check()?;
        let vectors = self.embedder.embed(texts)?;
        check()?;
        Ok(vectors)
    }
}

#[cfg(test)]
#[path = "memory_ops_tests.rs"]
mod memory_ops_tests;
