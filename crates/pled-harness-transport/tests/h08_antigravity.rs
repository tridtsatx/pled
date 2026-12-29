//! ACP process tests without an interpreter or a real CLI. As in `windows.rs`,
//! the child is this test binary running just the ignored helper role.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use pled_harness_transport::antigravity::{AntigravityConfig, AntigravityTransport};
use pled_harness_transport::{
    LoopTransport, McpServerSpec, SessionSpec, SystemPrompt, TransportError, TransportEvent,
    TransportSession, TurnStream, UserInput,
};
use pled_harness_types::{StopReason, StreamEvent};
use serde_json::{Value, json};

#[test]
#[ignore = "ACP child process, not a standalone test"]
fn fake_acp() {
    let args: Vec<_> = std::env::args().collect();
    let flag = |name: &str| args.windows(2).find(|pair| pair[0] == name).unwrap()[1].as_str();
    let file = Path::new(flag("--add-dir"))
        .join(".agents/agents")
        .join(format!("{}.md", flag("--agent")));
    let agent = fs::read_to_string(&file).unwrap();
    let stable = agent.split_once("\n---\n").unwrap().1.trim();
    let pid = std::process::id();
    let marks = PathBuf::from(std::env::var_os("FAKE_AGY_MARKS").unwrap());
    let mut sessions = HashMap::new();
    let mut pending = HashMap::new();
    let mut out = io::stdout().lock();
    writeln!(out).unwrap(); // End libtest's status line before the first JSON frame.
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let mut id = msg["id"].clone();
        let params = &msg["params"];
        let sid = params["sessionId"].as_str().unwrap_or_default();
        let method = msg["method"].as_str().unwrap();
        let result = match method {
            "initialize" => json!({"protocolVersion": 1}),
            "session/new" | "session/load" => {
                let sid = if method == "session/new" {
                    format!("s{id}") // Deliberately process-local ids.
                } else {
                    sid.to_owned()
                };
                let append = &params["_meta"]["antigravity"]["systemPrompt"]["append"];
                sessions.insert(sid.clone(), json!([stable, append, method, pid]));
                json!({"sessionId": sid})
            }
            "session/set_model" if params["modelId"] == "hold" => {
                fs::write(marks.join("opening"), sid).unwrap();
                continue;
            }
            "session/set_model" => json!({}),
            "session/prompt" => {
                let text = &params["prompt"][0]["text"];
                if text == "crash_now" {
                    std::process::exit(42);
                }
                assert_eq!(fs::read_to_string(&file).unwrap(), agent);
                let update = json!({"jsonrpc":"2.0", "method":"session/update", "params":{
                    "sessionId":sid, "update":{"sessionUpdate":"agent_message_chunk",
                    "content":{"type":"text", "text":sessions[sid].to_string()}}
                }});
                writeln!(out, "{update}").unwrap();
                if text == "slow_cancel" {
                    pending.insert(sid.to_owned(), id);
                    continue;
                }
                json!({"stopReason":"end_turn"})
            }
            "session/cancel" => {
                id = pending.remove(sid).unwrap();
                json!({"stopReason":"cancelled"})
            }
            "session/close" => {
                sessions.remove(sid).unwrap();
                fs::write(marks.join(format!("{pid}.{sid}.closed")), "").unwrap();
                json!({})
            }
            other => panic!("unexpected method {other}"),
        };
        writeln!(
            out,
            "{}",
            json!({"jsonrpc":"2.0", "id":id, "result":result})
        )
        .unwrap();
    }
    fs::write(marks.join(format!("{pid}.exit")), "").unwrap();
}

fn transport(root: &Path) -> AntigravityTransport {
    AntigravityTransport::new(AntigravityConfig {
        command: std::env::current_exe().unwrap(),
        args: ["--ignored", "--exact", "fake_acp", "--nocapture", "--"]
            .map(String::from)
            .into(),
        extra_env: vec![("FAKE_AGY_MARKS".into(), root.display().to_string())],
        ..AntigravityConfig::new(root.join("data"))
    })
}

fn spec(root: &Path, stable: &str, dynamic: &str) -> SessionSpec {
    SessionSpec {
        cwd: root.into(),
        model: String::new(),
        effort: None,
        system: SystemPrompt {
            stable: stable.into(),
            dynamic: dynamic.into(),
        },
        mcp: McpServerSpec {
            command: PathBuf::new(),
            args: vec![],
            tools: vec![],
            http: None,
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    }
}

async fn send(session: &dyn TransportSession, text: &str) -> TurnStream {
    let mut stream = session
        .send(UserInput {
            text: text.into(),
            images: vec![],
        })
        .await
        .unwrap();
    assert_eq!(
        stream.next().await.unwrap().unwrap(),
        TransportEvent::ExternalSessionId(session.external_id().unwrap())
    );
    stream
}

async fn check_prompt(stream: &mut TurnStream, stable: &str, dynamic: &str, method: &str) -> u64 {
    let TransportEvent::Stream(StreamEvent::TextDelta { text }) =
        stream.next().await.unwrap().unwrap()
    else {
        panic!("missing prompt snapshot");
    };
    let snapshot: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(snapshot[0], stable);
    assert_eq!(snapshot[1], dynamic);
    assert_eq!(snapshot[2], method);
    snapshot[3].as_u64().unwrap()
}

async fn finish(stream: &mut TurnStream, expected: StopReason) {
    let event = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(event, TransportEvent::TurnEnd { stop, .. } if stop == expected));
}

