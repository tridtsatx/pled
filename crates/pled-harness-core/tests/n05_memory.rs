//! One process for the daemon's PLED_HOME. The proxy consumes
//! requests locally; it never forwards them or resolves a provider hostname.
use std::sync::{Arc, Mutex};

use pled_harness_config::Paths;
use pled_harness_core::host::SessionHost;
use pled_harness_core::{Core, CoreDeps};
use pled_harness_provider::ProviderRegistry;
use pled_harness_tools::builtin::memory::{MemoryReadTool, MemoryRecallTool, MemoryWriteTool};
use pled_harness_tools::test_support::stub_ctx;
use pled_harness_tools::{Tool, ToolCtx};
use pled_harness_types::{
    AgentId, Attach, Config, MemoryEmbedder, ModelFlags, ModelRoute, ProviderConfig, ZdrMode,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

async fn capture(stalled: Arc<tokio::sync::Notify>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            let mut len = 0;
            loop {
                line.clear();
                if socket.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut buf = vec![0; len];
            socket.read_exact(&mut buf).await.unwrap();
            let body: Value = serde_json::from_slice(&buf).unwrap();
            let n = body["input"].as_array().unwrap().len();
            if body["input"][0] == "stall" {
                stalled.notify_one();
                let _ = socket.read(&mut [0]).await;
                continue;
            }
            seen.lock().unwrap().push(body);
            let mut reply = json!({"data": vec![json!({"embedding": [1.0, 0.5]}); n]});
            if seen.lock().unwrap().len() != 3 {
                reply["usage"] = json!({"prompt_tokens": 50});
            }
            let reply = reply.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (proxy, requests)
}

async fn exercise(ctx: &ToolCtx) {
    MemoryWriteTool::default()
        .call(
            json!({"scope":"global", "title":"Build", "text":"cargo test"}),
            ctx,
        )
        .await
        .unwrap();
    let query = json!({"scope":"global", "query":"cargo"});
    let recall = MemoryRecallTool::default()
        .call(query.clone(), ctx)
        .await
        .unwrap();
    assert!(recall.content.contains("cargo test"));
    let alias = MemoryReadTool::default().call(query, ctx).await.unwrap();
    assert!(alias.content.contains("cargo test"));
}

#[tokio::test]
async fn memory_obeys_session_and_global_zdr_and_live_disable() {
    let tmp = tempfile::tempdir().unwrap();
    // SAFETY: sole test in this binary, before starting any worker threads.
    unsafe { std::env::set_var("PLED_HOME", tmp.path()) };
    // Keep tool storage isolated, but give Core its own paths and no config file.
    let paths = Paths::under(&tmp.path().join("daemon"));
    let stalled = Arc::new(tokio::sync::Notify::new());
    let (proxy, seen) = capture(stalled.clone()).await;
    let mut cfg = Config {
        zdr: ZdrMode::Session,
        ..Config::default()
    };
    for (id, capable) in [("private", true), ("other", false)] {
        cfg.providers.insert(
            id.into(),
            ProviderConfig {
                base_url: format!("http://{id}.example/v1"),
                proxy: Some(proxy.clone()),
                zdr: Some(capable),
                ..Default::default()
            },
        );
    }
    cfg.providers.insert(
        "router".into(),
        ProviderConfig {
            base_url: "http://openrouter.ai/api/v1".into(),
            proxy: Some(proxy.clone()),
            // OpenRouter's fixed policy ignores this manual preference.
            zdr: Some(false),
            ..Default::default()
        },
    );
    cfg.pricing.insert(
        "text-embedding-3-small".into(),
        pled_harness_types::Pricing {
            input_per_m: 2.0,
            ..Default::default()
        },
    );
    cfg.memory.embedder = MemoryEmbedder::Provider;
    cfg.memory.embedding_model = "other/text-embedding-3-small".into();
    let providers =
        ProviderRegistry::from_config_with_paths(&cfg, &Default::default(), None, &paths).unwrap();
    let db = tmp.path().join("session.db");
    let core = Core::new(CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(cfg.clone()),
        paths: paths.clone(),
        providers: Arc::new(providers),
        tools: pled_harness_tools::ToolRegistry::new(),
        tasks: pled_harness_exec::TaskManager::new(paths.spool_dir(), Default::default()),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: pled_harness_store::Store::open(&db).unwrap(),
        app_version: "test".into(),
        skills: Arc::default(),
    })
    .await;
    let id = core
        .open_session(Attach::New {
            cwd: tmp.path().to_owned(),
            model: Some(ModelRoute::new("private", "chat")),
            effort: None,
            mode: None,
        })
        .await
        .unwrap();
    let session = core.session(&id).unwrap();
    let mut ctx = stub_ctx(Arc::default());
    ctx.cwd = tmp.path().to_owned();
    ctx.session = id;
    ctx.host = Arc::new(SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    });
    session
        .set_model_flags(
            "other/text-embedding-3-small".into(),
            ModelFlags {
                zdr_capable: true,
                ..Default::default()
            },
        )
        .unwrap();
    let reload = |cfg: &Config| {
        core.reload_config(cfg.clone(), &Default::default())
            .unwrap();
    };

    exercise(&ctx).await;
    {
        let mut sent = seen.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0]["input"], json!(["Build\ncargo test"]));
        assert_eq!(sent[1]["input"], json!(["cargo"]));
        assert!(sent.iter().all(|body| body.get("provider").is_none()));
        sent.clear();
    }
    // Each embedding is its own request, not a chat turn. Missing usage is
    // unpriced, never estimated from the note or charged to the chat model.
    let mut exported = Vec::new();
    pled_harness_store::measurements::export(&db, &mut exported).unwrap();
    let calls: Vec<Value> = serde_json::Deserializer::from_slice(&exported)
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(calls.len(), 3);
    for call in &calls {
        assert_eq!(call["kind"], "embedding");
        assert_eq!(call["route"], "other/text-embedding-3-small");
        assert_eq!(call["requests"], 1);
    }
    assert_eq!(calls[0]["input"], 50);
    assert_eq!(calls[0]["price_source"], "api");
    assert_eq!(calls[2]["price_source"], "unknown");
    assert!(calls[2]["cost_usd"].is_null());
    let (persisted, count) = session
        .store
        .usage_with_requests(&session.id)
        .await
        .unwrap();
    assert_eq!(count, 3);
    for totals in [session.snapshot().usage, persisted] {
        assert_eq!(
            (totals.input, totals.turns, totals.unpriced_requests),
            (100, 0, 1)
        );
        assert_eq!(totals.cost_usd, Some(0.0002));
        assert_eq!(totals.context_tokens, 0);
    }
    let held = ctx.host.memory_embedder().await.unwrap();
    session.set_zdr(true).unwrap();
    exercise(&ctx).await;
    // A recall may hold its embedder across a toggle, between query and backfill.
    let result = tokio::task::spawn_blocking(move || held.embed(&["old note".into()]))
        .await
        .unwrap();
    assert!(result.is_err());
    assert!(seen.lock().unwrap().is_empty());

    cfg.memory.embedding_model = "private/text-embedding-3-small".into();
    reload(&cfg);
    exercise(&ctx).await;
    {
        let mut sent = seen.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(sent.iter().all(|body| body.get("provider").is_none()));
        sent.clear();
    }
    cfg.memory.embedding_model = "router/text-embedding-3-small".into();
    reload(&cfg);
    exercise(&ctx).await;
    assert!(seen.lock().unwrap().is_empty());
    session
        .set_model_flags(
            "router/text-embedding-3-small".into(),
            ModelFlags {
                zdr_capable: true,
                ..Default::default()
            },
        )
        .unwrap();
    exercise(&ctx).await;
    {
        let mut sent = seen.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(sent.iter().all(|body| body["provider"]["zdr"] == true));
        sent.clear();
    }
    session.set_zdr(false).unwrap();
    cfg.privacy.zdr_only = true;
    cfg.memory.embedding_model = "other/text-embedding-3-small".into();
    reload(&cfg);
    exercise(&ctx).await;
    assert!(seen.lock().unwrap().is_empty());
    cfg.memory.embedding_model = "router/text-embedding-3-small".into();
    reload(&cfg);
    exercise(&ctx).await;
    {
        let mut sent = seen.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(sent.iter().all(|body| body["provider"]["zdr"] == true));
        sent.clear();
    }
    cfg.memory.embedding_model = "private/text-embedding-3-small".into();
    reload(&cfg);
    exercise(&ctx).await;
    {
        let mut sent = seen.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(sent.iter().all(|body| body.get("provider").is_none()));
        sent.clear();
    }
    cfg.privacy.zdr_only = false;
    reload(&cfg);
    let held = ctx.host.memory_embedder().await.unwrap();
    cfg.memory.embedder = MemoryEmbedder::Off;
    reload(&cfg);
    exercise(&ctx).await;
    let result = tokio::task::spawn_blocking(move || held.embed(&["backfill".into()]))
        .await
        .unwrap();
    assert!(result.is_err());
    assert!(seen.lock().unwrap().is_empty());

    cfg.memory.embedder = MemoryEmbedder::Local;
    reload(&cfg);
    exercise(&ctx).await;
    assert!(seen.lock().unwrap().is_empty());
    assert!(!paths.data_dir.join("models").exists());
    // Five allowed batches of three. Local, disabled and denied attempts add nothing.
    let (_, count) = session
        .store
        .usage_with_requests(&session.id)
        .await
        .unwrap();
    assert_eq!(count, 15);
    let usage = session.snapshot().usage;
    assert_eq!(usage.input, 500);
    assert_eq!(usage.unpriced_requests, 5);

    // A cancelled tool can leave a blocking backfill behind. Close must stop the
    // stalled second batch, but the first must already be paid for on resume.
    cfg.memory.embedder = MemoryEmbedder::Provider;
    reload(&cfg);
    let emb = ctx.host.memory_embedder().await.unwrap();
    let stale = emb.clone();
    let backfill = tokio::task::spawn_blocking(move || {
        let mut inputs = vec!["note".into(); 64];
        inputs.push("stall".into());
        emb.embed(&inputs)
    });
    let deadline = std::time::Duration::from_secs(5);
    tokio::time::timeout(deadline, stalled.notified())
        .await
        .unwrap();
    assert!(!core.is_idle());
    tokio::time::timeout(deadline, core.close_session(&ctx.session))
        .await
        .unwrap();
    core.open_session(Attach::Resume {
        session: ctx.session.clone(),
    })
    .await
    .unwrap();
    let resumed = core.session(&ctx.session).unwrap();
    assert_eq!(resumed.snapshot().usage.input, 550);
    let (_, count) = resumed
        .store
        .usage_with_requests(&resumed.id)
        .await
        .unwrap();
    assert_eq!(count, 16);
    assert!(backfill.await.unwrap().is_err());
    assert!(
        tokio::task::spawn_blocking(move || stale.embed(&["late".into()]))
            .await
            .unwrap()
            .is_err()
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}
