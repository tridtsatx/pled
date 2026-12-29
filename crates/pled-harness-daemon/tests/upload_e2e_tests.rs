#![cfg(unix)]

//! End-to-end tests for chunked multi-photo upload (`ImageSource::Upload`) and
//! outbound NDJSON frame guards against a real running daemon over a Unix socket.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use image::{ImageFormat, Rgb, RgbImage};
use pled_harness_client::{Client, ClientEvent, ClientOptions};
use pled_harness_core::{Core, CoreDeps};
use pled_harness_daemon::{DaemonOptions, run};
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace};
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_tools::builtin_tools;
use pled_harness_types::protocol::{Attach, Event, Reply, Request};
use pled_harness_types::{
    Config, ContentBlock, ExecConfig, ImageSource, ModelRoute, TranscriptKind, WebConfig,
};

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Synthesizes a valid incompressible RGB PNG (`~1.47 MiB` at `700x700`).
fn noise_png(seed: u64, side: u32) -> Vec<u8> {
    let mut state = seed;
    let mut img = RgbImage::new(side, side);
    for pixel in img.pixels_mut() {
        let word = splitmix64(&mut state);
        *pixel = Rgb([word as u8, (word >> 8) as u8, (word >> 16) as u8]);
    }
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("encode noise png");
    out
}

