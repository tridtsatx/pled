//! Integration tests for `ClaudeTransport` using the fake Python CLI
//! (`tests/fixtures/claude/fake_claude.py`). No real `claude`, no network.
//!
//! The fake is a shebang script, so these run on Unix; `tests/windows.rs` drives the same
//! transport against `.cmd` shims.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use pled_harness_transport::claude::{ClaudeConfig, ClaudeTransport};
use pled_harness_transport::{
    CLAUDE_ID, EvictNotice, ImageInput, LoopTransport, McpServerSpec, RateWindow, SessionSpec,
    SystemPrompt, TransportError, TransportEvent, UserInput,
};
use pled_harness_types::{CallId, Effort, StopReason, StreamEvent, Usage};
use serde_json::Value;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude")
}

fn fake_claude_path() -> PathBuf {
    fixtures_dir().join("fake_claude.py")
}

fn base_spec(cwd: &Path) -> SessionSpec {
    SessionSpec {
        cwd: cwd.to_path_buf(),
        model: "claude-haiku-5-5".to_string(),
        effort: Some(Effort::High),
        system: SystemPrompt {
            stable: "Stable system prompt.".to_string(),
            dynamic: "Dynamic session context.".to_string(),
        },
        mcp: McpServerSpec {
            command: PathBuf::from("/usr/bin/pled"),
            args: vec![
                "mcp-bridge".to_string(),
                "--socket".to_string(),
                "/tmp/test.sock".to_string(),
            ],
            tools: vec!["echo_x".to_string(), "read_file".to_string()],
            http: None,
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    }
}

fn read_jsonl(path: &Path) -> Vec<Value> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid jsonl line"))
        .collect()
}

fn collect_flag_value(argv: &[Value], flag: &str) -> Option<String> {
    argv.windows(2)
        .find(|w| w[0].as_str() == Some(flag))
        .and_then(|w| w[1].as_str())
        .map(ToString::to_string)
}

#[tokio::test]
async fn status_installed_signed_in_signed_out_and_missing() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // Signed in
    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt1"),
            extra_env: vec![
                ("FAKE_CLAUDE_VERSION".into(), "2.1.326 (Claude Code)".into()),
                (
                    "FAKE_CLAUDE_AUTH_JSON".into(),
                    r#"{"loggedIn":true,"authMethod":"claude.ai"}"#.into(),
                ),
                ("FAKE_CLAUDE_AUTH_RC".into(), "0".into()),
            ],
        },
        None,
    );
    assert_eq!(transport.id(), CLAUDE_ID);
    let st = transport.status().await;
    assert!(st.installed);
    assert_eq!(st.version.as_deref(), Some("2.1.326"));
    assert_eq!(st.signed_in, Some(true));
    assert_eq!(st.detail, "Claude Code 2.1.326 · claude.ai");
    assert_eq!(st.login_hint, "claude auth login");

    // Signed out
    let signed_out = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt2"),
            extra_env: vec![
                (
                    "FAKE_CLAUDE_AUTH_JSON".into(),
                    r#"{"loggedIn":false,"authMethod":"none"}"#.into(),
                ),
                ("FAKE_CLAUDE_AUTH_RC".into(), "1".into()),
            ],
        },
        None,
    );
    let st2 = signed_out.status().await;
    assert!(st2.installed);
    assert_eq!(st2.signed_in, Some(false));
    assert_eq!(st2.detail, "Claude Code 2.1.326 · not signed in");

    // Missing binary
    let missing = ClaudeTransport::new(
        ClaudeConfig {
            command: tmp.path().join("definitely-not-installed-claude"),
            max_live: 2,
            runtime_dir: tmp.path().join("rt3"),
            extra_env: Vec::new(),
        },
        None,
    );
    let st3 = missing.status().await;
    assert!(!st3.installed);
    assert_eq!(st3.version, None);
    assert_eq!(st3.login_hint, "claude auth login");
}

