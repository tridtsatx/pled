//! Integration tests for `AntigravityTransport` against the fake ACP server
//! (`tests/fixtures/antigravity/fake_agy.py`) and `/bin/sh` wrappers. No real `agy`, no network.
//!
//! These run on Unix; `tests/windows.rs` drives the same transport against `.cmd` shims.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};

use futures::StreamExt;
use pled_harness_transport::antigravity::{AntigravityConfig, AntigravityTransport};
use pled_harness_transport::{
    ANTIGRAVITY_ID, ImageInput, LoopTransport, McpServerSpec, SessionSpec, SystemPrompt,
    TransportError, TransportEvent, UserInput,
};
use pled_harness_types::{CallId, Effort, StopReason, StreamEvent, Usage};
use serde_json::Value;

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
) -> AntigravityTransport {
    let mut env = vec![(
        "FAKE_AGY_LOG".to_string(),
        log_path.to_string_lossy().into_owned(),
    )];
    env.extend(extra_env);
    AntigravityTransport::new(AntigravityConfig {
        command: PathBuf::from("python3"),
        args: vec![
            "-u".to_string(),
            fake_agy_script().to_string_lossy().into_owned(),
        ],
        extra_env: env,
        ..AntigravityConfig::new(data_dir)
    })
}

fn read_log(log_path: &Path) -> Vec<Value> {
    let text = fs::read_to_string(log_path).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect()
}

fn base_spec(cwd: &Path) -> SessionSpec {
    SessionSpec {
        cwd: cwd.to_path_buf(),
        model: "gemini-4-neon".to_string(),
        effort: Some(Effort::Low),
        system: SystemPrompt {
            stable: "STABLE-PROMPT-BODY".to_string(),
            dynamic: "DYNAMIC-APPEND".to_string(),
        },
        mcp: McpServerSpec {
            command: PathBuf::from("/usr/bin/pled"),
            args: vec![
                "mcp-bridge".to_string(),
                "--socket".to_string(),
                "/tmp/s".to_string(),
            ],
            tools: vec!["read_file".to_string()],
            http: None,
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    }
}

#[tokio::test]
async fn initialize_once_for_two_sessions_custom_agent_and_last_close_shuts_down() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    assert_eq!(transport.id(), ANTIGRAVITY_ID);

    let s1 = transport.open(base_spec(&project_dir)).await.unwrap();
    let s2 = transport.open(base_spec(&project_dir)).await.unwrap();
    assert!(s1.external_id().is_some());
    assert!(s2.external_id().is_some());
    assert_ne!(s1.external_id(), s2.external_id());

    // Nothing written into the user's project directory.
    assert!(!project_dir.join(".agents").exists());

    // Closing the first session keeps the shared process running.
    s1.close().await;
    let events_after_first_close = read_log(&log_path);
    assert!(
        !events_after_first_close
            .iter()
            .any(|e| e.get("event").and_then(Value::as_str) == Some("exit")),
        "process should stay alive while s2 is open"
    );

    // Closing the last session shuts down the shared process cleanly.
    s2.close().await;
    let events = read_log(&log_path);

    let starts: Vec<&Value> = events
        .iter()
        .filter(|e| e.get("event").and_then(Value::as_str) == Some("start"))
        .collect();
    assert_eq!(starts.len(), 1, "expected a single shared process spawn");

    let start = starts[0];
    assert_eq!(
        start.get("auto_compact").and_then(Value::as_str),
        Some("100%")
    );
    let argv: Vec<&str> = start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        argv.contains(&"--process-per-session"),
        "argv missing --process-per-session: {argv:?}"
    );
    assert!(
        argv.windows(2).any(|w| w == ["--cli_dir_name", "pled"]),
        "argv missing --cli_dir_name pled: {argv:?}"
    );
    assert!(
        argv.contains(&"--include-default-customizations=false"),
        "argv missing --include-default-customizations=false: {argv:?}"
    );
    let workspace = argv.windows(2).find(|w| w[0] == "--add-dir").unwrap()[1];
    assert_eq!(Path::new(workspace).parent(), Some(data_dir.as_path()));
    assert!(
        argv.windows(2).any(|w| w[0] == "--agent" && w[1] == "pled"),
        "argv missing --agent pled: {argv:?}"
    );

    let agent_file = start["agent_file"].as_str().unwrap();
    assert!(agent_file.contains("excludeDefaultComponents: true"));
    assert!(agent_file.contains("inheritCustomizations: false"));
    assert!(!agent_file.contains("inheritMcp:"));
    assert!(agent_file.contains("tools: []"));
    assert!(agent_file.contains("mcpServers:\n  - name: p\n    timeoutSeconds: 3600\n"));
    assert!(agent_file.contains("STABLE-PROMPT-BODY"));

    let init_count = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("initialize")
        })
        .count();
    assert_eq!(
        init_count, 1,
        "initialize must be called once across both sessions"
    );

    let new_reqs: Vec<&Value> = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/new")
        })
        .collect();
    assert_eq!(new_reqs.len(), 2);
    assert_eq!(
        new_reqs[0]["msg"]["params"]["_meta"]["antigravity"]["systemPrompt"]["append"],
        "DYNAMIC-APPEND"
    );
    assert_eq!(new_reqs[0]["msg"]["params"]["mcpServers"][0]["name"], "p");

    // Verify model+effort folding in session/set_model (`gemini-4-neon` + Low -> `gemini-4-neon-low`).
    let set_models: Vec<&str> = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/set_model")
        })
        .filter_map(|e| e["msg"]["params"]["modelId"].as_str())
        .collect();
    assert_eq!(set_models, vec!["gemini-4-neon-low", "gemini-4-neon-low"]);

    assert!(
        events
            .iter()
            .any(|e| e.get("event").and_then(Value::as_str) == Some("exit")),
        "process should exit cleanly when last session closes"
    );
}

