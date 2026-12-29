use std::sync::{Arc, Mutex};

use base64::Engine as _;
use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_provider::{MockProvider, ProviderRegistry, SttStreamEvent};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::{
    Config, Event, ModelInfo, ModelKind, ModelRoute, Reply, Request, VoiceStreamMode,
};

use crate::core::{Core, CoreDeps};

async fn core_with_providers(
    root: &std::path::Path,
    providers: Arc<ProviderRegistry>,
) -> Arc<Core> {
    let paths = Paths::under(root);
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(Config::default()),
        paths,
        providers,
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(root.join("tasks"), Default::default()),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().expect("store"),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    Core::new(deps).await
}

#[tokio::test]
async fn voice_batch_and_stream_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut registry = ProviderRegistry::empty();
    let mock = Arc::new(MockProvider::new("deepgram"));
    mock.set_models(vec![ModelInfo {
        route: ModelRoute::new("deepgram", "nova-3"),
        display_name: "Nova 3".to_string(),
        kind: ModelKind::Stt,
        supports_audio: true,
        supports_realtime_stt: true,
        ..Default::default()
    }]);
    mock.push_stt(Ok("hello batch".to_string()));
    mock.push_stt_stream(vec![
        SttStreamEvent::Partial("hel".to_string()),
        SttStreamEvent::Final("hello stream".to_string()),
    ]);
    registry.insert(mock);

    let core = core_with_providers(dir.path(), Arc::new(registry)).await;
    let scope = core.voice_scope();
    let events: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    let sink: super::VoiceEventSink = Arc::new(move |ev| {
        sink_events.lock().unwrap().push(ev);
    });

    // Global handler must refuse voice requests.
    let refused = core
        .handle_global(&Request::VoiceCancel {
            stream_id: "x".to_string(),
        })
        .await;
    assert!(matches!(refused, Some(Reply::Error { .. })));

    // Streaming round-trip.
    let started = core
        .handle_voice(
            &scope,
            Request::VoiceStart {
                model: None,
                language: Some("en".to_string()),
                prompt: None,
                mode: VoiceStreamMode::Auto,
            },
            Arc::clone(&sink),
        )
        .await;
    let Reply::VoiceStarted {
        stream_id, mode, ..
    } = started
    else {
        panic!("expected VoiceStarted, got {started:?}");
    };
    assert_eq!(mode, VoiceStreamMode::Streaming);

    let chunk = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 320]);
    assert!(matches!(
        core.handle_voice(
            &scope,
            Request::VoiceChunk {
                stream_id: stream_id.clone(),
                pcm_base64: chunk.clone(),
            },
            Arc::clone(&sink),
        )
        .await,
        Reply::Ok
    ));
    let finished = core
        .handle_voice(
            &scope,
            Request::VoiceFinish { stream_id },
            Arc::clone(&sink),
        )
        .await;
    assert!(matches!(
        finished,
        Reply::VoiceFinished { text, .. } if text == "hello stream"
    ));
    assert!(events.lock().unwrap().iter().any(|e| matches!(
        e,
        Event::VoiceTranscript { is_final: false, text, .. } if text == "hel"
    )));

    // Batch round-trip.
    let started = core
        .handle_voice(
            &scope,
            Request::VoiceStart {
                model: Some("deepgram/nova-3".to_string()),
                language: None,
                prompt: None,
                mode: VoiceStreamMode::Batch,
            },
            Arc::clone(&sink),
        )
        .await;
    let Reply::VoiceStarted {
        stream_id, mode, ..
    } = started
    else {
        panic!("expected batch VoiceStarted, got {started:?}");
    };
    assert_eq!(mode, VoiceStreamMode::Batch);
    assert!(matches!(
        core.handle_voice(
            &scope,
            Request::VoiceChunk {
                stream_id: stream_id.clone(),
                pcm_base64: chunk,
            },
            Arc::clone(&sink),
        )
        .await,
        Reply::Ok
    ));
    let finished = core
        .handle_voice(
            &scope,
            Request::VoiceFinish { stream_id },
            Arc::clone(&sink),
        )
        .await;
    assert!(matches!(
        finished,
        Reply::VoiceFinished { text, .. } if text == "hello batch"
    ));

    // Duplicate VoiceStart on one connection while active is rejected cleanly.
    let first = core
        .handle_voice(
            &scope,
            Request::VoiceStart {
                model: Some("deepgram/nova-3".to_string()),
                language: None,
                prompt: None,
                mode: VoiceStreamMode::Batch,
            },
            Arc::clone(&sink),
        )
        .await;
    let Reply::VoiceStarted { stream_id: s1, .. } = first else {
        panic!("expected first VoiceStarted, got {first:?}");
    };
    let second = core
        .handle_voice(
            &scope,
            Request::VoiceStart {
                model: Some("deepgram/nova-3".to_string()),
                language: None,
                prompt: None,
                mode: VoiceStreamMode::Batch,
            },
            Arc::clone(&sink),
        )
        .await;
    assert!(
        matches!(second, Reply::Error { ref message } if message.contains("already active")),
        "expected duplicate VoiceStart rejection, got {second:?}"
    );
    let _ = core
        .handle_voice(&scope, Request::VoiceCancel { stream_id: s1 }, sink)
        .await;
}

#[tokio::test]
async fn voice_enforces_zdr_always_and_pre_decode_chunk_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut registry = ProviderRegistry::empty();
    let mock = Arc::new(MockProvider::new("deepgram"));
    mock.set_models(vec![ModelInfo {
        route: ModelRoute::new("deepgram", "nova-3"),
        display_name: "Nova 3".to_string(),
        kind: ModelKind::Stt,
        supports_audio: true,
        supports_realtime_stt: false,
        ..Default::default()
    }]);
    registry.insert(mock);

    let config = Config {
        zdr: pled_harness_types::ZdrMode::Always,
        ..Config::default()
    };
    let paths = Paths::under(dir.path());
    let core = Core::new(CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths,
        providers: Arc::new(registry),
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(dir.path().join("tasks"), Default::default()),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().expect("store"),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    })
    .await;
    let scope = core.voice_scope();
    let sink: super::VoiceEventSink = Arc::new(|_| {});

    let denied = core
        .handle_voice(
            &scope,
            Request::VoiceStart {
                model: Some("deepgram/nova-3".to_string()),
                language: None,
                prompt: None,
                mode: VoiceStreamMode::Batch,
            },
            Arc::clone(&sink),
        )
        .await;
    assert!(
        matches!(&denied, Reply::Error { message } if message.contains("zdr_blocked")),
        "expected zdr_blocked error, got {denied:?}"
    );

    let oversized = "!".repeat(pled_harness_types::VOICE_CHUNK_MAX_B64_BYTES + 1);
    let reply = core
        .handle_voice(
            &scope,
            Request::VoiceChunk {
                stream_id: "s1".to_string(),
                pcm_base64: oversized,
            },
            sink,
        )
        .await;
    assert!(
        matches!(&reply, Reply::Error { message } if message.contains("base64 bytes exceeds")),
        "expected pre-decode size error, got {reply:?}"
    );
}