#[tokio::test]
async fn flags_env_allowed_tools_resume_and_runtime_dir_cleanup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let runtime_dir = tmp.path().join("runtime");
    let launch_log = tmp.path().join("launch.jsonl");
    let stdin_log = tmp.path().join("stdin.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: runtime_dir.clone(),
            extra_env: vec![
                (
                    "FAKE_CLAUDE_LAUNCH_LOG".into(),
                    launch_log.display().to_string(),
                ),
                (
                    "FAKE_CLAUDE_STDIN_LOG".into(),
                    stdin_log.display().to_string(),
                ),
                ("CUSTOM_TEST_ENV".into(), "hello".into()),
            ],
        },
        None,
    );

    let mut spec = base_spec(tmp.path());
    spec.resume = Some("sess-resume-99".to_string());
    let session = transport.open(spec).await.expect("open");

    // Lazy spawn: nothing launched before first send.
    assert!(!launch_log.exists());
    assert_eq!(session.external_id().as_deref(), Some("sess-resume-99"));

    let mut stream = session
        .send(UserInput {
            text: "ping".to_string(),
            images: vec![ImageInput {
                media_type: "image/png".to_string(),
                data_base64: "iVBORw0K".to_string(),
            }],
        })
        .await
        .expect("send");
    while let Some(ev) = stream.next().await {
        ev.expect("event ok");
    }

    // Verify 0700 permissions on runtime_dir.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&runtime_dir)
            .expect("runtime_dir exists")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    let launches = read_jsonl(&launch_log);
    assert_eq!(launches.len(), 1);
    let argv = launches[0]["argv"].as_array().expect("argv");
    let argv_strs: Vec<&str> = argv.iter().filter_map(Value::as_str).collect();

    assert!(argv_strs.contains(&"-p"));
    assert!(!argv_strs.contains(&"--bare"));
    assert_eq!(
        collect_flag_value(argv, "--input-format").as_deref(),
        Some("stream-json")
    );
    assert_eq!(
        collect_flag_value(argv, "--output-format").as_deref(),
        Some("stream-json")
    );
    assert!(argv_strs.contains(&"--verbose"));
    assert!(argv_strs.contains(&"--include-partial-messages"));
    assert_eq!(
        collect_flag_value(argv, "--model").as_deref(),
        Some("claude-haiku-5-5")
    );
    assert_eq!(
        collect_flag_value(argv, "--effort").as_deref(),
        Some("high")
    );
    assert_eq!(collect_flag_value(argv, "--tools").as_deref(), Some(""));
    assert!(argv_strs.contains(&"--strict-mcp-config"));
    assert_eq!(
        collect_flag_value(argv, "--allowedTools").as_deref(),
        Some("mcp__p__echo_x,mcp__p__read_file")
    );
    assert_eq!(
        collect_flag_value(argv, "--setting-sources").as_deref(),
        Some("")
    );
    assert!(argv_strs.contains(&"--disable-slash-commands"));
    assert_eq!(
        collect_flag_value(argv, "--resume").as_deref(),
        Some("sess-resume-99")
    );

    // Verify system prompt and MCP config files recorded by fake CLI.
    assert_eq!(
        launches[0]["system_prompt"].as_str(),
        Some("Stable system prompt.\n\nDynamic session context.")
    );
    assert_eq!(
        launches[0]["mcp_config"]["mcpServers"]["p"]["type"],
        "stdio"
    );
    assert_eq!(
        launches[0]["mcp_config"]["mcpServers"]["p"]["command"],
        "/usr/bin/pled"
    );
    assert_eq!(
        launches[0]["mcp_config"]["mcpServers"]["p"]["args"],
        serde_json::json!(["mcp-bridge", "--socket", "/tmp/test.sock"])
    );

    // Verify required env vars.
    let env = &launches[0]["env"];
    assert_eq!(env["DISABLE_AUTO_COMPACT"], "1");
    assert_eq!(env["CLAUDE_CODE_DISABLE_CLAUDE_MDS"], "1");
    assert_eq!(env["CLAUDE_CODE_DISABLE_AUTO_MEMORY"], "1");
    assert_eq!(env["CLAUDE_CODE_DISABLE_ATTACHMENTS"], "1");
    assert_eq!(env["CLAUDE_CODE_DISABLE_TERMINAL_TITLE"], "1");
    assert_eq!(env["ENABLE_TOOL_SEARCH"], "false");
    assert_eq!(env["CUSTOM_TEST_ENV"], "hello");

    // Verify image block sent on stdin.
    let stdin_msgs = read_jsonl(&stdin_log);
    assert_eq!(stdin_msgs.len(), 1);
    let content = stdin_msgs[0]["message"]["content"]
        .as_array()
        .expect("content");
    assert_eq!(content[0]["text"], "ping");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["source"]["media_type"], "image/png");
    assert_eq!(content[1]["source"]["data"], "iVBORw0K");

    // Verify close() removes per-session files.
    let prompt_file = PathBuf::from(
        collect_flag_value(argv, "--system-prompt-file").expect("system-prompt-file"),
    );
    let mcp_file = PathBuf::from(collect_flag_value(argv, "--mcp-config").expect("mcp-config"));
    assert!(prompt_file.exists());
    assert!(mcp_file.exists());

    session.close().await;
    assert!(!prompt_file.exists());
    assert!(!mcp_file.exists());
}

