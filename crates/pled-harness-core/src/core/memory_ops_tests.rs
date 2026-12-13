use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_memory::{Embedder, Kind, MemoryError, NewEntry, Scope};
use pled_harness_provider::ProviderRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    Config, MemoryEmbedder, MemoryJob, MemoryOp, MemoryStatus, Reply, Request,
};

use crate::core::{Core, CoreDeps};

async fn core(tmp: &tempfile::TempDir, config: Config) -> Arc<Core> {
    let paths = Paths::under(tmp.path());
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths,
        providers: Arc::new(ProviderRegistry::empty()),
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(
            tmp.path().to_path_buf(),
            pled_harness_types::ExecConfig::default(),
        ),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().expect("store"),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    Core::new(deps).await
}

async fn ask(core: &Core, tmp: &tempfile::TempDir, op: MemoryOp) -> Reply {
    core.handle_global(&Request::Memory {
        op,
        cwd: tmp.path().join("project"),
    })
    .await
    .expect("a global request")
}

fn status(reply: Reply) -> MemoryStatus {
    match reply {
        Reply::MemoryStatus(status) => *status,
        other => panic!("expected MemoryStatus, got {other:?}"),
    }
}

#[tokio::test]
async fn status_of_a_fresh_install_is_off_and_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, Config::default()).await;
    let s = status(ask(&core, &tmp, MemoryOp::Status).await);
    assert_eq!(s.embedder, MemoryEmbedder::Off);
    assert_eq!(s.active_embedder, None);
    assert_eq!(s.unavailable, None);
    assert_eq!(s.local_model, "potion-base-8M");
    let local = s.local().expect("the default local model is listed");
    assert!(!local.installed);
    assert!(local.bytes > 30_000_000, "{} bytes", local.bytes);
    assert!(
        s.scopes.is_empty(),
        "no database exists yet: {:?}",
        s.scopes
    );
    assert_eq!(s.job, None);
    assert_eq!(s.outcome, None);
}

#[tokio::test]
async fn status_explains_why_the_configured_embedder_is_unusable() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    let s = status(ask(&core, &tmp, MemoryOp::Status).await);
    assert_eq!(s.active_embedder, None);
    assert!(
        s.unavailable
            .as_deref()
            .is_some_and(|m| m.contains("not downloaded")),
        "{:?}",
        s.unavailable
    );
}

#[tokio::test]
async fn missing_model_and_rebuild_failure_use_the_daemon_language() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = local_config();
    config.ui.language = "ru-RU".into();
    let core = core(&tmp, config).await;
    let s = status(ask(&core, &tmp, MemoryOp::Status).await);
    assert!(s.unavailable.unwrap().contains("не скачана"));
    let reply = ask(&core, &tmp, MemoryOp::Reindex).await;
    assert!(matches!(reply, Reply::Error { message } if message.contains("не скачана")));
}

#[tokio::test]
async fn reindex_with_the_embedder_off_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, off_config()).await;
    let Reply::Error { message } = ask(&core, &tmp, MemoryOp::Reindex).await else {
        panic!("expected an error");
    };
    assert!(message.contains("off"), "{message}");
    assert_eq!(status(ask(&core, &tmp, MemoryOp::Status).await).job, None);
}

#[tokio::test]
async fn an_unknown_local_model_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, off_config()).await;
    let reply = ask(
        &core,
        &tmp,
        MemoryOp::Download {
            model: Some("no-such-model".into()),
        },
    )
    .await;
    assert!(matches!(reply, Reply::Error { message } if message.contains("unknown local model")));
}

#[tokio::test]
async fn off_refuses_even_an_explicit_download() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, off_config()).await;
    assert!(matches!(
        ask(&core, &tmp, MemoryOp::Download { model: None }).await,
        Reply::Error { message } if message.contains("off")
    ));
    assert!(!core.models_dir().exists());
}

fn off_config() -> Config {
    let mut config = Config::default();
    config.ui.language = "en".into();
    config
}

fn local_config() -> Config {
    let mut config = off_config();
    config.memory.embedder = MemoryEmbedder::Local;
    config
}

#[tokio::test]
async fn a_failed_download_ends_with_an_outcome_pushed_to_clients() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    // Fail before any request leaves the machine.
    let data = Paths::under(tmp.path()).data_dir;
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("models"), b"not a directory").unwrap();
    let mut events = core.watch_memory(tmp.path().join("project"));

    let started = status(ask(&core, &tmp, MemoryOp::Download { model: None }).await);
    assert!(matches!(
        started.job,
        Some(MemoryJob::Download { done: 0, .. })
    ));

    let finished = loop {
        let s = events.changed(&core).await.unwrap();
        if s.job.is_none() {
            break s;
        }
    };
    let outcome = finished.outcome.clone().expect("an outcome");
    assert!(!outcome.ok);
    assert!(
        outcome
            .message
            .contains("Download of potion-base-8M failed"),
        "{outcome:?}"
    );
    assert!(!finished.local().expect("listed").installed);
    // The slot is free again and the reply of a status request carries the same outcome.
    let again = status(ask(&core, &tmp, MemoryOp::Status).await);
    assert_eq!(again.job, None);
    assert_eq!(again.outcome, Some(outcome));
}

