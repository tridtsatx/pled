//! Integration tests for Antigravity v2 transport features (HTTP MCP, NO_PROXY,
//! `session/resume`, `-32002`, `session/fork`, LRU eviction, mid-turn `steer`,
//! `agy models`, `agy login --status`, and non-blocking `TurnInbox`).
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use pled_harness_transport::antigravity::{AntigravityConfig, AntigravityTransport};
use pled_harness_transport::{
    EvictNotice, LoopTransport, McpHttpEndpoint, McpServerSpec, SessionSpec, SystemPrompt,
    TransportError, TransportEvent, UserInput,
};
use pled_harness_types::{Effort, StopReason, StreamEvent, Usage};
use serde_json::{Value, json};

fn fake_agy_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("antigravity")
        .join("fake_agy.py")
}

fn make_transport(
    data_dir: &Path,
    log_path: &Path,
    extra_env: Vec<(String, String)>,
    configure: impl FnOnce(&mut AntigravityConfig),
) -> AntigravityTransport {
    let mut env = vec![(
        "FAKE_AGY_LOG".to_string(),
        log_path.to_string_lossy().into_owned(),
    )];
    env.extend(extra_env);
    let mut cfg = AntigravityConfig {
        command: PathBuf::from("python3"),
        args: vec![
            "-u".to_string(),
            fake_agy_script().to_string_lossy().into_owned(),
        ],
        extra_env: env,
        ..AntigravityConfig::new(data_dir)
    };
    configure(&mut cfg);
    AntigravityTransport::new(cfg)
}

fn read_log(log_path: &Path) -> Vec<Value> {
    fs::read_to_string(log_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect()
}

fn http_spec(cwd: &Path) -> SessionSpec {
    SessionSpec {
        cwd: cwd.to_path_buf(),
        model: "gemini-4-neon".to_string(),
        effort: Some(Effort::Low),
        system: SystemPrompt {
            stable: "STABLE-V2".to_string(),
            dynamic: String::new(),
        },
        mcp: McpServerSpec {
            command: PathBuf::from("/usr/bin/pled"),
            args: vec!["mcp-bridge".to_string()],
            tools: vec!["read_file".to_string()],
            http: Some(McpHttpEndpoint {
                url: "http://127.0.0.1:44444/mcp/test".to_string(),
                bearer_token: "secret-tok".to_string(),
            }),
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    }
}

#[tokio::test]
async fn http_mcp_headers_array_no_proxy_and_resume_skips_redundant_set_model() {
    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("agy.jsonl");
    let proj = tmp.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let transport = make_transport(
        &tmp.path().join("data"),
        &log_path,
        vec![
            ("FAKE_AGY_VERSION".to_string(), "1.5.28".to_string()),
            ("FAKE_AGY_MCP_HTTP".to_string(), "1".to_string()),
            ("FAKE_AGY_SUPPORT_RESUME".to_string(), "1".to_string()),
            (
                "FAKE_AGY_CURRENT_MODEL".to_string(),
                "gemini-4-neon-low".to_string(),
            ),
            ("FAKE_AGY_LOGIN_STATUS_RC".to_string(), "0".to_string()),
        ],
        |_| {},
    );

    let st = transport.status().await;
    assert_eq!(st.signed_in, Some(true));
    assert_eq!(st.login_hint, "agy login");

    let mut spec = http_spec(&proj);
    spec.resume = Some("res-123".to_string());
    let session = transport.open(spec).await.unwrap();
    session.close().await;

    let events = read_log(&log_path);
    let start = events
        .iter()
        .find(|e| e["event"] == "start")
        .expect("start event");
    let no_proxy = start["no_proxy"].as_str().unwrap_or("");
    assert!(no_proxy.contains("127.0.0.1"), "{no_proxy}");
    assert!(no_proxy.contains("localhost"), "{no_proxy}");
    assert!(no_proxy.contains("::1"), "{no_proxy}");
    assert!(start["adc_auth"].is_null());
    assert!(start["llm_gateway_url"].is_null());
    let argv: Vec<&str> = start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !argv.contains(&"--process-per-session"),
        "agy 1.5.28 with HTTP MCP should use single-process: {argv:?}"
    );

    let resume = events
        .iter()
        .find(|e| e["event"] == "recv" && e["msg"]["method"] == "session/resume")
        .expect("expected session/resume");
    assert_eq!(resume["msg"]["params"]["mcpServers"][0]["type"], "http");
    assert_eq!(
        resume["msg"]["params"]["mcpServers"][0]["headers"],
        json!([{ "name": "Authorization", "value": "Bearer secret-tok" }])
    );
    assert_eq!(
        resume["msg"]["params"]["_meta"]["antigravity"]["eagerMcpServers"],
        json!(["p"])
    );
    assert!(
        !events
            .iter()
            .any(|e| e["event"] == "recv" && e["msg"]["method"] == "session/set_model"),
        "must skip redundant session/set_model when currentModelId matches"
    );
}

#[tokio::test]
async fn resume_32002_maps_to_session_not_found_and_fork_works_or_reports_unsupported() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let log_nf = tmp.path().join("nf.jsonl");
    let nf_transport = make_transport(
        &tmp.path().join("data-nf"),
        &log_nf,
        vec![("FAKE_AGY_RESUME_NOT_FOUND".to_string(), "1".to_string())],
        |_| {},
    );
    let mut nf_spec = http_spec(&proj);
    nf_spec.mcp.http = None;
    nf_spec.resume = Some("missing-sid".to_string());
    let err = nf_transport.open(nf_spec).await.err().unwrap();
    assert!(
        matches!(err, TransportError::SessionNotFound(_)),
        "got {err:?}"
    );

    let log_fork = tmp.path().join("fork.jsonl");
    let fork_transport = make_transport(
        &tmp.path().join("data-fork"),
        &log_fork,
        vec![("FAKE_AGY_SUPPORT_FORK".to_string(), "1".to_string())],
        |_| {},
    );
    let mut fork_spec = http_spec(&proj);
    fork_spec.mcp.http = None;
    fork_spec.fork_from = Some("parent-sid".to_string());
    let child = fork_transport.open(fork_spec).await.unwrap();
    assert!(child.external_id().unwrap().starts_with("fork-"));
    child.close().await;

    let log_nofork = tmp.path().join("nofork.jsonl");
    let nofork_transport =
        make_transport(&tmp.path().join("data-nofork"), &log_nofork, vec![], |_| {});
    let mut nofork_spec = http_spec(&proj);
    nofork_spec.mcp.http = None;
    nofork_spec.fork_from = Some("parent-sid".to_string());
    let err = nofork_transport.open(nofork_spec).await.err().unwrap();
    assert!(matches!(err, TransportError::Unsupported(_)), "got {err:?}");
}