#[tokio::test]
async fn event_mapping_streams_thinking_tool_prefix_stripped_text_rate_limit_and_usage() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let fixture = fixtures_dir().join("turn_tool_and_text.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![
                ("FAKE_CLAUDE_SCENARIO".into(), "fixture".into()),
                ("FAKE_CLAUDE_FIXTURE".into(), fixture.display().to_string()),
            ],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "Call echo_x".to_string(),
            images: Vec::new(),
        })
        .await
        .expect("send");

    let mut events = Vec::new();
    while let Some(item) = stream.next().await {
        events.push(item.expect("ok event"));
    }

    assert_eq!(session.external_id().as_deref(), Some("sess-live-001"));
    assert_eq!(
        events,
        vec![
            TransportEvent::ExternalSessionId("sess-live-001".to_string()),
            TransportEvent::Stream(StreamEvent::MessageStart {
                model: Some("claude-haiku-5-5".to_string()),
            }),
            TransportEvent::Stream(StreamEvent::ReasoningDelta {
                text: "Let me call echo_x.".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ReasoningSignature {
                signature: "SIG_ABC123".to_string(),
                kind: None,
            }),
            TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 1,
                id: CallId::new("toolu_01JyL3"),
                name: "echo_x".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 1,
                delta: "{\"text\":".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
                index: 1,
                delta: " \"hi\"}".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::Usage(Usage {
                // Request 1 context: 2 raw + 1092 cache_read + 0 cache_write = 1094
                input_tokens: 1094,
                output_tokens: 129,
                reasoning_tokens: 0,
                cache_read_tokens: 1092,
                cache_write_tokens: 0,
            })),
            TransportEvent::Stream(StreamEvent::MessageEnd {
                stop: StopReason::ToolUse,
            }),
            TransportEvent::RateLimit(vec![
                RateWindow {
                    id: "five_hour".to_string(),
                    utilization: 0.07,
                    resets_at: Some(1_796_701_200),
                },
                RateWindow {
                    id: "seven_day".to_string(),
                    utilization: 0.18,
                    resets_at: Some(1_797_249_600),
                },
            ]),
            TransportEvent::Stream(StreamEvent::MessageStart {
                model: Some("claude-haiku-5-5".to_string()),
            }),
            TransportEvent::Stream(StreamEvent::TextDelta {
                text: "Echo result: ".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::TextDelta {
                text: "`X:hi`".to_string(),
            }),
            TransportEvent::Stream(StreamEvent::Usage(Usage {
                // Request 2 context: 2 raw + 1092 cache_read + 185 cache_write = 1279
                input_tokens: 1279,
                output_tokens: 33,
                reasoning_tokens: 0,
                cache_read_tokens: 1092,
                cache_write_tokens: 185,
            })),
            TransportEvent::Stream(StreamEvent::MessageEnd {
                stop: StopReason::EndTurn,
            }),
            TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: Usage {
                    // 4 raw + 2184 cache_read + 185 cache_write = 2373
                    input_tokens: 2373,
                    output_tokens: 162,
                    reasoning_tokens: 73,
                    cache_read_tokens: 2184,
                    cache_write_tokens: 185,
                },
            },
        ]
    );

    // Second turn on the same process must NOT emit ExternalSessionId again.
    let mut stream2 = session
        .send(UserInput {
            text: "second turn".to_string(),
            images: Vec::new(),
        })
        .await
        .expect("send 2");
    let mut events2 = Vec::new();
    while let Some(item) = stream2.next().await {
        events2.push(item.expect("ok event 2"));
    }
    assert!(
        !events2
            .iter()
            .any(|e| matches!(e, TransportEvent::ExternalSessionId(_)))
    );

    session.close().await;
}

#[tokio::test]
async fn error_result_maps_to_remote_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let fixture = fixtures_dir().join("turn_error_result.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![
                ("FAKE_CLAUDE_SCENARIO".into(), "fixture".into()),
                ("FAKE_CLAUDE_FIXTURE".into(), fixture.display().to_string()),
            ],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "trigger error".to_string(),
            images: Vec::new(),
        })
        .await
        .expect("send");

    let mut got_err = None;
    while let Some(item) = stream.next().await {
        if let Err(err) = item {
            got_err = Some(err);
        }
    }

    match got_err {
        Some(TransportError::Remote(msg)) => {
            assert_eq!(msg, "Reached maximum number of turns (1)");
        }
        other => panic!("expected Remote error, got {other:?}"),
    }

    session.close().await;
}