#[tokio::test]
async fn streaming_updates_permissions_usage_seed_and_images() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let mut spec = base_spec(&project_dir);
    spec.seed = Some("Prior summary".to_string());

    let session = transport.open(spec).await.unwrap();
    let sid = session.external_id().unwrap();

    let mut stream = session
        .send(UserInput {
            text: "echo_and_deny".to_string(),
            images: vec![ImageInput {
                media_type: "image/png".to_string(),
                data_base64: "iVBORw0=".to_string(),
            }],
        })
        .await
        .unwrap();

    let mut collected = Vec::new();
    while let Some(item) = stream.next().await {
        collected.push(item.unwrap());
    }

    assert_eq!(
        collected,
        vec![
            TransportEvent::ExternalSessionId(sid.clone()),
            TransportEvent::ContextWindow(1_048_576),
            TransportEvent::Stream(StreamEvent::ReasoningDelta {
                text: "thinking step".to_string()
            }),
            TransportEvent::ContextTokens(4200),
            TransportEvent::ContextWindow(1_048_576),
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 0,
                id: CallId::new("call_p1"),
                name: "read_file".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::TextDelta {
                text: "Hello world!".to_string()
            }),
            TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: Usage {
                    // 1000 uncached + 400 cache_read + 100 cache_write = 1500
                    input_tokens: 1500,
                    output_tokens: 50,
                    reasoning_tokens: 20,
                    cache_read_tokens: 400,
                    cache_write_tokens: 100,
                },
            },
        ]
    );

    // Second turn must NOT repeat the seed.
    let mut stream2 = session
        .send(UserInput {
            text: "second turn".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    while let Some(item) = stream2.next().await {
        item.unwrap();
    }

    session.close().await;
    let events = read_log(&log_path);

    // Permission replies: `mcp_p_read_file` allowed (`allow`), `run_command` rejected (`deny`).
    let perm_replies: Vec<(&str, &str)> = events
        .iter()
        .filter(|e| e.get("event").and_then(Value::as_str) == Some("perm_reply"))
        .map(|e| {
            (
                e["tool"].as_str().unwrap(),
                e["reply"]["outcome"]["optionId"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        perm_replies,
        vec![("mcp_p_read_file", "allow"), ("run_command", "deny")]
    );

    // Prompt payloads: first has seed + image; second has no seed.
    let prompts: Vec<&Value> = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/prompt")
        })
        .collect();
    assert_eq!(prompts.len(), 2);
    let first_blocks = prompts[0]["msg"]["params"]["prompt"].as_array().unwrap();
    assert_eq!(first_blocks.len(), 2);
    assert!(
        first_blocks[0]["text"]
            .as_str()
            .unwrap()
            .contains("Prior summary")
    );
    assert_eq!(first_blocks[1]["type"], "image");
    assert_eq!(first_blocks[1]["mimeType"], "image/png");

    let second_blocks = prompts[1]["msg"]["params"]["prompt"].as_array().unwrap();
    assert_eq!(second_blocks[0]["text"], "second turn");
}

#[tokio::test]
async fn models_cached_and_folded_and_set_model_works_or_reports_unsupported() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let models = transport.models().await.unwrap();

    // #10: `models()` must shut down `agy acp` after probing when no session is open.
    let events_after_probe = read_log(&log_path);
    assert_eq!(
        events_after_probe
            .iter()
            .filter(|e| e.get("event").and_then(Value::as_str) == Some("start"))
            .count(),
        1
    );
    assert!(
        events_after_probe
            .iter()
            .any(|e| e.get("event").and_then(Value::as_str) == Some("exit")),
        "models() should shut down idle agy acp after probe"
    );

    // Second `models()` call refreshes (CatalogCache owns TTL, not the transport).
    let models_again = transport.models().await.unwrap();
    assert_eq!(models, models_again);
    assert_eq!(
        read_log(&log_path)
            .iter()
            .filter(|e| e.get("event").and_then(Value::as_str) == Some("start"))
            .count(),
        2,
        "models() must not short-circuit on a perpetual transport cache"
    );

    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "gemini-4-neon",
            "gemini-pro-orchestrator",
            "claude-opus-5-5"
        ]
    );
    assert_eq!(
        models[0].efforts,
        vec![Effort::Low, Effort::Medium, Effort::High, Effort::XHigh]
    );
    assert_eq!(models[0].default_effort, Some(Effort::High));
    assert!(models[1].efforts.is_empty());
    assert_eq!(models[1].default_effort, None);

    // Open a session and switch models via `set_model`.
    let session = transport.open(base_spec(&project_dir)).await.unwrap();
    session
        .set_model("claude-opus-5-5", Some(Effort::High))
        .await
        .unwrap();
    session
        .set_model("gemini-pro-orchestrator", Some(Effort::Low))
        .await
        .unwrap();
    session.close().await;

    let events = read_log(&log_path);
    let set_models: Vec<&str> = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/set_model")
        })
        .filter_map(|e| e["msg"]["params"]["modelId"].as_str())
        .collect();
    assert!(set_models.contains(&"claude-opus-5-5-high"));
    assert!(set_models.contains(&"gemini-pro-orchestrator"));

    // When both session/set_model and session/set_config_option are unsupported,
    // `set_model` returns TransportError::Unsupported.
    let log_path2 = tmp.path().join("agy-noset.jsonl");
    let transport2 = make_transport(
        &tmp.path().join("data2"),
        &log_path2,
        vec![
            ("FAKE_AGY_NO_SET_MODEL".to_string(), "1".to_string()),
            ("FAKE_AGY_NO_SET_CONFIG".to_string(), "1".to_string()),
        ],
    );
    let mut spec2 = base_spec(&project_dir);
    spec2.model = "gemini-4-neon".to_string();
    spec2.effort = Some(Effort::High); // matches currentModelId so open doesn't call set_model
    let session2 = transport2.open(spec2).await.unwrap();
    let err = session2
        .set_model("claude-opus-5-5", Some(Effort::Low))
        .await
        .unwrap_err();
    assert!(matches!(err, TransportError::Unsupported(_)), "got {err:?}");
    session2.close().await;
}