#[tokio::test]
async fn watches_refresh_distinct_counts_and_only_the_owner_sees_the_job() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    for (cwd, title) in [(&a, "one"), (&b, "two"), (&b, "three")] {
        core.memory_store(cwd)
            .write(Scope::Project, NewEntry::new(Kind::Fact, title, title))
            .unwrap();
    }
    let mut first = core.watch_memory(a.clone());
    let mut second = core.watch_memory(b.clone());
    core.push_memory_status();
    let sa = first.changed(&core).await.unwrap();
    let sb = second.changed(&core).await.unwrap();
    assert_eq!((&sa.cwd, sa.scopes[0].entries), (&a, 1));
    assert_eq!((&sb.cwd, sb.scopes[0].entries), (&b, 2));
    let mut started = sa;
    let cancel = core
        .begin_memory_job(&mut started, MemoryJob::Reindex)
        .unwrap();
    assert!(!core.is_idle());
    assert!(futures::poll!(std::pin::pin!(core.activity().notified())).is_ready());
    let other = second.changed(&core).await.unwrap();
    assert!(other.busy && other.job.is_none() && other.outcome.is_none());
    assert!(matches!(
        core.handle_memory(&MemoryOp::Download { model: None }, &b).await,
        Reply::Error { message } if message.contains("already running")
    ));
    let op = MemoryOp::Cancel {
        job_id: started.job_id,
    };
    assert!(matches!(
        core.handle_memory(&op, &b).await,
        Reply::Error { .. }
    ));
    assert!(!cancel.is_cancelled());
    assert!(matches!(core.handle_memory(&op, &a).await, Reply::Ok));
    assert!(cancel.is_cancelled());
    assert!(!core.is_idle(), "the writer has not returned yet");
    core.finish_memory_job(false, "stopped".into());
    assert!(core.is_idle());
    assert!(futures::poll!(std::pin::pin!(core.activity().notified())).is_ready());
    let finished = first.changed(&core).await.unwrap();
    assert_eq!(finished.outcome.unwrap().message, "stopped");
    let other = second.changed(&core).await.unwrap();
    assert!(!other.busy && other.outcome.is_none());
    let mut next = core.memory_status(&a).await;
    let token = core
        .begin_memory_job(&mut next, MemoryJob::Reindex)
        .unwrap();
    assert!(matches!(
        core.handle_memory(&op, &a).await,
        Reply::Error { .. }
    ));
    assert!(!token.is_cancelled());
}

#[tokio::test]
async fn shutdown_cancels_the_memory_owner_and_rejects_late_reservations() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    let mut status = core.memory_status(tmp.path()).await;
    let cancel = core
        .begin_memory_job(&mut status, MemoryJob::Reindex)
        .unwrap();
    core.shutdown().await;
    assert!(cancel.is_cancelled());
    core.finish_memory_job(false, "stopped".into());
    let mut status = core.memory_status(tmp.path()).await;
    assert!(
        core.begin_memory_job(&mut status, MemoryJob::Reindex)
            .is_err()
    );
}

struct TestEmbedder(bool);

impl Embedder for TestEmbedder {
    fn id(&self) -> &str {
        "fixture"
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        if self.0 {
            Ok(vec![vec![1.0, 0.0]; texts.len()])
        } else {
            Err(MemoryError::Embedder("offline".into()))
        }
    }
}

#[tokio::test]
async fn rebuild_reports_current_vectors_dropped_failure_and_cancellation() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    let cwd = tmp.path().join("project");
    let store = core.memory_store(&cwd);
    store
        .write(
            Scope::Project,
            NewEntry::new(Kind::Fact, "one", "first note"),
        )
        .unwrap();
    store.reindex(&TestEmbedder(true)).unwrap();
    for (works, cancel, expected) in [
        (true, false, "vectors dropped: 1"),
        (false, false, "offline"),
        (true, true, "cancelled"),
    ] {
        let mut started = core.memory_status(&cwd).await;
        let token = core
            .begin_memory_job(&mut started, MemoryJob::Reindex)
            .unwrap();
        if cancel {
            token.cancel();
        }
        core.run_reindex(store.clone(), Arc::new(TestEmbedder(works)), token)
            .await;
        let s = core.memory_status(&cwd).await;
        assert!(s.job.is_none() && !s.busy);
        let outcome = s.outcome.unwrap();
        assert_eq!(outcome.ok, works && !cancel);
        assert!(outcome.message.contains(expected), "{outcome:?}");
    }
}

#[tokio::test]
async fn download_resumes_verified_fixture_or_cancels_without_network() {
    use pled_harness_embed::local::catalog::{FileSpec, ModelSpec};
    let tmp = tempfile::tempdir().unwrap();
    let core = core(&tmp, local_config()).await;
    let cwd = tmp.path().join("project");
    let spec = ModelSpec {
        id: "tiny".into(),
        revision: "v1".into(),
        license: "MIT".into(),
        description: String::new(),
        base_url: "http://127.0.0.1:0".into(),
        files: vec![FileSpec {
            name: "tiny.bin".into(),
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        }],
    };
    let staging = spec
        .dir(&core.models_dir())
        .with_file_name(".partial-tiny-v1");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("tiny.bin"), b"abc").unwrap();
    for cancel in [true, false] {
        let mut started = core.memory_status(&cwd).await;
        let job = MemoryJob::Download {
            model: spec.id.clone(),
            file: "tiny.bin".into(),
            done: 0,
            total: 3,
        };
        let token = core.begin_memory_job(&mut started, job).unwrap();
        if cancel {
            token.cancel();
        }
        let client = pled_harness_embed::local::download::http_client(None).unwrap();
        core.run_download(spec.clone(), client, token).await;
        let s = core.memory_status(&cwd).await;
        let outcome = s.outcome.unwrap();
        assert!(!s.busy && s.job.is_none());
        assert_eq!(outcome.ok, !cancel);
        assert_eq!(spec.is_installed(&core.models_dir()), !cancel);
        assert!(outcome.message.contains(if cancel {
            "cancelled"
        } else {
            "Installed tiny"
        }));
    }
}