#[tokio::test]
async fn process_exit_mid_turn_returns_exited_with_capped_stderr_tail() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![("FAKE_CLAUDE_SCENARIO".into(), "crash_mid_turn".into())],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "crash".to_string(),
            images: Vec::new(),
        })
        .await
        .expect("send");

    let mut got_err = None;
    while let Some(item) = stream.next().await {
        if let Err(err) = item {
            got_err = Some(err);
        }
    }

    match got_err {
        Some(TransportError::Exited {
            status,
            stderr_tail,
            ..
        }) => {
            assert!(status.contains("42"), "unexpected status: {status}");
            assert!(
                stderr_tail.len() <= 2048,
                "stderr_tail exceeded 2 KB cap: {}",
                stderr_tail.len()
            );
            assert!(
                stderr_tail.contains("CRASH_TAIL_MARKER"),
                "expected tail marker, got: {stderr_tail}"
            );
        }
        other => panic!("expected Exited error, got {other:?}"),
    }

    session.close().await;
}

#[tokio::test]
async fn interrupt_writes_control_request_and_second_send_while_busy_errors() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let stdin_log = tmp.path().join("stdin.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![
                ("FAKE_CLAUDE_SCENARIO".into(), "wait_interrupt".into()),
                (
                    "FAKE_CLAUDE_STDIN_LOG".into(),
                    stdin_log.display().to_string(),
                ),
            ],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "long task".to_string(),
            images: Vec::new(),
        })
        .await
        .expect("send");

    // Read until streaming starts.
    let mut saw_delta = false;
    while let Some(item) = stream.next().await {
        if matches!(
            item,
            Ok(TransportEvent::Stream(StreamEvent::TextDelta { .. }))
        ) {
            saw_delta = true;
            break;
        }
    }
    assert!(saw_delta);

    // Second concurrent send while running must fail immediately.
    let second = session
        .send(UserInput {
            text: "overlap".to_string(),
            images: Vec::new(),
        })
        .await;
    assert!(second.is_err());

    // Send interrupt control request.
    session.interrupt().await.expect("interrupt");

    // Stream should end with the interrupted result error.
    let mut got_err = None;
    while let Some(item) = stream.next().await {
        if let Err(err) = item {
            got_err = Some(err);
        }
    }
    assert!(matches!(got_err, Some(TransportError::Remote(msg)) if msg.contains("Interrupted")));

    // Verify exact control_request shape written to stdin.
    let stdin_msgs = read_jsonl(&stdin_log);
    let ctrl = stdin_msgs
        .iter()
        .find(|m| m["type"] == "control_request")
        .expect("control_request on stdin");
    assert_eq!(ctrl["request"]["subtype"], "interrupt");
    assert!(ctrl["request_id"].as_str().is_some_and(|id| !id.is_empty()));

    session.close().await;
}

#[tokio::test]
async fn lru_eviction_kills_oldest_idle_calls_observer_and_respawns_with_resume() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let launch_log = tmp.path().join("launch.jsonl");
    let notices: Arc<Mutex<Vec<EvictNotice>>> = Arc::new(Mutex::new(Vec::new()));
    let notices_cb = Arc::clone(&notices);

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![(
                "FAKE_CLAUDE_LAUNCH_LOG".into(),
                launch_log.display().to_string(),
            )],
        },
        Some(Arc::new(move |notice| {
            notices_cb.lock().expect("lock").push(notice);
        })),
    );

    let s1 = transport.open(base_spec(tmp.path())).await.expect("s1");
    let s2 = transport.open(base_spec(tmp.path())).await.expect("s2");
    let s3 = transport.open(base_spec(tmp.path())).await.expect("s3");

    // Turn on s1 -> spawns proc 1
    let mut st = s1
        .send(UserInput {
            text: "a1".into(),
            images: vec![],
        })
        .await
        .expect("s1 send 1");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    let id1 = s1.external_id().expect("id1");

    // Turn on s2 -> spawns proc 2 (at cap 2)
    let mut st = s2
        .send(UserInput {
            text: "b1".into(),
            images: vec![],
        })
        .await
        .expect("s2 send 1");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    let id2 = s2.external_id().expect("id2");

    // Touch s1 again so s2 becomes the LRU idle process!
    let mut st = s1
        .send(UserInput {
            text: "a2".into(),
            images: vec![],
        })
        .await
        .expect("s1 send 2");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    assert_eq!(notices.lock().expect("lock").len(), 0);

    // Turn on s3 -> must evict s2 (LRU idle) and notify observer with id2.
    let mut st = s3
        .send(UserInput {
            text: "c1".into(),
            images: vec![],
        })
        .await
        .expect("s3 send 1");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }

    {
        let recorded = notices.lock().expect("lock");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].transport, CLAUDE_ID);
        assert_eq!(recorded[0].external_id.as_deref(), Some(id2.as_str()));
        assert_eq!(recorded[0].cap, 2);
    }

    // Now send on s2 again -> must respawn with `--resume <id2>` and evict s1!
    let mut st = s2
        .send(UserInput {
            text: "b2".into(),
            images: vec![],
        })
        .await
        .expect("s2 send 2");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }

    {
        let recorded = notices.lock().expect("lock");
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[1].external_id.as_deref(), Some(id1.as_str()));
    }

    let launches = read_jsonl(&launch_log);
    assert_eq!(launches.len(), 4);
    let last_argv = launches[3]["argv"].as_array().expect("last argv");
    assert_eq!(
        collect_flag_value(last_argv, "--resume").as_deref(),
        Some(id2.as_str())
    );

    s1.close().await;
    s2.close().await;
    s3.close().await;
}