async fn turn(session: &dyn TransportSession, stable: &str, dynamic: &str, method: &str) -> u64 {
    let mut stream = send(session, "hello").await;
    let pid = check_prompt(&mut stream, stable, dynamic, method).await;
    finish(&mut stream, StopReason::EndTurn).await;
    pid
}

#[tokio::test]
async fn different_prompts_in_either_order_and_switch_during_a_neighbors_turn() {
    for (first, second) in [("Full", "Minimal"), ("Minimal", "Full")] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let transport = transport(root);
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        let neighbor = transport.open(spec(root, first, "neighbor")).await.unwrap();
        let mut running = send(&*neighbor, "slow_cancel").await;
        let pid = check_prompt(&mut running, first, "neighbor", "session/new").await;
        let original = transport.open(spec(root, first, "original")).await.unwrap();
        assert_eq!(
            turn(&*original, first, "original", "session/new").await,
            pid
        );
        // Core closes and reseeds when its stable hash changes.
        original.close().await;
        let switched = transport.open(spec(root, second, "changed")).await.unwrap();
        let other = turn(&*switched, second, "changed", "session/new").await;
        assert_ne!(other, pid);
        switched.close().await;
        assert!(root.join(format!("{other}.exit")).exists());
        assert!(!root.join(format!("{pid}.exit")).exists());
        neighbor.interrupt().await.unwrap();
        finish(&mut running, StopReason::Other("cancelled".into())).await;
        assert_eq!(
            turn(&*neighbor, first, "neighbor", "session/new").await,
            pid
        );
        neighbor.close().await;
        assert!(root.join(format!("{pid}.exit")).exists());
    }
}

#[tokio::test]
async fn simultaneous_open_resume_and_crash_reload_use_the_right_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let transport = transport(root);
    let mut resume = spec(root, "Minimal", "resumed");
    resume.resume = Some("stored-id".into());
    let (a, b) = tokio::try_join!(
        transport.open(spec(root, "Full", "new")),
        transport.open(resume)
    )
    .unwrap();
    assert_eq!(b.external_id().as_deref(), Some("stored-id"));
    let full = turn(&*a, "Full", "new", "session/new").await;
    let minimal = turn(&*b, "Minimal", "resumed", "session/load").await;
    let mut crash = send(&*b, "crash_now").await;
    assert!(matches!(
        crash.next().await,
        Some(Err(TransportError::Exited { .. }))
    ));
    let restarted = turn(&*b, "Minimal", "resumed", "session/load").await;
    assert_ne!(restarted, minimal);
    assert_eq!(turn(&*a, "Full", "new", "session/new").await, full);
    tokio::join!(a.close(), b.close());
    assert!(root.join(format!("{full}.exit")).exists());
    assert!(root.join(format!("{restarted}.exit")).exists());
}

async fn wait_for(path: &Path) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn pending_open_survives_last_close_and_cancellation_releases_only_its_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let transport = transport(root);
    let a = transport.open(spec(root, "Full", "first")).await.unwrap();
    let pid = turn(&*a, "Full", "first", "session/new").await;
    let mut delayed = spec(root, "Full", "pending");
    delayed.model = "hold".into();
    let mut opening = transport.open(delayed);
    let marker = root.join("opening");
    tokio::select! {
        _ = &mut opening => panic!("model change should be pending"),
        () = wait_for(&marker) => {}
    }
    let b = transport
        .open(spec(root, "Minimal", "second"))
        .await
        .unwrap();
    let other = turn(&*b, "Minimal", "second", "session/new").await;
    a.close().await;
    assert!(!root.join(format!("{pid}.exit")).exists());
    let sid = fs::read_to_string(marker).unwrap();
    drop(opening);
    wait_for(&root.join(format!("{pid}.exit"))).await;
    assert!(root.join(format!("{pid}.{sid}.closed")).exists());
    assert_eq!(turn(&*b, "Minimal", "second", "session/new").await, other);
    drop(b);
    wait_for(&root.join(format!("{other}.exit"))).await;
}

#[tokio::test]
async fn simultaneous_same_prompt_opens_and_catalog_probe_share_one_process() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let transport = transport(root);
    let (a, b) = tokio::try_join!(
        transport.open(spec(root, "Full", "a")),
        transport.open(spec(root, "Full", "b"))
    )
    .unwrap();
    let pid = turn(&*a, "Full", "a", "session/new").await;
    assert_eq!(turn(&*b, "Full", "b", "session/new").await, pid);
    transport.models().await.unwrap();
    assert_eq!(turn(&*a, "Full", "a", "session/new").await, pid);
    tokio::join!(a.close(), b.close());
    assert!(root.join(format!("{pid}.exit")).exists());
    assert_eq!(fs::read_dir(root.join("data")).unwrap().count(), 0);
}