async fn start_daemon(
    tmp: &tempfile::TempDir,
    mock: Arc<MockProvider>,
) -> (
    pled_harness_config::Paths,
    std::path::PathBuf,
    pled_harness_store::Store,
    tokio::task::JoinHandle<Result<(), pled_harness_daemon::DaemonError>>,
) {
    let paths = pled_harness_config::Paths::under(tmp.path());
    paths.ensure_dirs().unwrap();
    pled_harness_image::store::init(paths.images_dir());
    let socket = tmp.path().join("daemon.sock");
    let config = Arc::new(Config::default());
    let store = pled_harness_daemon::wiring::shared_store(&paths.db_file()).unwrap();
    let store_handle = store.clone();
    let tasks = TaskManager::new(tmp.path().to_path_buf(), ExecConfig::default());
    let mcp = McpPool::new(BTreeMap::new(), None, None);
    let marketplace = Arc::new(Marketplace::new(
        Arc::new(HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        paths.cache_dir.join("plugins"),
        pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
    ));

    let mut providers = ProviderRegistry::offline();
    providers.insert(mock);
    providers.set_default_route(Some(ModelRoute::new("mock", "mock-model")));

    let deps = CoreDeps {
        marketplace,
        config: Arc::clone(&config),
        paths: paths.clone(),
        providers: Arc::new(providers),
        tools: builtin_tools(&WebConfig::default()),
        tasks,
        mcp,
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store,
        app_version: "0.1.0".to_string(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    let core = Core::new(deps).await;
    let pid_file = paths.pid_file();
    let task = tokio::spawn(run(
        DaemonOptions {
            paths: paths.clone(),
            config,
            socket: socket.clone(),
            app_version: "0.1.0".to_string(),
        },
        core,
    ));
    for _ in 0..100 {
        if pid_file.exists() {
            return (paths, socket, store_handle, task);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("daemon did not bind {}", socket.display());
}

async fn connect_client(
    paths: &pled_harness_config::Paths,
    socket: &std::path::Path,
) -> (Client, pled_harness_client::EventReceiver) {
    let mut opts = ClientOptions::new(paths.clone(), "0.1.0");
    opts.socket = Some(socket.to_path_buf());
    opts.spawn_daemon = false;
    opts.replace_outdated_daemon = false;
    opts.request_timeout = Duration::from_secs(30);
    Client::connect(opts).await.expect("connect to test daemon")
}

async fn wait_for_turn_end(events: &mut pled_harness_client::EventReceiver) -> (String, usize) {
    let mut assistant_text = String::new();
    let mut image_seqs = std::collections::HashMap::<u64, usize>::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(ev) = events.recv().await {
            if let ClientEvent::Event { event, .. } = ev {
                match event {
                    Event::ItemAdded(item) | Event::ItemUpdated(item) => match item.kind {
                        TranscriptKind::Assistant { text, .. } => {
                            if !text.is_empty() {
                                assistant_text = text;
                            }
                        }
                        TranscriptKind::Images { images } => {
                            image_seqs.insert(item.seq, images.len());
                        }
                        _ => {}
                    },
                    Event::TextDelta { text, .. } => assistant_text.push_str(&text),
                    Event::TurnEnded { .. } => return,
                    _ => {}
                }
            }
        }
        panic!("event stream closed before TurnEnded");
    })
    .await
    .expect("timed out waiting for TurnEnded");
    (assistant_text, image_seqs.values().sum())
}

#[tokio::test]
async fn multi_photo_chunked_upload_roundtrip_over_real_daemon() {
    let tmp = tempfile::tempdir().unwrap();
    let mock = Arc::new(MockProvider::new("mock"));
    mock.push(MockResponse::Text("received all photos".to_string()));
    mock.push(MockResponse::Text("still alive".to_string()));

    let (paths, socket, store, daemon_task) = start_daemon(&tmp, Arc::clone(&mock)).await;
    let (client, mut events) = connect_client(&paths, &socket).await;

    let snap = client
        .attach(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("attach new session");
    let session_id = snap.meta.id;
    let main_agent = snap.agents[0].id.clone();

    // Give the session a title so auto-naming does not consume MockProvider replies.
    let renamed = client
        .request(Request::RenameSession {
            session: session_id.clone(),
            name: Some("e2e upload test".to_string()),
        })
        .await
        .expect("rename session");
    assert!(matches!(renamed, Reply::SessionRenamed { .. }));

    // 8 valid incompressible PNGs totaling > 11 MiB raw (> 15 MiB base64).
    let mut images = Vec::with_capacity(8);
    let mut total_bytes = 0usize;
    for idx in 0..8u64 {
        let png = noise_png(0x5050_0000 + idx, 700);
        total_bytes += png.len();
        let name = format!("photo_{idx}.png");
        let uploaded = client
            .upload_bytes(&name, &png)
            .await
            .expect("chunked upload succeeds");
        images.push(ImageSource::Upload {
            hash: uploaded.hash,
            mime: "image/png".to_string(),
            name,
        });
    }
    assert!(
        total_bytes > 10 * 1024 * 1024,
        "expected >10 MiB total PNG bytes, got {total_bytes}"
    );

    let reply = client
        .request(Request::UserMessage {
            text: "inspect all 8 screenshots".to_string(),
            images,
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        })
        .await
        .expect("UserMessage with Upload refs succeeds");
    assert!(matches!(reply, Reply::Ok));

    let (assistant_text, image_refs) = wait_for_turn_end(&mut events).await;
    assert_eq!(image_refs, 8, "expected 8 stored image transcript refs");
    assert!(
        assistant_text.contains("received all photos"),
        "unexpected assistant text: {assistant_text:?}"
    );

    // Confirm prepared ImageSource::Stored entries persisted in the session history
    // and every stored hash exists on disk in the temp image store.
    let rows = store
        .load_messages(&session_id, &main_agent)
        .await
        .expect("load session messages");
    let image_store = pled_harness_image::store::global().expect("image store initialized");
    let mut stored_hashes = Vec::new();
    for row in rows {
        for block in row.message.content {
            if let ContentBlock::Image {
                source: ImageSource::Stored { hash, .. },
            } = block
            {
                let path = image_store
                    .path_of(&hash)
                    .expect("stored hash path should exist");
                assert!(path.exists(), "missing stored image at {}", path.display());
                stored_hashes.push(hash);
            }
        }
    }
    assert_eq!(
        stored_hashes.len(),
        8,
        "expected 8 ImageSource::Stored blocks"
    );

    // Second ordinary turn proves the daemon connection stayed clean and alive.
    let reply2 = client
        .request(Request::UserMessage {
            text: "ping".to_string(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        })
        .await
        .expect("follow-up message succeeds");
    assert!(matches!(reply2, Reply::Ok));
    let (assistant_text2, _) = wait_for_turn_end(&mut events).await;
    assert!(
        assistant_text2.contains("still alive"),
        "unexpected follow-up text: {assistant_text2:?}"
    );

    drop(events);
    drop(client);
    daemon_task.abort();
}

#[tokio::test]
async fn oversized_raw_frame_rejected_without_breaking_daemon_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let mock = Arc::new(MockProvider::new("mock"));
    mock.push(MockResponse::Text("connection intact".to_string()));

    let (paths, socket, _core, daemon_task) = start_daemon(&tmp, mock).await;
    let (client, mut events) = connect_client(&paths, &socket).await;

    client
        .attach(Attach::New {
            cwd: tmp.path().to_path_buf(),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        })
        .await
        .expect("attach new session");

    // Oversized inline bytes exceed the 8 MiB client NDJSON guard.
    let huge = vec![b'A'; 9 * 1024 * 1024];
    let err = client
        .request(Request::UserMessage {
            text: "too big inline".to_string(),
            images: vec![ImageSource::Bytes {
                mime: "image/png".to_string(),
                data: huge,
            }],
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        })
        .await
        .expect_err("oversized inline frame must be rejected locally");
    assert!(
        err.to_string().contains("limit") || err.to_string().contains("large"),
        "unexpected oversized error: {err}"
    );

    // Same connection immediately accepts a normal message without reconnect.
    let reply = client
        .request(Request::UserMessage {
            text: "after reject".to_string(),
            images: Vec::new(),
            message_id: None,
            attachments: Vec::new(),
            files: Vec::new(),
        })
        .await
        .expect("connection stays healthy after rejected frame");
    assert!(matches!(reply, Reply::Ok));

    let (assistant_text, _) = wait_for_turn_end(&mut events).await;
    assert!(
        assistant_text.contains("connection intact"),
        "unexpected assistant text: {assistant_text:?}"
    );

    drop(events);
    drop(client);
    daemon_task.abort();
}