#[tokio::test]
async fn soft_cap_allows_spawn_when_all_live_processes_are_busy() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let gate = tmp.path().join("release.gate");
    let notices: Arc<Mutex<Vec<EvictNotice>>> = Arc::new(Mutex::new(Vec::new()));
    let notices_cb = Arc::clone(&notices);

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 1,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![
                ("FAKE_CLAUDE_SCENARIO".into(), "slow_turn".into()),
                ("FAKE_CLAUDE_GATE_FILE".into(), gate.display().to_string()),
            ],
        },
        Some(Arc::new(move |notice| {
            notices_cb.lock().expect("lock").push(notice);
        })),
    );

    let s1 = transport.open(base_spec(tmp.path())).await.expect("s1");
    let s2 = transport.open(base_spec(tmp.path())).await.expect("s2");

    let mut st1 = s1
        .send(UserInput {
            text: "hold".into(),
            images: vec![],
        })
        .await
        .expect("s1 send");
    // Ensure s1 has spawned and started streaming (definitely busy).
    while let Some(ev) = st1.next().await {
        if matches!(
            ev,
            Ok(TransportEvent::Stream(StreamEvent::TextDelta { .. }))
        ) {
            break;
        }
    }

    // s2 spawns even though max_live == 1 because s1 is busy (soft cap).
    let mut st2 = s2
        .send(UserInput {
            text: "also busy".into(),
            images: vec![],
        })
        .await
        .expect("s2 send");

    // Release both turns.
    std::fs::write(&gate, "go").expect("write gate");
    while let Some(ev) = st1.next().await {
        ev.expect("s1 ok");
    }
    while let Some(ev) = st2.next().await {
        ev.expect("s2 ok");
    }

    assert!(notices.lock().expect("lock").is_empty());

    s1.close().await;
    s2.close().await;
}

#[tokio::test]
async fn seed_prepended_once_on_fresh_session_and_skipped_when_resuming() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let stdin_log = tmp.path().join("stdin.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![(
                "FAKE_CLAUDE_STDIN_LOG".into(),
                stdin_log.display().to_string(),
            )],
        },
        None,
    );

    // Fresh session with seed: prepended on turn 1, omitted on turn 2.
    let mut spec = base_spec(tmp.path());
    spec.seed = Some("We already fixed module A.".to_string());
    let session = transport.open(spec).await.expect("open");

    let mut st1 = session
        .send(UserInput {
            text: "Now fix module B.".into(),
            images: vec![],
        })
        .await
        .expect("send 1");
    while let Some(ev) = st1.next().await {
        ev.expect("ok 1");
    }

    let mut st2 = session
        .send(UserInput {
            text: "Run tests.".into(),
            images: vec![],
        })
        .await
        .expect("send 2");
    while let Some(ev) = st2.next().await {
        ev.expect("ok 2");
    }
    session.close().await;

    // Resumed session with seed: seed must NOT be sent.
    let mut resumed_spec = base_spec(tmp.path());
    resumed_spec.resume = Some("existing-sess".to_string());
    resumed_spec.seed = Some("Should not be sent".to_string());
    let resumed = transport.open(resumed_spec).await.expect("open resumed");
    let mut st3 = resumed
        .send(UserInput {
            text: "Continue.".into(),
            images: vec![],
        })
        .await
        .expect("send 3");
    while let Some(ev) = st3.next().await {
        ev.expect("ok 3");
    }
    resumed.close().await;

    let msgs = read_jsonl(&stdin_log);
    assert_eq!(msgs.len(), 3);

    // Turn 1 had seed + user text.
    let c1 = msgs[0]["message"]["content"].as_array().expect("c1");
    assert_eq!(c1.len(), 2);
    assert!(
        c1[0]["text"]
            .as_str()
            .expect("seed")
            .contains("We already fixed module A.")
    );
    assert_eq!(c1[1]["text"], "Now fix module B.");

    // Turn 2 had only user text.
    let c2 = msgs[1]["message"]["content"].as_array().expect("c2");
    assert_eq!(c2.len(), 1);
    assert_eq!(c2[0]["text"], "Run tests.");

    // Resumed session had only user text (no seed).
    let c3 = msgs[2]["message"]["content"].as_array().expect("c3");
    assert_eq!(c3.len(), 1);
    assert_eq!(c3[0]["text"], "Continue.");
}