#[tokio::test]
async fn interrupt_sends_session_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let session = transport.open(base_spec(&project_dir)).await.unwrap();

    let mut stream = session
        .send(UserInput {
            text: "slow_cancel".to_string(),
            images: vec![],
        })
        .await
        .unwrap();

    // Wait for ExternalSessionId + first text chunk, then interrupt.
    let ev1 = stream.next().await.unwrap().unwrap();
    assert!(matches!(ev1, TransportEvent::ExternalSessionId(_)));
    let ev2 = stream.next().await.unwrap().unwrap();
    assert_eq!(
        ev2,
        TransportEvent::Stream(StreamEvent::TextDelta {
            text: "working...".to_string()
        })
    );

    session.interrupt().await.unwrap();

    let ev3 = stream.next().await.unwrap().unwrap();
    assert!(matches!(
        ev3,
        TransportEvent::TurnEnd {
            stop: StopReason::Other(ref s),
            ..
        } if s == "cancelled"
    ));

    session.close().await;

    let events = read_log(&log_path);
    assert!(events.iter().any(|e| {
        e.get("event").and_then(Value::as_str) == Some("recv")
            && e["msg"].get("method").and_then(Value::as_str) == Some("session/cancel")
    }));
}

#[tokio::test]
async fn respawn_and_session_load_after_fake_dies() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let session = transport.open(base_spec(&project_dir)).await.unwrap();
    let original_sid = session.external_id().unwrap();

    // Trigger a crash inside the fake agy process during a turn.
    let mut crash_stream = session
        .send(UserInput {
            text: "crash_now".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut saw_exited = false;
    while let Some(item) = crash_stream.next().await {
        if let Err(TransportError::Exited { stderr_tail, .. }) = item {
            assert!(
                stderr_tail.contains("fatal fake_agy crash"),
                "unexpected stderr_tail: {stderr_tail:?}"
            );
            saw_exited = true;
        }
    }
    assert!(saw_exited, "expected TransportError::Exited on crash");

    // Next send on the same session respawns the process and calls session/load
    // with the original session id.
    let mut recovered = session
        .send(UserInput {
            text: "after crash".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut texts = Vec::new();
    let mut saw_end = false;
    while let Some(item) = recovered.next().await {
        match item.unwrap() {
            TransportEvent::Stream(StreamEvent::TextDelta { text }) => texts.push(text),
            TransportEvent::TurnEnd { stop, .. } => {
                assert_eq!(stop, StopReason::EndTurn);
                saw_end = true;
            }
            _ => {}
        }
    }
    assert!(saw_end);
    // Historical replay emitted during session/load must NOT leak into the turn.
    assert_eq!(texts, vec![format!("reply:{original_sid}")]);

    session.close().await;

    let events = read_log(&log_path);
    let pids: Vec<i64> = events
        .iter()
        .filter(|e| e.get("event").and_then(Value::as_str) == Some("start"))
        .filter_map(|e| e["pid"].as_i64())
        .collect();
    assert_eq!(pids.len(), 2, "expected respawn after crash");
    assert_ne!(pids[0], pids[1]);

    let load_reqs: Vec<&Value> = events
        .iter()
        .filter(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/load")
        })
        .collect();
    assert_eq!(load_reqs.len(), 1);
    assert_eq!(
        load_reqs[0]["msg"]["params"]["sessionId"].as_str(),
        Some(original_sid.as_str())
    );
}

#[tokio::test]
async fn status_reports_version_and_login_hint_or_not_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let wrapper = tmp.path().join("fake-agy");
    let script = fake_agy_script();
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec python3 -u \"{}\" \"$@\"\n",
            script.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let transport = AntigravityTransport::new(AntigravityConfig {
        command: wrapper,
        args: vec![],
        extra_env: vec![],
        ..AntigravityConfig::new(tmp.path().join("data"))
    });
    let st = transport.status().await;
    assert!(st.installed);
    assert_eq!(st.version.as_deref(), Some("1.5.24"));
    assert_eq!(st.signed_in, None);
    assert_eq!(st.login_hint, "agy login");

    let missing = AntigravityTransport::new(AntigravityConfig {
        command: tmp.path().join("does-not-exist-agy"),
        args: vec!["acp".to_string()],
        extra_env: vec![],
        ..AntigravityConfig::new(tmp.path().join("data-missing"))
    });
    let st_missing = missing.status().await;
    assert!(!st_missing.installed);
    assert_eq!(st_missing.version, None);
    assert_eq!(st_missing.login_hint, "agy login");
}

#[tokio::test]
async fn resume_uses_session_load_without_seed_and_stable_change_restarts_when_idle() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);

    // `models()` starts the process with empty stable prompt while 0 sessions are open.
    let _ = transport.models().await.unwrap();

    // Opening a resumed session with a non-empty stable prompt while idle rewrites
    // `pled.md` and restarts the shared process; `seed` is ignored when resuming.
    let mut spec = base_spec(&project_dir);
    spec.resume = Some("resumed-42".to_string());
    spec.seed = Some("MUST-NOT-BE-SENT".to_string());
    spec.system.stable = "UPDATED-STABLE-PROMPT".to_string();

    let session = transport.open(spec).await.unwrap();
    assert_eq!(session.external_id().as_deref(), Some("resumed-42"));

    let mut stream = session
        .send(UserInput {
            text: "hello after resume".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    while let Some(ev) = stream.next().await {
        ev.unwrap();
    }
    session.close().await;

    let events = read_log(&log_path);
    let starts: Vec<&Value> = events
        .iter()
        .filter(|e| e.get("event").and_then(Value::as_str) == Some("start"))
        .collect();
    assert_eq!(
        starts.len(),
        2,
        "expected idle restart on stable prompt change"
    );
    assert!(
        starts[1]["agent_file"]
            .as_str()
            .unwrap()
            .contains("UPDATED-STABLE-PROMPT")
    );

    let load_req = events
        .iter()
        .find(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/load")
        })
        .expect("expected session/load");
    assert_eq!(load_req["msg"]["params"]["sessionId"], "resumed-42");

    let prompt_req = events
        .iter()
        .find(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/prompt")
        })
        .expect("expected session/prompt");
    assert_eq!(
        prompt_req["msg"]["params"]["prompt"][0]["text"],
        "hello after resume"
    );
}