#[tokio::test]
async fn lru_eviction_notifies_observer_and_wakes_transparently() {
    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("lru.jsonl");
    let proj = tmp.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let notices: Arc<Mutex<Vec<EvictNotice>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_notices = Arc::clone(&notices);
    let transport = make_transport(
        &tmp.path().join("data"),
        &log_path,
        vec![("FAKE_AGY_SUPPORT_RESUME".to_string(), "1".to_string())],
        |cfg| {
            cfg.max_live = 2;
            cfg.evict_observer = Some(Arc::new(move |n| {
                cap_notices.lock().unwrap().push(n);
            }));
        },
    );

    let mut base = http_spec(&proj);
    base.mcp.http = None;
    let s1 = transport.open(base.clone()).await.unwrap();
    let id1 = s1.external_id().unwrap();
    let s2 = transport.open(base.clone()).await.unwrap();
    let s3 = transport.open(base).await.unwrap();

    {
        let seen = notices.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].external_id.as_deref(), Some(id1.as_str()));
        assert_eq!(seen[0].cap, 2);
    }

    // Sending on evicted s1 transparently resumes it.
    let mut stream = s1
        .send(UserInput {
            text: "wake me".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut saw_end = false;
    while let Some(item) = stream.next().await {
        if matches!(item.unwrap(), TransportEvent::TurnEnd { .. }) {
            saw_end = true;
        }
    }
    assert!(saw_end);

    s1.close().await;
    s2.close().await;
    s3.close().await;
}

#[tokio::test]
async fn mid_turn_steer_and_cli_models_and_overflow_isolation() {
    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("steer.jsonl");
    let proj = tmp.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let transport = make_transport(
        &tmp.path().join("data"),
        &log_path,
        vec![("FAKE_AGY_ENABLE_CLI_MODELS".to_string(), "1".to_string())],
        |_| {},
    );

    let models = transport.models().await.unwrap();
    assert!(models.iter().any(|m| m.id == "gemini-helium"));
    assert!(
        !read_log(&log_path).iter().any(|e| e["event"] == "start"),
        "agy models should avoid spawning ACP"
    );

    let mut spec = http_spec(&proj);
    spec.mcp.http = None;
    let session = transport.open(spec.clone()).await.unwrap();
    assert!(session.supports_mid_turn_steer());

    let mut stream = session
        .send(UserInput {
            text: "steer_hold".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let _ = stream.next().await.unwrap().unwrap(); // ExternalSessionId
    let first_chunk = stream.next().await.unwrap().unwrap();
    assert_eq!(
        first_chunk,
        TransportEvent::Stream(StreamEvent::TextDelta {
            text: "part1 ".to_string()
        })
    );
    session
        .steer(UserInput {
            text: "STEER_INJECT: now".to_string(),
            images: vec![],
        })
        .await
        .unwrap();

    let mut texts = Vec::new();
    let mut final_end = None;
    while let Some(item) = stream.next().await {
        match item.unwrap() {
            TransportEvent::Stream(StreamEvent::TextDelta { text }) => texts.push(text),
            TransportEvent::TurnEnd { stop, usage } => final_end = Some((stop, usage)),
            _ => {}
        }
    }
    assert_eq!(texts, vec!["steered-ok".to_string()]);
    assert_eq!(
        final_end,
        Some((
            StopReason::EndTurn,
            Usage {
                input_tokens: 150,
                output_tokens: 15,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }
        ))
    );

    // Overflow on session A fails only session A; session B keeps working cleanly.
    let session_b = transport.open(spec).await.unwrap();
    let mut flood = session
        .send(UserInput {
            text: "flood_updates".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    // Wait briefly so fake_agy floods all 2100 updates before we poll.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut saw_overflow = false;
    while let Some(item) = flood.next().await {
        if let Err(TransportError::Protocol(msg)) = item
            && msg.contains("overflow")
        {
            saw_overflow = true;
            break;
        }
    }
    assert!(saw_overflow, "expected TurnInbox overflow error");

    let mut ok_stream = session_b
        .send(UserInput {
            text: "still alive".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut b_done = false;
    while let Some(item) = ok_stream.next().await {
        if matches!(item.unwrap(), TransportEvent::TurnEnd { .. }) {
            b_done = true;
        }
    }
    assert!(
        b_done,
        "session B must stay unaffected by session A overflow"
    );

    session_b.close().await;
    session.close().await;
}