#[tokio::test]
async fn oversized_stdout_line_is_dropped_and_turn_completes() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![("FAKE_CLAUDE_SCENARIO".into(), "oversized_line".into())],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "big".into(),
            images: vec![],
        })
        .await
        .expect("send");

    let mut texts = Vec::new();
    let mut saw_end = false;
    while let Some(item) = stream.next().await {
        match item.expect("ok") {
            TransportEvent::Stream(StreamEvent::TextDelta { text }) => texts.push(text),
            TransportEvent::TurnEnd { .. } => saw_end = true,
            _ => {}
        }
    }

    assert_eq!(texts, vec!["survived-oversized".to_string()]);
    assert!(saw_end);
    session.close().await;
}

#[tokio::test]
async fn set_model_control_request_and_unsupported_fallback() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let stdin_log = tmp.path().join("stdin.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![(
                "FAKE_CLAUDE_STDIN_LOG".into(),
                stdin_log.display().to_string(),
            )],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");

    // Before spawn (offline): changing model and effort succeeds.
    session
        .set_model("claude-sonnet-5-5", Some(Effort::Medium))
        .await
        .expect("offline set_model");

    // Run one turn to spawn live process.
    let mut st = session
        .send(UserInput {
            text: "hi".into(),
            images: vec![],
        })
        .await
        .expect("send");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }

    // Live model switch with same effort succeeds via control_request.
    session
        .set_model("claude-opus-5-5", Some(Effort::Medium))
        .await
        .expect("live set_model");

    // Changing effort on a live session returns Unsupported.
    let effort_err = session
        .set_model("claude-opus-5-5", Some(Effort::Max))
        .await;
    assert!(matches!(effort_err, Err(TransportError::Unsupported(_))));

    let msgs = read_jsonl(&stdin_log);
    let set_req = msgs
        .iter()
        .find(|m| m["type"] == "control_request" && m["request"]["subtype"] == "set_model")
        .expect("set_model control_request on stdin");
    assert_eq!(set_req["request"]["model"], "claude-opus-5-5");

    session.close().await;

    // Rejection by CLI maps to Unsupported.
    let reject_transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt2"),
            extra_env: vec![("FAKE_CLAUDE_SCENARIO".into(), "set_model_reject".into())],
        },
        None,
    );
    let rej_session = reject_transport
        .open(base_spec(tmp.path()))
        .await
        .expect("open");
    let mut st = rej_session
        .send(UserInput {
            text: "hi".into(),
            images: vec![],
        })
        .await
        .expect("send");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    let res = rej_session
        .set_model("claude-opus-5-5", Some(Effort::High))
        .await;
    assert!(matches!(res, Err(TransportError::Unsupported(_))));
    rej_session.close().await;
}