#[tokio::test]
async fn dropped_cancelled_turn_unregisters_prompt_and_ignores_late_response() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let session = transport.open(base_spec(&project_dir)).await.unwrap();

    // 1. Silent cancel: agy never answers the cancelled session/prompt.
    let mut s1 = session
        .send(UserInput {
            text: "silent_cancel".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let _ = s1.next().await.unwrap().unwrap(); // ExternalSessionId
    let _ = s1.next().await.unwrap().unwrap(); // working-silent...
    session.interrupt().await.unwrap();
    drop(s1);

    // Next prompt must work immediately despite the unanswered cancelled prompt.
    let mut s2 = session
        .send(UserInput {
            text: "normal after silent".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut saw_end = false;
    while let Some(ev) = s2.next().await {
        if matches!(ev.unwrap(), TransportEvent::TurnEnd { .. }) {
            saw_end = true;
        }
    }
    assert!(saw_end);

    // 2. Late cancel: cancelled prompt's response arrives while next prompt is active.
    let mut s3 = session
        .send(UserInput {
            text: "late_cancel".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let _ = s3.next().await.unwrap().unwrap(); // ExternalSessionId
    let _ = s3.next().await.unwrap().unwrap(); // working-late...
    session.interrupt().await.unwrap();
    drop(s3);

    let mut s4 = session
        .send(UserInput {
            text: "after_late_cancel".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut texts = Vec::new();
    let mut stop = None;
    while let Some(ev) = s4.next().await {
        match ev.unwrap() {
            TransportEvent::Stream(StreamEvent::TextDelta { text }) => texts.push(text),
            TransportEvent::TurnEnd { stop: s, .. } => stop = Some(s),
            _ => {}
        }
    }
    assert_eq!(texts, vec!["fresh-ok".to_string()]);
    assert_eq!(stop, Some(StopReason::EndTurn));

    session.close().await;
}

#[tokio::test]
async fn parallel_tool_calls_emit_args_deltas_without_tool_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(&data_dir, &log_path, vec![]);
    let session = transport.open(base_spec(&project_dir)).await.unwrap();
    let sid = session.external_id().unwrap();

    let mut stream = session
        .send(UserInput {
            text: "parallel_tools".to_string(),
            images: vec![],
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Some(ev) = stream.next().await {
        events.push(ev.unwrap());
    }

    assert_eq!(
        events,
        vec![
            TransportEvent::ExternalSessionId(sid),
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 0,
                id: CallId::new("call_a"),
                name: "read_file".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 0,
                delta: r#"{"path":"a.rs"}"#.to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 1,
                id: CallId::new("call_b"),
                name: "read_file".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 1,
                delta: r#"{"path":"b.rs"}"#.to_string(),
            }),
            TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: Usage::default(),
            },
        ]
    );

    session.close().await;
}

#[tokio::test]
async fn open_failure_and_cancellation_close_remote_session_and_shutdown_if_idle() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    // 1. Model apply failure during open() closes the remote session and shuts down agy.
    let log_fail = tmp.path().join("agy-fail.jsonl");
    let transport_fail = make_transport(
        &tmp.path().join("data-fail"),
        &log_fail,
        vec![
            ("FAKE_AGY_NO_SET_MODEL".to_string(), "1".to_string()),
            ("FAKE_AGY_NO_SET_CONFIG".to_string(), "1".to_string()),
        ],
    );
    let err = transport_fail
        .open(base_spec(&project_dir))
        .await
        .err()
        .expect("open should fail when model apply is unsupported");
    assert!(matches!(err, TransportError::Unsupported(_)));

    let events = read_log(&log_fail);
    assert!(
        events.iter().any(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/close")
        }),
        "failed open() must close the created remote session"
    );
    assert!(
        events
            .iter()
            .any(|e| e.get("event").and_then(Value::as_str) == Some("exit")),
        "failed open() with no other open sessions must shut down agy"
    );

    // 2. Cancelled open() after session/new closes the remote session and shuts down agy.
    let log_cancel = tmp.path().join("agy-cancel.jsonl");
    let transport_cancel = make_transport(
        &tmp.path().join("data-cancel"),
        &log_cancel,
        vec![("FAKE_AGY_SLOW_SET_MODEL".to_string(), "1".to_string())],
    );
    let timed_out = tokio::time::timeout(
        std::time::Duration::from_millis(250),
        transport_cancel.open(base_spec(&project_dir)),
    )
    .await;
    assert!(
        timed_out.is_err(),
        "expected open() to time out mid set_model"
    );

    // Wait briefly for the guard's spawned cleanup task to send session/close + exit.
    let mut closed = false;
    let mut exited = false;
    for _ in 0..40 {
        let evs = read_log(&log_cancel);
        closed = evs.iter().any(|e| {
            e.get("event").and_then(Value::as_str) == Some("recv")
                && e["msg"].get("method").and_then(Value::as_str) == Some("session/close")
        });
        exited = evs
            .iter()
            .any(|e| e.get("event").and_then(Value::as_str) == Some("exit"));
        if closed && exited {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(closed, "cancelled open() should close remote session");
    assert!(exited, "cancelled open() should shut down idle agy");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn shutdown_kills_agy_process_group_including_grandchildren() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy-pg.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = make_transport(
        &data_dir,
        &log_path,
        vec![
            ("FAKE_AGY_SPAWN_GRANDCHILD".to_string(), "1".to_string()),
            ("FAKE_AGY_IGNORE_EOF".to_string(), "1".to_string()),
        ],
    );
    let session = transport.open(base_spec(&project_dir)).await.unwrap();

    let events = read_log(&log_path);
    let gc_pid = events
        .iter()
        .find(|e| e.get("event").and_then(Value::as_str) == Some("start"))
        .and_then(|e| e["grandchild_pid"].as_u64())
        .expect("grandchild_pid logged");

    // Closing the last session triggers shutdown -> EOF ignored -> process-group kill.
    session.close().await;

    let proc_path = PathBuf::from(format!("/proc/{gc_pid}"));
    let mut gone = false;
    for _ in 0..40 {
        if !proc_path.exists() {
            gone = true;
            break;
        }
        if let Ok(stat) = fs::read_to_string(proc_path.join("stat"))
            && stat.contains(") Z ")
        {
            gone = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(
        gone,
        "grandchild process {gc_pid} survived agy process-group shutdown"
    );
}

#[tokio::test]
async fn explicit_process_and_customization_flags_in_config_are_not_duplicated() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy-explicit-flags.jsonl");
    let project_dir = tmp.path().join("proj");
    fs::create_dir_all(&project_dir).unwrap();

    let transport = AntigravityTransport::new(AntigravityConfig {
        command: PathBuf::from("python3"),
        args: vec![
            "-u".to_string(),
            fake_agy_script().to_string_lossy().into_owned(),
            "--process-per-session=false".to_string(),
            "--include-default-customizations=true".to_string(),
        ],
        extra_env: vec![(
            "FAKE_AGY_LOG".to_string(),
            log_path.to_string_lossy().into_owned(),
        )],
        ..AntigravityConfig::new(data_dir)
    });

    let session = transport.open(base_spec(&project_dir)).await.unwrap();
    session.close().await;

    let events = read_log(&log_path);
    let start = events
        .iter()
        .find(|e| e.get("event").and_then(Value::as_str) == Some("start"))
        .expect("start event logged");
    let argv: Vec<&str> = start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();

    assert_eq!(
        argv.iter()
            .filter(|a| **a == "--process-per-session" || a.starts_with("--process-per-session="))
            .copied()
            .collect::<Vec<_>>(),
        vec!["--process-per-session=false"]
    );
    assert_eq!(
        argv.iter()
            .filter(|a| **a == "--include-default-customizations"
                || a.starts_with("--include-default-customizations="))
            .copied()
            .collect::<Vec<_>>(),
        vec!["--include-default-customizations=true"]
    );
}

#[tokio::test]
async fn fetch_rate_limits_runs_usage_json_and_parses_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let log_path = tmp.path().join("agy-usage.jsonl");
    let transport = make_transport(&data_dir, &log_path, Vec::new());

    let windows = transport
        .fetch_rate_limits()
        .await
        .unwrap()
        .expect("usage windows returned");
    assert_eq!(windows.len(), 4);
    assert_eq!(windows[0].id, "five_hour_gemini");
    assert!((windows[0].utilization - 0.31).abs() < 1e-6);
    assert_eq!(windows[1].id, "seven_day_gemini");
    assert_eq!(windows[2].id, "five_hour_claude/gpt");
    assert_eq!(windows[2].utilization, 0.0);
    assert_eq!(windows[2].resets_at, None);
    assert_eq!(windows[3].id, "seven_day_claude/gpt");
}