#[tokio::test]
async fn drop_kills_child_process_and_removes_session_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let launch_log = tmp.path().join("launch.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![(
                "FAKE_CLAUDE_LAUNCH_LOG".into(),
                launch_log.display().to_string(),
            )],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut st = session
        .send(UserInput {
            text: "stay alive".into(),
            images: vec![],
        })
        .await
        .expect("send");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }

    let launches = read_jsonl(&launch_log);
    assert_eq!(launches.len(), 1);
    // Only the Linux check below can see whether the child is gone (/proc).
    #[cfg(target_os = "linux")]
    let pid = launches[0]["pid"].as_u64().expect("pid");
    let argv = launches[0]["argv"].as_array().expect("argv");
    let prompt_file =
        PathBuf::from(collect_flag_value(argv, "--system-prompt-file").expect("prompt file"));
    let mcp_file = PathBuf::from(collect_flag_value(argv, "--mcp-config").expect("mcp file"));
    assert!(prompt_file.exists());
    assert!(mcp_file.exists());

    // Drop session without calling close() -> must kill child and delete files.
    drop(session);

    assert!(!prompt_file.exists());
    assert!(!mcp_file.exists());

    #[cfg(target_os = "linux")]
    {
        // Wait briefly for kernel to tear down / reap the killed child.
        let proc_path = PathBuf::from(format!("/proc/{pid}"));
        let mut gone = false;
        for _ in 0..40 {
            if !proc_path.exists() {
                gone = true;
                break;
            }
            if let Ok(stat) = std::fs::read_to_string(proc_path.join("stat"))
                && stat.contains(") Z ")
            {
                gone = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(gone, "child process {pid} survived session drop");
    }
}

#[tokio::test]
async fn send_dropped_mid_eviction_and_mid_write_leaves_session_usable() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Drop send() mid-eviction (max_live = 1, victim takes ~200ms to exit).
    let transport_evict = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 1,
            runtime_dir: tmp.path().join("rt_evict"),
            extra_env: vec![("FAKE_CLAUDE_EXIT_DELAY_MS".into(), "200".into())],
        },
        None,
    );
    let victim = transport_evict
        .open(base_spec(tmp.path()))
        .await
        .expect("victim");
    let target = transport_evict
        .open(base_spec(tmp.path()))
        .await
        .expect("target");

    let mut st = victim
        .send(UserInput {
            text: "warm victim".into(),
            images: vec![],
        })
        .await
        .expect("victim send");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }

    // Start sending on `target` (triggers eviction of `victim`), cancel after 20ms mid-eviction.
    let cancelled = tokio::time::timeout(
        std::time::Duration::from_millis(20),
        target.send(UserInput {
            text: "cancelled mid-eviction".into(),
            images: vec![],
        }),
    )
    .await;
    assert!(cancelled.is_err(), "expected timeout mid-eviction");

    // Next send on `target` must succeed (not stuck "a turn is already running").
    let mut st2 = target
        .send(UserInput {
            text: "after eviction cancel".into(),
            images: vec![],
        })
        .await
        .expect("send after eviction cancel");
    let mut saw_end = false;
    while let Some(ev) = st2.next().await {
        if matches!(ev.expect("ok"), TransportEvent::TurnEnd { .. }) {
            saw_end = true;
        }
    }
    assert!(saw_end);
    victim.close().await;
    target.close().await;

    // 2. Drop send() mid-write (pipe fills because child stops reading stdin after turn 1).
    let transport_write = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt_write"),
            extra_env: vec![(
                "FAKE_CLAUDE_SCENARIO".into(),
                "block_stdin_after_first".into(),
            )],
        },
        None,
    );
    let s = transport_write
        .open(base_spec(tmp.path()))
        .await
        .expect("open write session");
    let mut st1 = s
        .send(UserInput {
            text: "turn 1".into(),
            images: vec![],
        })
        .await
        .expect("turn 1");
    while let Some(ev) = st1.next().await {
        ev.expect("ok");
    }

    // Large payload (> Linux pipe buffer) blocks in write_line; cancel mid-write.
    let huge = "X".repeat(512 * 1024);
    let cancelled_write = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        s.send(UserInput {
            text: huge,
            images: vec![],
        }),
    )
    .await;
    assert!(cancelled_write.is_err(), "expected timeout mid-write");

    // Next send kills the stuck process and respawns cleanly.
    let mut st3 = s
        .send(UserInput {
            text: "recovered".into(),
            images: vec![],
        })
        .await
        .expect("send after write cancel");
    let mut texts = Vec::new();
    while let Some(ev) = st3.next().await {
        if let TransportEvent::Stream(StreamEvent::TextDelta { text }) = ev.expect("ok") {
            texts.push(text);
        }
    }
    assert_eq!(texts, vec!["first-ok".to_string()]);
    s.close().await;

    // 3. Drop set_model() mid-control-exchange -> session stays usable.
    let transport_sm = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt_sm"),
            extra_env: vec![("FAKE_CLAUDE_SCENARIO".into(), "slow_set_model".into())],
        },
        None,
    );
    let sm = transport_sm
        .open(base_spec(tmp.path()))
        .await
        .expect("open sm");
    let mut st = sm
        .send(UserInput {
            text: "warm".into(),
            images: vec![],
        })
        .await
        .expect("warm");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    let sm_cancelled = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        sm.set_model("claude-opus-5-5", Some(Effort::High)),
    )
    .await;
    assert!(sm_cancelled.is_err(), "expected set_model timeout");

    let mut st_after = sm
        .send(UserInput {
            text: "after set_model cancel".into(),
            images: vec![],
        })
        .await
        .expect("send after set_model cancel");
    while let Some(ev) = st_after.next().await {
        ev.expect("ok");
    }
    sm.close().await;
}

#[tokio::test]
async fn interrupt_and_drop_stream_drains_and_keeps_process_alive_for_next_turn() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let launch_log = tmp.path().join("launch.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![
                ("FAKE_CLAUDE_SCENARIO".into(), "wait_interrupt".into()),
                (
                    "FAKE_CLAUDE_LAUNCH_LOG".into(),
                    launch_log.display().to_string(),
                ),
            ],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "long task".into(),
            images: vec![],
        })
        .await
        .expect("send 1");

    // Wait until streaming starts.
    while let Some(item) = stream.next().await {
        if matches!(
            item,
            Ok(TransportEvent::Stream(StreamEvent::TextDelta { .. }))
        ) {
            break;
        }
    }

    // Interrupt and drop stream immediately without draining it ourselves.
    session.interrupt().await.expect("interrupt");
    drop(stream);

    // Next send must wait for the background drain to consume `result` and
    // reuse the exact same live process (no SIGKILL, no respawn).
    let mut stream2 = session
        .send(UserInput {
            text: "next question".into(),
            images: vec![],
        })
        .await
        .expect("send 2");
    let mut texts = Vec::new();
    let mut saw_end = false;
    while let Some(item) = stream2.next().await {
        match item.expect("ok") {
            TransportEvent::Stream(StreamEvent::TextDelta { text }) => texts.push(text),
            TransportEvent::TurnEnd { .. } => saw_end = true,
            _ => {}
        }
    }
    assert!(saw_end);
    assert_eq!(texts, vec!["after-interrupt:next question".to_string()]);

    let launches = read_jsonl(&launch_log);
    assert_eq!(
        launches.len(),
        1,
        "process should stay alive across interrupt+drop without respawning"
    );
    session.close().await;
}

#[tokio::test]
async fn compaction_only_session_with_empty_mcp_command_omits_p_and_allowed_tools() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let launch_log = tmp.path().join("launch.jsonl");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![(
                "FAKE_CLAUDE_LAUNCH_LOG".into(),
                launch_log.display().to_string(),
            )],
        },
        None,
    );

    let mut spec = base_spec(tmp.path());
    spec.mcp = McpServerSpec {
        command: PathBuf::new(),
        args: Vec::new(),
        tools: vec!["echo_x".to_string()],
        http: None,
    };
    let session = transport.open(spec).await.expect("open");
    let mut st = session
        .send(UserInput {
            text: "summarize".into(),
            images: vec![],
        })
        .await
        .expect("send");
    while let Some(ev) = st.next().await {
        ev.expect("ok");
    }
    session.close().await;

    let launches = read_jsonl(&launch_log);
    assert_eq!(launches.len(), 1);
    let argv = launches[0]["argv"].as_array().expect("argv");
    let argv_strs: Vec<&str> = argv.iter().filter_map(Value::as_str).collect();
    assert!(argv_strs.contains(&"--strict-mcp-config"));
    assert!(!argv_strs.contains(&"--allowedTools"));
    assert_eq!(
        launches[0]["mcp_config"],
        serde_json::json!({ "mcpServers": {} })
    );
}

#[tokio::test]
async fn oversized_result_line_ends_turn_with_protocol_error_and_session_recovers() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let transport = ClaudeTransport::new(
        ClaudeConfig {
            command: fake_claude_path(),
            max_live: 2,
            runtime_dir: tmp.path().join("rt"),
            extra_env: vec![("FAKE_CLAUDE_SCENARIO".into(), "oversized_result".into())],
        },
        None,
    );

    let session = transport.open(base_spec(tmp.path())).await.expect("open");
    let mut stream = session
        .send(UserInput {
            text: "huge result".into(),
            images: vec![],
        })
        .await
        .expect("send 1");

    let mut got_err = None;
    while let Some(item) = stream.next().await {
        if let Err(err) = item {
            got_err = Some(err);
        }
    }
    assert!(
        matches!(got_err, Some(TransportError::Protocol(ref msg)) if msg.contains("result line exceeded")),
        "expected Protocol error for oversized result, got {got_err:?}"
    );

    // Subsequent turn on the same session still succeeds.
    let mut stream2 = session
        .send(UserInput {
            text: "follow up".into(),
            images: vec![],
        })
        .await
        .expect("send 2");
    let mut texts = Vec::new();
    while let Some(item) = stream2.next().await {
        if let TransportEvent::Stream(StreamEvent::TextDelta { text }) = item.expect("ok") {
            texts.push(text);
        }
    }
    assert_eq!(texts, vec!["after-oversized-result".to_string()]);
    session.close().await;
}
