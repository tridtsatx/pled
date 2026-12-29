use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_ipc::{self as ipc, Endpoint};
use pled_harness_mcp::McpPool;
use pled_harness_provider::mock::MockResponse;
use pled_harness_provider::{MockProvider, ProviderRegistry, TransportProvider};
use pled_harness_store::Store;
use pled_harness_tools::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, ToolRegistry};
use pled_harness_transport::{
    ANTIGRAVITY_ID, CLAUDE_ID, EvictNotice, LoopTransport, RateWindow, SessionSpec, TransportError,
    TransportEvent, TransportModel, TransportSession, TransportStatus, TurnStream, UserInput,
};
use pled_harness_types::{
    Attach, CallId, Config, ContentBlock, Effort, Event, Mode, ModelRoute, PermissionDecision,
    Role, SessionId, StopReason, StreamEvent, ToolDefinition, ToolStatus, TranscriptKind, TurnStop,
    Usage, WebConfig,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

use crate::{Core, CoreDeps};

#[test]
fn history_seed_names_the_lazy_tool_and_its_arguments() {
    let call = ContentBlock::ToolUse {
        id: CallId::generate(),
        name: "tool".into(),
        input: json!({"name":"multi_edit", "input": {"path":"lib.rs"}}),
    };
    let msg = pled_harness_types::Message::new(Role::Assistant, vec![call]);
    let seed =
        super::super::external_helpers::build_history_seed(None, &[(1, Arc::new(msg))], 4_000)
            .unwrap();
    assert!(seed.contains(r#"[Tool call] multi_edit {"path":"lib.rs"}"#));
}

struct NullUiSink;
impl pled_harness_plugin::UiSink for NullUiSink {
    fn toast(&self, _text: &str) {}
    fn status(&self, _text: &str) {}
}

/// Minimal newline-delimited JSON-RPC client speaking directly to the per-agent
/// `TransportMcpEndpoint` Unix domain socket.
struct McpSocketClient {
    reader: BufReader<pled_harness_ipc::ReadHalf>,
    writer: pled_harness_ipc::WriteHalf,
    next_id: u64,
}

impl McpSocketClient {
    async fn connect(socket_path: &Path) -> Self {
        let stream = ipc::connect(&Endpoint::new(socket_path))
            .await
            .expect("connect to per-agent MCP socket");
        let (r, w) = stream.into_split();
        let mut client = Self {
            reader: BufReader::new(r),
            writer: w,
            next_id: 1,
        };
        let init = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": "fake-cli", "version": "0.1" }
                }),
            )
            .await;
        assert!(init.get("result").is_some(), "initialize failed: {init}");
        client.notify("notifications/initialized", json!({})).await;
        client
    }

    async fn notify(&mut self, method: &str, params: Value) {
        let line = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        })
        .to_string();
        self.writer
            .write_all(format!("{line}\n").as_bytes())
            .await
            .expect("write notify");
        self.writer.flush().await.expect("flush notify");
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();
        self.writer
            .write_all(format!("{line}\n").as_bytes())
            .await
            .expect("write request");
        self.writer.flush().await.expect("flush request");

        let mut buf = String::new();
        loop {
            buf.clear();
            let n = self.reader.read_line(&mut buf).await.expect("read line");
            assert!(n > 0, "MCP socket closed before response to {method}");
            let msg: Value = serde_json::from_str(buf.trim()).expect("parse JSON-RPC");
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                return msg;
            }
        }
    }

    async fn list_tools(&mut self) -> Vec<Value> {
        let resp = self.request("tools/list", json!({})).await;
        resp["result"]["tools"]
            .as_array()
            .cloned()
            .expect("tools array")
    }

    async fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let resp = self
            .request(
                "tools/call",
                json!({
                    "name": name,
                    "arguments": arguments,
                }),
            )
            .await;
        resp["result"].clone()
    }
}

fn socket_path_from_spec(spec: &SessionSpec) -> PathBuf {
    let idx = spec
        .mcp
        .args
        .iter()
        .position(|a| a == "--socket")
        .expect("--socket arg");
    PathBuf::from(&spec.mcp.args[idx + 1])
}

/// Scripted action executed by one `FakeSession::send` turn.
type TurnRunner = Box<
    dyn FnOnce(
            SessionSpec,
            UserInput,
            mpsc::UnboundedSender<Result<TransportEvent, TransportError>>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send,
>;

struct FakeTransportState {
    opens: Vec<SessionSpec>,
    open_errors: VecDeque<TransportError>,
    open_external_ids: VecDeque<Option<String>>,
    sends: Vec<UserInput>,
    send_errors: VecDeque<TransportError>,
    steers: Vec<UserInput>,
    steer_results: VecDeque<Result<(), TransportError>>,
    steer_notify: Arc<Notify>,
    set_models: Vec<(String, Option<Effort>)>,
    interrupts: usize,
    closes: usize,
    closed: Arc<Notify>,
    scripts: VecDeque<TurnRunner>,
    /// Optional `(entered, release)` gate paused inside `LoopTransport::open`.
    open_gate: Option<(Arc<Notify>, Arc<Notify>)>,
}

struct FakeTransport {
    id: String,
    models: Vec<TransportModel>,
    supports_set_model: bool,
    supports_mid_turn_steer: bool,
    initial_external_id: Option<String>,
    native_web_search_tool: Option<&'static str>,
    state: Arc<Mutex<FakeTransportState>>,
}

impl FakeTransport {
    fn new(id: &str, context_window: u32, supports_set_model: bool) -> Arc<Self> {
        Arc::new(Self {
            id: id.to_string(),
            models: vec![
                TransportModel {
                    id: "model-a".to_string(),
                    display_name: "Model A".to_string(),
                    efforts: vec![Effort::Low, Effort::Medium, Effort::High],
                    default_effort: Some(Effort::Medium),
                    context_window: Some(context_window),
                },
                TransportModel {
                    id: "model-b".to_string(),
                    display_name: "Model B".to_string(),
                    efforts: vec![Effort::Low, Effort::Medium, Effort::High],
                    default_effort: Some(Effort::Medium),
                    context_window: Some(context_window),
                },
            ],
            supports_set_model,
            supports_mid_turn_steer: false,
            initial_external_id: None,
            native_web_search_tool: None,
            state: Arc::new(Mutex::new(FakeTransportState {
                opens: Vec::new(),
                open_errors: VecDeque::new(),
                open_external_ids: VecDeque::new(),
                sends: Vec::new(),
                send_errors: VecDeque::new(),
                steers: Vec::new(),
                steer_results: VecDeque::new(),
                steer_notify: Arc::new(Notify::new()),
                set_models: Vec::new(),
                interrupts: 0,
                closes: 0,
                closed: Arc::new(Notify::new()),
                scripts: VecDeque::new(),
                open_gate: None,
            })),
        })
    }

    fn with_steer(id: &str, context_window: u32) -> Arc<Self> {
        let mut t = Arc::try_unwrap(Self::new(id, context_window, true))
            .ok()
            .unwrap();
        t.supports_mid_turn_steer = true;
        Arc::new(t)
    }

    fn steers(&self) -> Vec<UserInput> {
        self.state.lock().unwrap().steers.clone()
    }

    fn set_open_gate(&self, entered: Arc<Notify>, release: Arc<Notify>) {
        self.state.lock().unwrap().open_gate = Some((entered, release));
    }

    fn push_turn<F, Fut>(&self, f: F)
    where
        F: FnOnce(
                SessionSpec,
                UserInput,
                mpsc::UnboundedSender<Result<TransportEvent, TransportError>>,
            ) -> Fut
            + Send
            + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.state
            .lock()
            .unwrap()
            .scripts
            .push_back(Box::new(move |spec, input, tx| {
                Box::pin(f(spec, input, tx))
            }));
    }

    fn push_text_turn(&self, text: impl Into<String>, usage: Usage) {
        let text = text.into();
        self.push_turn(move |_spec, _input, tx| async move {
            let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta { text })));
            if !usage.is_empty() {
                let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::Usage(usage))));
            }
            let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
                stop: StopReason::EndTurn,
            })));
            let _ = tx.send(Ok(TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage,
            }));
        });
    }

    fn opens(&self) -> Vec<SessionSpec> {
        self.state.lock().unwrap().opens.clone()
    }

    fn sends(&self) -> Vec<UserInput> {
        self.state.lock().unwrap().sends.clone()
    }

    fn set_models(&self) -> Vec<(String, Option<Effort>)> {
        self.state.lock().unwrap().set_models.clone()
    }

    fn interrupts(&self) -> usize {
        self.state.lock().unwrap().interrupts
    }

    fn closes(&self) -> usize {
        self.state.lock().unwrap().closes
    }

    async fn wait_for_close(&self) {
        let closed = self.state.lock().unwrap().closed.clone();
        timeout(Duration::from_secs(60), closed.notified())
            .await
            .expect("transport session never closed");
    }
}

struct FakeSession {
    spec: SessionSpec,
    supports_set_model: bool,
    supports_mid_turn_steer: bool,
    external_id: Mutex<Option<String>>,
    state: Arc<Mutex<FakeTransportState>>,
}

#[async_trait]
impl LoopTransport for FakeTransport {
    fn id(&self) -> &str {
        &self.id
    }

    async fn status(&self) -> TransportStatus {
        TransportStatus {
            installed: true,
            version: Some("1.0.0-test".to_string()),
            signed_in: Some(true),
            detail: "fake transport".to_string(),
            login_hint: format!("{} login", self.id),
        }
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        Ok(self.models.clone())
    }

    fn native_web_search_tool(&self) -> Option<&'static str> {
        self.native_web_search_tool
    }

    async fn open(&self, spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        let (gate, open_err, ext_id) = {
            let mut st = self.state.lock().unwrap();
            st.opens.push(spec.clone());
            let gate = st.open_gate.take();
            let err = st.open_errors.pop_front();
            let ext_id = st
                .open_external_ids
                .pop_front()
                .unwrap_or_else(|| self.initial_external_id.clone());
            (gate, err, ext_id)
        };
        if let Some((entered, release)) = gate {
            entered.notify_one();
            release.notified().await;
        }
        if let Some(err) = open_err {
            return Err(err);
        }
        Ok(Box::new(FakeSession {
            spec,
            supports_set_model: self.supports_set_model,
            supports_mid_turn_steer: self.supports_mid_turn_steer,
            external_id: Mutex::new(ext_id),
            state: Arc::clone(&self.state),
        }))
    }
}

#[async_trait]
impl TransportSession for FakeSession {
    fn external_id(&self) -> Option<String> {
        self.external_id.lock().unwrap().clone()
    }

    async fn send(&self, input: UserInput) -> Result<TurnStream, TransportError> {
        let (send_err, runner) = {
            let mut st = self.state.lock().unwrap();
            st.sends.push(input.clone());
            let send_err = st.send_errors.pop_front();
            let runner = if send_err.is_some() {
                None
            } else {
                st.scripts.pop_front()
            };
            (send_err, runner)
        };
        if let Some(err) = send_err {
            return Err(err);
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let spec = self.spec.clone();
        if let Some(run) = runner {
            tokio::spawn(async move {
                run(spec, input, tx).await;
            });
        } else {
            let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
                text: "default-reply".to_string(),
            })));
            let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
                stop: StopReason::EndTurn,
            })));
            let _ = tx.send(Ok(TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: Usage {
                    input_tokens: 10,
                    output_tokens: 5,
                    ..Usage::default()
                },
            }));
        }
        Ok(Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        })))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.state.lock().unwrap().interrupts += 1;
        Ok(())
    }

    async fn set_model(&self, model: &str, effort: Option<Effort>) -> Result<(), TransportError> {
        self.state
            .lock()
            .unwrap()
            .set_models
            .push((model.to_string(), effort));
        if self.supports_set_model {
            Ok(())
        } else {
            Err(TransportError::Unsupported("set_model"))
        }
    }

    async fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closes += 1;
        state.closed.notify_one();
    }

    fn supports_mid_turn_steer(&self) -> bool {
        self.supports_mid_turn_steer
    }

    async fn steer(&self, input: UserInput) -> Result<(), TransportError> {
        let res = {
            let mut st = self.state.lock().unwrap();
            st.steers.push(input);
            st.steer_results.pop_front().unwrap_or(Ok(()))
        };
        self.state.lock().unwrap().steer_notify.notify_waiters();
        res
    }
}

/// Simple deterministic read-only tool for testing MCP calls.
struct EchoTool;

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }
    fn description(&self) -> &str {
        "Echoes back the msg argument."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": { "msg": { "type": "string" } },
            "required": ["msg"]
        })
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    async fn call(&self, input: Value, _ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let msg = input["msg"].as_str().unwrap_or("");
        Ok(ToolOutput::text(format!("echo:{msg}")))
    }
}

/// Cancellable/gated tool for testing interrupts and mid-turn steers.
struct GateTool {
    started: Arc<Notify>,
    release: Arc<Notify>,
    saw_cancel: Arc<AtomicUsize>,
}

#[async_trait]
impl Tool for GateTool {
    fn name(&self) -> &str {
        "gate"
    }
    fn description(&self) -> &str {
        "Waits until released or cancelled."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {}
        })
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    async fn call(&self, _input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        struct DropCheck {
            cancel: tokio_util::sync::CancellationToken,
            saw_cancel: Arc<AtomicUsize>,
            completed: bool,
        }
        impl Drop for DropCheck {
            fn drop(&mut self) {
                if !self.completed && self.cancel.is_cancelled() {
                    self.saw_cancel.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        let mut guard = DropCheck {
            cancel: ctx.cancel.clone(),
            saw_cancel: Arc::clone(&self.saw_cancel),
            completed: false,
        };
        self.started.notify_one();
        tokio::select! {
            _ = ctx.cancel.cancelled() => {
                guard.completed = true;
                self.saw_cancel.fetch_add(1, Ordering::SeqCst);
                Err(ToolError::Cancelled)
            }
            _ = self.release.notified() => {
                guard.completed = true;
                Ok(ToolOutput::text("gate-released"))
            }
        }
    }
}

async fn build_core(
    paths: Paths,
    config: Config,
    providers: ProviderRegistry,
    tools: ToolRegistry,
) -> Arc<Core> {
    paths.ensure_dirs().unwrap();
    let config = Arc::new(config);
    let tasks = TaskManager::new(paths.spool_dir(), config.exec.clone());
    let mcp = McpPool::new(BTreeMap::new(), Some(paths.mcp_cache_dir()), None);
    let plugins = Arc::new(
        pled_harness_plugin::PluginHost::load(&config.plugins, Arc::new(NullUiSink)).await,
    );
    let marketplace = Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
        Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
        paths.cache_dir.join("marketplace"),
        pled_harness_plugin::PluginHost::install_dir(&config.plugins),
        3600,
    ));
    let store = Store::open(&paths.db_file()).unwrap();
    let skills = Arc::new(pled_harness_skills::SkillRegistry::default());

    Core::new(CoreDeps {
        config,
        paths,
        providers: Arc::new(providers),
        tools,
        tasks,
        mcp,
        plugins,
        marketplace,
        store,
        app_version: "0.1.3-test".to_string(),
        skills,
    })
    .await
}

async fn wait_for_turn_end(
    events: &mut tokio::sync::broadcast::Receiver<(u64, Event)>,
) -> (TurnStop, Vec<Event>) {
    let mut collected = Vec::new();
    let stop = timeout(Duration::from_secs(10), async {
        loop {
            match events.recv().await {
                Ok((_, ev)) => {
                    let done = match &ev {
                        Event::TurnEnded { agent, stop, .. } if agent.is_main() => {
                            Some(stop.clone())
                        }
                        _ => None,
                    };
                    collected.push(ev);
                    if let Some(stop) = done {
                        return stop;
                    }
                }
                Err(err) => panic!("event stream failed while waiting for TurnEnded: {err}"),
            }
        }
    })
    .await
    .expect("timed out waiting for TurnEnded");
    (stop, collected)
}

async fn open_main_session(
    core: &Arc<Core>,
    cwd: &Path,
    route: ModelRoute,
    mode: Mode,
) -> SessionId {
    core.open_session(Attach::New {
        cwd: cwd.to_path_buf(),
        model: Some(route),
        effort: Some(Effort::Medium),
        mode: Some(mode),
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    })
    .await
    .expect("open session")
}

#[tokio::test]
async fn streamed_and_unstreamed_mcp_tools_pair_cleanly_and_socket_cleans_up() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let socket_seen = Arc::new(Mutex::new(None::<PathBuf>));
    let socket_seen_clone = Arc::clone(&socket_seen);

    transport.push_turn(move |spec, input, tx| async move {
        // The environment update of the first request rides after the user's text.
        assert!(input.text.starts_with("run tools"), "{}", input.text);
        let sock = socket_path_from_spec(&spec);
        *socket_seen_clone.lock().unwrap() = Some(sock.clone());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let sock_mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
            let dir_mode = std::fs::metadata(sock.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(sock_mode, 0o600, "MCP socket must be 0600");
            assert_eq!(dir_mode, 0o700, "MCP socket dir must be 0700");
        }

        // 1. Stream text + a streamed tool call with args delta.
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Running echo...".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("call_stream_1"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"msg":"hi","intent":"say hi"}"#.to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::ToolUse,
        })));

        // 2. Connect to the real Unix socket and invoke both the streamed call
        //    and a second unstreamed call.
        let mut mcp = McpSocketClient::connect(&sock).await;
        let listed = mcp.list_tools().await;
        assert!(
            listed.iter().any(|t| t["name"] == "echo"),
            "echo must be listed on MCP socket"
        );
        // Claude transport does NOT set antigravity/alwaysLoad.
        let echo_def = listed.iter().find(|t| t["name"] == "echo").unwrap();
        assert!(echo_def.get("_meta").is_none());

        let r1 = mcp
            .call_tool("echo", json!({ "msg": "hi", "intent": "say hi" }))
            .await;
        assert_eq!(r1["isError"], Value::Bool(false));
        assert!(
            r1["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("echo:hi")
        );

        // Unstreamed tool call: Pled Harness must synthesize CallId + ToolUse block.
        let r2 = mcp
            .call_tool("echo", json!({ "msg": "stealth", "intent": "unstreamed" }))
            .await;
        assert_eq!(r2["isError"], Value::Bool(false));
        assert!(
            r2["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("echo:stealth")
        );

        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "All done.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 42,
                output_tokens: 18,
                ..Usage::default()
            },
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    session
        .submit_user_message("run tools".to_string())
        .await
        .unwrap();

    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let agent = session.main_agent().unwrap();
    // Transcript: exactly 2 tool call cells (1 paired for call_stream_1, 1 synthesized), both Ok.
    let items = agent.transcript.lock().unwrap().tail.clone();
    let tool_cells: Vec<_> = items
        .iter()
        .filter_map(|it| match &it.kind {
            TranscriptKind::ToolCall {
                call_id,
                name,
                status,
                ..
            } => Some((call_id.clone(), name.clone(), *status)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tool_cells.len(),
        2,
        "expected exactly 1 paired + 1 synthesized tool cell, got {tool_cells:?}"
    );
    assert_eq!(tool_cells[0].0, CallId::new("call_stream_1"));
    assert_eq!(tool_cells[0].2, ToolStatus::Ok);
    assert_ne!(tool_cells[1].0, CallId::new("call_stream_1"));
    assert_eq!(tool_cells[1].2, ToolStatus::Ok);

    // History: every ToolUse is immediately followed by a matching ToolResult.
    let msgs = agent.history.lock().unwrap().for_model();
    let mut tool_use_ids = Vec::new();
    let mut tool_result_ids = Vec::new();
    for msg in &msgs {
        for block in &msg.content {
            match block {
                ContentBlock::ToolUse { id, .. } => tool_use_ids.push(id.clone()),
                ContentBlock::ToolResult { call_id, .. } => tool_result_ids.push(call_id.clone()),
                _ => {}
            }
        }
    }
    assert_eq!(tool_use_ids.len(), 2);
    assert_eq!(tool_use_ids, tool_result_ids);
    assert_eq!(tool_use_ids[0], CallId::new("call_stream_1"));

    // Closing the session closes the external session and deletes the MCP socket file.
    let sock = socket_seen
        .lock()
        .unwrap()
        .clone()
        .expect("socket recorded");
    assert!(sock.exists(), "socket should exist while session is open");
    core.close_session(&sid).await;
    assert_eq!(transport.closes(), 1);
    assert!(!sock.exists(), "MCP socket file must be removed on close");
}

#[tokio::test]
async fn antigravity_mcp_tools_advertise_always_load_meta() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, false);

    transport.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;
        let listed = mcp.list_tools().await;
        assert!(!listed.is_empty());
        for tool in &listed {
            assert_eq!(
                tool["_meta"]["antigravity/alwaysLoad"],
                Value::Bool(true),
                "antigravity tool {} missing alwaysLoad meta",
                tool["name"]
            );
        }
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "checked".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("hi".to_string())
        .await
        .unwrap();

    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
}

#[tokio::test]
async fn permission_prompt_round_trip_executes_write_tool_over_mcp_socket() {
    let temp = tempfile::tempdir().unwrap();
    let target_file = temp.path().join("hello.txt");
    let target_str = target_file.to_string_lossy().into_owned();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);

    transport.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;
        let res = mcp
            .call_tool(
                "write",
                json!({
                    "path": target_str,
                    "content": "approved content",
                    "intent": "create hello.txt"
                }),
            )
            .await;
        assert_eq!(
            res["isError"],
            Value::Bool(false),
            "expected approved write to succeed, got {res}"
        );
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Wrote file.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let tools = pled_harness_tools::builtin::builtin_tools(&WebConfig::default());

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    session
        .submit_user_message("write hello.txt".to_string())
        .await
        .unwrap();

    // Approve the PermissionRequested event as soon as it arrives.
    let mut saw_permission = false;
    let stop = timeout(Duration::from_secs(10), async {
        loop {
            match events.recv().await.unwrap().1 {
                Event::PermissionRequested(req) => {
                    assert_eq!(req.tool, "write");
                    saw_permission = true;
                    assert!(session.resolve_permission(
                        &req.id,
                        PermissionDecision::AllowOnce,
                        None,
                    ));
                }
                Event::TurnEnded { agent, stop, .. } if agent.is_main() => return stop,
                _ => {}
            }
        }
    })
    .await
    .expect("timed out waiting for permission + turn end");

    assert!(saw_permission, "write in Mode::Build must ask permission");
    assert_eq!(stop, TurnStop::Completed);
    assert_eq!(
        std::fs::read_to_string(&target_file).unwrap(),
        "approved content"
    );
}

#[tokio::test]
async fn interrupt_cancels_inflight_mcp_tool_calls_session_interrupt_and_keeps_partial_text() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let saw_cancel = Arc::new(AtomicUsize::new(0));

    let gate_tool = Arc::new(GateTool {
        started: Arc::clone(&started),
        release: Arc::clone(&release),
        saw_cancel: Arc::clone(&saw_cancel),
    });

    transport.push_turn(move |spec, _input, tx| async move {
        for event in [
            StreamEvent::Usage(Usage {
                input_tokens: 30,
                output_tokens: 5,
                ..Usage::default()
            }),
            StreamEvent::MessageEnd {
                stop: StopReason::ToolUse,
            },
            StreamEvent::MessageStart { model: None },
            StreamEvent::Usage(Usage {
                input_tokens: 40,
                ..Usage::default()
            }),
            StreamEvent::Usage(Usage {
                output_tokens: 2,
                ..Usage::default()
            }),
        ] {
            tx.send(Ok(TransportEvent::Stream(event))).unwrap();
        }
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "partial progress before block".to_string(),
        })));
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;
        // Blocks inside GateTool until cancelled.
        let _ = mcp.call_tool("gate", json!({ "intent": "wait" })).await;
        // EOF must not race the interrupt.
        tx.closed().await;
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(gate_tool);

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    let entered = started.notified();
    session
        .submit_user_message("block".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(60), entered)
        .await
        .expect("GateTool did not start");

    session.interrupt();
    let (stop, _) = wait_for_turn_end(&mut events).await;

    assert_eq!(stop, TurnStop::Interrupted);
    let (persisted, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!(requests, 2);
    for totals in [session.snapshot().usage, persisted] {
        assert_eq!((totals.input, totals.output, totals.turns), (70, 7, 1));
        assert_eq!(totals.unpriced_requests, 2);
    }
    assert!(
        transport.interrupts() >= 1,
        "TransportSession::interrupt must be called"
    );
    assert_eq!(
        saw_cancel.load(Ordering::SeqCst),
        1,
        "in-flight MCP tool call must observe cancellation"
    );
    let history = session
        .main_agent()
        .unwrap()
        .history
        .lock()
        .unwrap()
        .for_model();
    let assistant_text: String = history
        .iter()
        .filter(|m| m.role == Role::Assistant)
        .flat_map(|m| m.content.iter())
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        assistant_text.contains("partial progress before block"),
        "partial text must be preserved in history, got {assistant_text:?}"
    );
}

#[tokio::test]
async fn mid_turn_steer_runs_as_follow_up_inside_same_pled_turn() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let saw_cancel = Arc::new(AtomicUsize::new(0));

    let gate_tool = Arc::new(GateTool {
        started: Arc::clone(&started),
        release: Arc::clone(&release),
        saw_cancel,
    });

    // First send runs GateTool (during which the client queues a steer).
    transport.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;
        let res = mcp.call_tool("gate", json!({ "intent": "pause" })).await;
        assert_eq!(res["isError"], Value::Bool(false));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "first half".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 15,
                output_tokens: 5,
                ..Usage::default()
            },
        }));
    });
    // Second send in the same Pled Harness turn receives the steered user message.
    transport.push_text_turn(
        "steered reply",
        Usage {
            input_tokens: 20,
            output_tokens: 8,
            ..Usage::default()
        },
    );

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(gate_tool);

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    let entered = started.notified();
    session
        .submit_user_message("initial prompt".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(60), entered)
        .await
        .expect("GateTool did not start");

    // Submit a mid-turn steer while the tool is running, then release the tool.
    session
        .submit_user_message("steer me now".to_string())
        .await
        .unwrap();
    release.notify_one();

    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let turn_ends = collected
        .iter()
        .filter(|ev| matches!(ev, Event::TurnEnded { agent, .. } if agent.is_main()))
        .count();
    assert_eq!(
        turn_ends, 1,
        "steer must complete inside one Pled Harness turn"
    );

    let sends = transport.sends();
    assert_eq!(sends.len(), 2, "expected initial + follow-up send");
    assert!(
        sends[0].text.starts_with("initial prompt"),
        "{}",
        sends[0].text
    );
    assert!(
        sends[1].text.contains("steer me now"),
        "second send must deliver steer message, got {:?}",
        sends[1].text
    );
}

#[tokio::test]
async fn compaction_summarizes_silently_on_live_session_and_reseeds_next_turn() {
    let temp = tempfile::tempdir().unwrap();
    // Small context window (1000) + threshold 0.50 -> 800 input tokens triggers compaction.
    let transport = FakeTransport::new(CLAUDE_ID, 1_000, true);

    // Send 1 (normal user turn): reports high input_tokens to trigger auto compaction.
    transport.push_text_turn(
        "Here is a long detailed answer.",
        Usage {
            input_tokens: 800,
            output_tokens: 50,
            ..Usage::default()
        },
    );
    // Send 2: the silent summary has a total but no request boundaries.
    transport.push_turn(|_, _, tx| async move {
        tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: crate::compaction::compaction_tests::SUMMARY.replace(
                "keep going",
                "COMPACT_SUMMARY: user asked about alpha; decided beta.",
            ),
        })))
        .unwrap();
        tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 100,
                output_tokens: 20,
                ..Usage::default()
            },
        }))
        .unwrap();
    });
    // Send 3 (Turn 2 on a freshly reopened external session): normal reply.
    transport.push_text_turn(
        "Continued after compaction.",
        Usage {
            input_tokens: 50,
            output_tokens: 10,
            ..Usage::default()
        },
    );

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(0.50);

    let core = build_core(Paths::under(temp.path()), cfg, reg, ToolRegistry::new()).await;
    // Populate TransportProvider's cached model metadata (context_window = 1_000).
    core.providers()
        .get(CLAUDE_ID)
        .unwrap()
        .list_models()
        .await
        .unwrap();
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Turn 1 triggers auto-compaction on the live external session and resets it.
    session
        .submit_user_message(format!("explain alpha {}", "padding ".repeat(500)))
        .await
        .unwrap();
    let (stop1, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop1, TurnStop::Completed);

    assert_eq!(
        transport.opens().len(),
        1,
        "compaction must reuse the live external session before closing it"
    );
    assert_eq!(
        transport.closes(),
        1,
        "live external session must be closed after compaction"
    );
    assert_eq!(
        transport.sends().len(),
        2,
        "Turn 1 + silent compaction prompt on live session"
    );

    let (stored, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!((stored.input, stored.output, requests), (900, 70, 1));
    assert_eq!(stored.turns, 1);

    // Summary is stored in history, NOT emitted as a normal assistant transcript cell.
    let agent = session.main_agent().unwrap();
    let summary = agent
        .history
        .lock()
        .unwrap()
        .summary
        .clone()
        .unwrap_or_default();
    assert!(
        summary.contains("COMPACT_SUMMARY"),
        "expected compaction summary in history, got {summary:?}"
    );
    let transcript = agent.transcript.lock().unwrap().tail.clone();
    let leaked = transcript.iter().any(|it| match &it.kind {
        TranscriptKind::Assistant { text, .. } => text.contains("COMPACT_SUMMARY"),
        _ => false,
    });
    assert!(
        !leaked,
        "compaction summary must NOT appear as a normal assistant transcript cell"
    );

    // Turn 2 opens a fresh external session seeded with the compaction summary.
    session
        .submit_user_message("next question".to_string())
        .await
        .unwrap();
    let (stop2, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop2, TurnStop::Completed);

    let opens = transport.opens();
    assert_eq!(opens.len(), 2, "Turn 2 must open a fresh external session");
    assert!(opens[1].resume.is_none());
    let seed = opens[1].seed.as_deref().unwrap_or("");
    assert!(
        seed.contains("COMPACT_SUMMARY"),
        "fresh session after compaction must be seeded with summary, got {seed:?}"
    );
}

/// The freehand profile has no ceiling: the same turn that compacts above leaves the live
/// external session and the history alone, whatever `compaction_threshold` says.
#[tokio::test]
async fn freehand_does_not_compact_a_loop_transport_at_the_ceiling() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 1_000, true);
    transport.push_text_turn(
        "Here is a long detailed answer.",
        Usage {
            input_tokens: 800,
            output_tokens: 50,
            ..Usage::default()
        },
    );
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(0.50);
    for tier in pled_harness_types::ModelTier::ALL {
        cfg.profiles.tier_mut(tier).prompt = Some(pled_harness_types::PromptVariant::Freehand);
    }
    let core = build_core(Paths::under(temp.path()), cfg, reg, ToolRegistry::new()).await;
    core.providers()
        .get(CLAUDE_ID)
        .unwrap()
        .list_models()
        .await
        .unwrap();
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    let agent = session.main_agent().unwrap();
    assert!(crate::economy::is_freehand(&session, &agent));

    session
        .submit_user_message(format!("explain alpha {}", "padding ".repeat(500)))
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    assert_eq!(transport.sends().len(), 1, "no silent summary turn");
    assert_eq!(transport.closes(), 0, "the live session stays open");
    assert!(agent.history.lock().unwrap().summary.is_none());
}

#[tokio::test]
async fn silent_summary_uses_the_selected_model_even_on_the_same_transport() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 1_000, true);
    let usage = Usage {
        input_tokens: 800,
        output_tokens: 50,
        ..Usage::default()
    };
    transport.push_text_turn("First answer", usage);
    transport.push_text_turn(crate::compaction::compaction_tests::SUMMARY, usage);
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(transport.clone())));
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(0.50);
    cfg.context.compaction_model = Some(format!("{CLAUDE_ID}/model-b"));
    for (model, input_per_m) in [("model-a", 1.0), ("model-b", 3.0)] {
        cfg.pricing.insert(
            model.into(),
            pled_harness_types::Pricing {
                input_per_m,
                ..Default::default()
            },
        );
    }
    let core = build_core(Paths::under(temp.path()), cfg, reg, ToolRegistry::new()).await;
    core.providers()
        .get(CLAUDE_ID)
        .unwrap()
        .list_models()
        .await
        .unwrap();
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let mut events = core.subscribe(&sid).unwrap();
    session
        .submit_user_message(format!("explain alpha {}", "padding ".repeat(500)))
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    let opens = transport.opens();
    assert_eq!(
        opens
            .iter()
            .map(|spec| spec.model.as_str())
            .collect::<Vec<_>>(),
        ["model-a", "model-b"]
    );
    let (stored, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!((stored.input, stored.turns, requests), (1600, 1, 2));
    assert!((stored.cost_usd.unwrap() - 0.0032).abs() < 1e-12);
    assert_eq!(session.snapshot().usage.cost_usd, stored.cost_usd);
}

#[tokio::test]
async fn model_switch_covers_in_place_unsupported_cross_transport_and_api_interop() {
    let temp = tempfile::tempdir().unwrap();
    let transport_a = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let transport_b = FakeTransport::new(ANTIGRAVITY_ID, 200_000, false);
    let mock_api = Arc::new(MockProvider::new("mock-api"));

    // Turn 1 on Transport A (model-a): runs a tool call so history has ToolUse/ToolResult.
    transport_a.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;
        let _ = mcp
            .call_tool("echo", json!({ "msg": "seed-fact", "intent": "echo" }))
            .await;
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "A1 reply".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    // Turn 2 on Transport A (model-b): kept in place via set_model!
    transport_a.push_text_turn("A2 reply", Usage::default());
    // Turn 3 on mock API provider (+ optional background title-generation request).
    mock_api.push(MockResponse::Text("API reply".to_string()));
    mock_api.push(MockResponse::Text("Session Title".to_string()));
    // Turn 4 on Transport B (model-a): fresh seeded from history (including API reply).
    transport_b.push_text_turn("B1 reply", Usage::default());
    // Turn 5 on Transport B (model-b): set_model unsupported -> closes B1 & reseeds B2.
    transport_b.push_text_turn("B2 reply", Usage::default());
    // Turn 6 back to Transport A (model-a): closes B2 & seeds A with B's history.
    transport_a.push_text_turn("A3 reply", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport_a) as Arc<dyn LoopTransport>
    )));
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport_b) as Arc<dyn LoopTransport>
    )));
    reg.insert(Arc::clone(&mock_api) as Arc<dyn pled_harness_provider::Provider>);

    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Turn 1: A/model-a
    session
        .submit_user_message("turn 1".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport_a.opens().len(), 1);

    // Turn 2: A/model-b (in-place set_model supported -> NO reopen!)
    session
        .set_model(ModelRoute::new(CLAUDE_ID, "model-b"))
        .await
        .unwrap();
    session
        .submit_user_message("turn 2".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(
        transport_a.opens().len(),
        1,
        "in-place set_model must keep live session"
    );
    assert!(transport_a.set_models().iter().any(|(m, _)| m == "model-b"));

    // Turn 3: Switch to API provider -> closes A and passes complete history to MockProvider.
    session
        .set_model(ModelRoute::new("mock-api", "gpt-test"))
        .await
        .unwrap();
    session
        .submit_user_message("turn 3".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(
        transport_a.closes(),
        1,
        "switching to API must close transport A"
    );
    let api_reqs = mock_api.requests();
    assert!(!api_reqs.is_empty());
    let turn_req = api_reqs
        .iter()
        .find(|req| req.messages.len() > 2)
        .expect("API turn request carrying conversation history");
    let has_tool_use = turn_req.messages.iter().any(|m| {
        m.content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolUse { name, .. } if name == "echo"))
    });
    let has_tool_result = turn_req.messages.iter().any(|m| {
        m.content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolResult { content, .. } if content.contains("seed-fact")))
    });
    assert!(
        has_tool_use && has_tool_result,
        "API must see full tool history"
    );

    // Turn 4: API -> Transport B/model-a (opens fresh seeded with API reply)
    session
        .set_model(ModelRoute::new(ANTIGRAVITY_ID, "model-a"))
        .await
        .unwrap();
    session
        .submit_user_message("turn 4".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    let b_opens = transport_b.opens();
    assert_eq!(b_opens.len(), 1);
    assert!(
        b_opens[0]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("API reply"),
        "Transport B must be seeded with prior API reply"
    );

    // Turn 5: B/model-a -> B/model-b (set_model unsupported -> closes B1 & reseeds B2)
    session
        .set_model(ModelRoute::new(ANTIGRAVITY_ID, "model-b"))
        .await
        .unwrap();
    session
        .submit_user_message("turn 5".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport_b.closes(), 1);
    let b_opens = transport_b.opens();
    assert_eq!(b_opens.len(), 2);
    assert!(
        b_opens[1]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("B1 reply"),
        "reseeded B2 must include B1 reply"
    );

    // Turn 6: Transport B -> Transport A (closes B2 & seeds A)
    session
        .set_model(ModelRoute::new(CLAUDE_ID, "model-a"))
        .await
        .unwrap();
    session
        .submit_user_message("turn 6".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport_b.closes(), 2);
    let a_opens = transport_a.opens();
    assert_eq!(a_opens.len(), 2);
    assert!(
        a_opens[1]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("B2 reply"),
        "reopened A must be seeded with B2 reply"
    );
}

#[tokio::test]
async fn external_session_id_is_persisted_and_resumed_after_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);

    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::ExternalSessionId(
            "ext-sess-42".to_string(),
        )));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "remembered".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport.push_text_turn("resumed!", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));

    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("first".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);

    // Close session and reopen via Attach::Resume.
    core.close_session(&sid).await;
    let reopened = core
        .open_session(Attach::Resume {
            session: sid.clone(),
        })
        .await
        .expect("resume session");
    assert_eq!(reopened, sid);

    let mut events2 = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("second".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events2).await.0, TurnStop::Completed);

    let opens = transport.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[0].resume, None);
    assert_eq!(opens[1].resume.as_deref(), Some("ext-sess-42"));
    assert_eq!(opens[1].seed, None, "resumed session must not send seed");
}

#[tokio::test]
async fn rate_limit_and_eviction_events_are_forwarded() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);

    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::RateLimit(vec![RateWindow {
            id: "five_hour".to_string(),
            utilization: 0.72,
            resets_at: Some(1_800_000_000),
        }])));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "ok".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));

    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let mut global_rx = core.subscribe_global();

    // 1. Trigger eviction notice via ProviderRegistry -> global Event::TransportEvicted.
    core.providers().notify_transport_evicted(EvictNotice {
        transport: CLAUDE_ID.to_string(),
        external_id: Some("ext-1".to_string()),
        cap: 2,
    });
    let evicted = timeout(Duration::from_secs(2), async {
        loop {
            match global_rx.recv().await.unwrap().1 {
                Event::TransportEvicted { provider, cap } => return (provider, cap),
                _ => continue,
            }
        }
    })
    .await
    .expect("Event::TransportEvicted");
    assert_eq!(evicted, (CLAUDE_ID.to_string(), 2));

    // 2. Run turn that emits TransportEvent::RateLimit -> Event::TransportRateLimit.
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("quota check".to_string())
        .await
        .unwrap();
    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let rl = collected.into_iter().find_map(|ev| match ev {
        Event::TransportRateLimit { provider, windows } => Some((provider, windows)),
        _ => None,
    });
    let (provider, windows) = rl.expect("Event::TransportRateLimit emitted");
    assert_eq!(provider, CLAUDE_ID);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "five_hour");
    assert!((windows[0].utilization - 0.72).abs() < 1e-6);
    assert_eq!(windows[0].resets_at, Some(1_800_000_000));
}

// ---------------------------------------------------------------------------
// Review-finding regression tests (#1, #3, #5, #8, #11, #15)
// ---------------------------------------------------------------------------

struct SecondEchoTool;

#[async_trait]
impl Tool for SecondEchoTool {
    fn name(&self) -> &str {
        "echo2"
    }
    fn description(&self) -> &str {
        "second echo tool for tool-set change tests"
    }
    fn schema(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    async fn call(&self, _input: Value, _ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("echo2:ok"))
    }
}

fn stepped_pricing() -> pled_harness_types::Pricing {
    use pled_harness_types::{PriceStep, PriceSteps, Pricing};
    Pricing {
        input_per_m: 1.0,
        output_per_m: 2.0,
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 400,
            input_per_m: 3.0,
            output_per_m: 4.0,
            ..Default::default()
        }]),
        ..Default::default()
    }
}

#[tokio::test]
async fn incomplete_external_reports_keep_steps_but_only_add_unattributed_excess() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    for total in [
        Usage::default(),
        Usage {
            input_tokens: 650,
            output_tokens: 18,
            ..Usage::default()
        },
    ] {
        transport.push_turn(move |_, _, tx| async move {
            for event in [
                StreamEvent::MessageStart {
                    model: Some("model-a".into()),
                },
                StreamEvent::Usage(Usage {
                    input_tokens: 100,
                    cache_read_tokens: 10,
                    ..Usage::default()
                }),
                StreamEvent::Usage(Usage {
                    output_tokens: 3,
                    ..Usage::default()
                }),
                StreamEvent::Usage(Usage {
                    output_tokens: 7,
                    ..Usage::default()
                }),
                StreamEvent::MessageEnd {
                    stop: StopReason::ToolUse,
                },
                StreamEvent::MessageStart {
                    model: Some("model-b".into()),
                },
                StreamEvent::Usage(Usage {
                    input_tokens: 500,
                    output_tokens: 9,
                    ..Usage::default()
                }),
                StreamEvent::MessageEnd {
                    stop: StopReason::EndTurn,
                },
            ] {
                tx.send(Ok(TransportEvent::Stream(event))).unwrap();
            }
            tx.send(Ok(TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: total,
            }))
            .unwrap();
        });
    }
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(transport)));
    let mut config = Config::default();
    config.pricing.insert("model-a".into(), stepped_pricing());
    let core = build_core(Paths::under(temp.path()), config, reg, ToolRegistry::new()).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let mut events = core.subscribe(&sid).unwrap();
    for (prompt, input, output) in [("empty final", 600, 16), ("extra usage", 1250, 34)] {
        session.submit_user_message(prompt.into()).await.unwrap();
        assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
        let ui = session.snapshot().usage;
        assert_eq!(
            (ui.input, ui.output, ui.context_tokens),
            (input, output, 509)
        );
    }
    let (stored, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!((requests, stored.cache_read), (4, 20));
    core.close_session(&sid).await;
    core.open_session(Attach::Resume {
        session: sid.clone(),
    })
    .await
    .unwrap();
    let resumed = core.session(&sid).unwrap();
    for s in [&session, &resumed] {
        let usage = s.snapshot().usage;
        assert_eq!(usage.cache_read, 20);
        assert_eq!((usage.input, usage.output, usage.turns), (1250, 34, 2));
        // Two unpriced model-b requests and one unallocated, tiered remainder.
        assert_eq!(usage.unpriced_requests, 3);
        assert!((usage.cost_usd.unwrap() - 0.000228).abs() < 1e-12);
    }
}

/// Finding #1: multi-request turn uses the LAST per-request `StreamEvent::Usage`
/// for context snapshot & compaction (never the summed `TurnEnd.usage`), while
/// `TurnEnd.usage` is used for cost/accounting totals without double-counting.
#[tokio::test]
async fn multi_request_turn_uses_last_stream_usage_for_context_and_avoids_false_compaction() {
    let temp = tempfile::tempdir().unwrap();
    // Window 1_000, threshold 0.50 => compaction at >= 500 context tokens.
    let transport = FakeTransport::new(CLAUDE_ID, 1_000, true);

    transport.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        // Request 1: 350 input tokens (< 500) + tool call.
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::Usage(Usage {
            input_tokens: 350,
            output_tokens: 20,
            ..Usage::default()
        }))));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("call_req1"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"msg":"step1"}"#.to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::ToolUse,
        })));

        let mut mcp = McpSocketClient::connect(&sock).await;
        let _ = mcp.call_tool("echo", json!({ "msg": "step1" })).await;

        // Request 2: 420 input tokens (< 500), final text reply.
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Two-step answer.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::Usage(Usage {
            input_tokens: 420,
            output_tokens: 30,
            ..Usage::default()
        }))));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        })));
        // Whole-turn TurnEnd sums both requests: 350 + 420 = 770 (>= 500 threshold!).
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 770,
                output_tokens: 50,
                reasoning_tokens: 10,
                ..Usage::default()
            },
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(0.50);
    cfg.pricing.insert("model-a".into(), stepped_pricing());

    let core = build_core(Paths::under(temp.path()), cfg, reg, tools).await;
    core.providers()
        .get(CLAUDE_ID)
        .unwrap()
        .list_models()
        .await
        .unwrap();
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    session
        .submit_user_message("multi-step task".to_string())
        .await
        .unwrap();
    let (stop, observed) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    let steps: Vec<_> = observed
        .iter()
        .filter_map(|ev| match ev {
            Event::UsageUpdated(u) if u.turns == 0 => Some((u.input, u.output, u.reasoning)),
            _ => None,
        })
        .collect();
    assert_eq!(steps, [(350, 20, 0), (770, 50, 0), (770, 50, 10)]);
    let (db, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!((requests, db.input, db.output), (2, 770, 50));
    for usage in [session.snapshot().usage, db] {
        // 350 + 20*2 below the threshold; 420*3 + 30*4 above it.
        assert!((usage.cost_usd.unwrap() - 0.00177).abs() < 1e-12);
        assert_eq!(
            usage.reasoning, 10,
            "the final breakdown isn't another charge"
        );
        assert_eq!(usage.unpriced_requests, 0);
    }

    // Must NOT have compacted from the 770 whole-turn sum.
    assert_eq!(
        transport.closes(),
        0,
        "multi-request sum must not trigger auto-compaction"
    );
    assert_eq!(transport.sends().len(), 1);
    let agent = session.main_agent().unwrap();
    assert!(agent.history.lock().unwrap().summary.is_none());

    // Context snapshot reflects the LAST per-request usage (420 + 30 = 450).
    assert_eq!(agent.observed_prompt_tokens(), Some(420));
    assert_eq!(agent.context_tokens(), 450);

    // Session accounting totals use the whole-turn TurnEnd sum (770/50), without
    // double-counting the live stream meter.
    let totals = session.usage.read().unwrap().clone();
    assert_eq!(totals.input, 770);
    assert_eq!(totals.output, 50);
    assert_eq!(totals.context_tokens, 450);
}

/// Finding #1 fallback: if a transport emits NO per-request `StreamEvent::Usage`,
/// accounting still records `TurnEnd.usage`, while auto-compaction does NOT fire
/// from the summed `TurnEnd.usage`.
#[tokio::test]
async fn turn_without_per_request_usage_does_not_compact_from_summed_turn_end() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 1_000, true);

    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Short answer.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        })));
        // High summed TurnEnd without any per-request StreamEvent::Usage.
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 900,
                output_tokens: 40,
                ..Usage::default()
            },
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut cfg = Config::default();
    cfg.context.compaction_threshold = Some(0.50);
    cfg.pricing.insert("model-a".into(), stepped_pricing());

    let core = build_core(Paths::under(temp.path()), cfg, reg, ToolRegistry::new()).await;
    core.providers()
        .get(CLAUDE_ID)
        .unwrap()
        .list_models()
        .await
        .unwrap();
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    session.submit_user_message("hi".to_string()).await.unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    assert_eq!(
        transport.closes(),
        0,
        "summed TurnEnd.usage without per-request usage must not trigger compaction"
    );
    let agent = session.main_agent().unwrap();
    assert!(agent.history.lock().unwrap().summary.is_none());
    assert_eq!(agent.observed_prompt_tokens(), None);

    let totals = session.usage.read().unwrap().clone();
    assert_eq!(totals.input, 900);
    assert_eq!(totals.output, 40);
    assert!(totals.context_tokens < 500);
    assert_eq!(totals.cost_usd, None);
    let (stored, requests) = session.store.usage_with_requests(&sid).await.unwrap();
    assert_eq!(stored.cost_usd, None);
    assert_eq!((stored.input, stored.output), (900, 40));
    assert_eq!(requests, 0, "the CLI supplied no request breakdown");
}

/// Finding #3: switching model/effort while an external turn is running does not
/// kill the turn; the pending switch is applied in `ensure_external_session`
/// before the next `send` (in-place `set_model`, or close + reseed if unsupported).
#[tokio::test]
async fn mid_turn_model_and_effort_switch_defers_without_killing_running_turn() {
    let temp = tempfile::tempdir().unwrap();
    let transport_inplace = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let transport_reseed = FakeTransport::new(ANTIGRAVITY_ID, 200_000, false);

    // --- Subcase A: same transport supporting in-place set_model ---
    let started_a = Arc::new(Notify::new());
    let release_a = Arc::new(Notify::new());
    let started_a_tx = Arc::clone(&started_a);
    let release_a_rx = Arc::clone(&release_a);
    transport_inplace.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "working...".to_string(),
        })));
        started_a_tx.notify_one();
        release_a_rx.notified().await;
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "done-a1".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport_inplace.push_text_turn("done-a2", Usage::default());

    // --- Subcase B: transport where set_model is unsupported (must reseed next turn) ---
    let started_b = Arc::new(Notify::new());
    let release_b = Arc::new(Notify::new());
    let started_b_tx = Arc::clone(&started_b);
    let release_b_rx = Arc::clone(&release_b);
    transport_reseed.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "b1-body".to_string(),
        })));
        started_b_tx.notify_one();
        release_b_rx.notified().await;
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport_reseed.push_text_turn("b2-body", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport_inplace) as Arc<dyn LoopTransport>,
    )));
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport_reseed) as Arc<dyn LoopTransport>,
    )));

    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Start Turn 1 on claude-sub/model-a and wait until stream is live.
    session
        .submit_user_message("turn a1".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(60), started_a.notified())
        .await
        .expect("turn a1 started");

    // Switch model AND effort mid-turn.
    session
        .set_model(ModelRoute::new(CLAUDE_ID, "model-b"))
        .await
        .unwrap();
    session.set_effort(Effort::High).await;

    assert_eq!(
        transport_inplace.interrupts(),
        0,
        "must not interrupt live turn"
    );
    assert_eq!(transport_inplace.closes(), 0, "must not close live session");
    assert!(
        transport_inplace.set_models().is_empty(),
        "set_model must be deferred until after running turn"
    );

    // Let Turn 1 finish cleanly.
    release_a.notify_one();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);

    // Turn 2 applies the pending model/effort in place before send().
    session
        .submit_user_message("turn a2".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(
        transport_inplace.opens().len(),
        1,
        "must reuse live session"
    );
    assert_eq!(transport_inplace.closes(), 0);
    assert_eq!(
        transport_inplace.set_models(),
        vec![("model-b".to_string(), Some(Effort::High))]
    );

    // Move to transport_reseed (antigravity/model-a) while idle, run Turn 3.
    session
        .set_model(ModelRoute::new(ANTIGRAVITY_ID, "model-a"))
        .await
        .unwrap();
    session
        .submit_user_message("turn b1".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(60), started_b.notified())
        .await
        .expect("turn b1 started");

    // Switch to model-b mid-turn on unsupported transport: must NOT kill Turn 3!
    session
        .set_model(ModelRoute::new(ANTIGRAVITY_ID, "model-b"))
        .await
        .unwrap();
    assert_eq!(
        transport_reseed.closes(),
        0,
        "must not close running session"
    );
    assert_eq!(transport_reseed.interrupts(), 0);

    release_b.notify_one();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport_reseed.closes(), 0);

    // Turn 4 attempts set_model -> Unsupported -> closes + reseeds model-b.
    session
        .submit_user_message("turn b2".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport_reseed.closes(), 1);
    let b_opens = transport_reseed.opens();
    assert_eq!(b_opens.len(), 2);
    assert_eq!(b_opens[1].model, "model-b");
    assert!(
        b_opens[1].seed.as_deref().unwrap_or("").contains("b1-body"),
        "reseeded session must contain prior turn reply"
    );
}

/// Finding #5 (state change): a mode/plan change reuses the live external session and
/// reaches it as a bounded `<state_update>` user message after the next one; unchanged
/// subsequent turns omit it.
#[tokio::test]
async fn mode_and_plan_changes_arrive_as_a_bounded_state_update_without_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    transport.push_text_turn("reply 1", Usage::default());
    transport.push_text_turn("reply 2", Usage::default());
    transport.push_text_turn("reply 3", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));

    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Turn 1: Build mode.
    session
        .submit_user_message("first msg".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport.opens().len(), 1);
    let send1 = &transport.sends()[0].text;
    assert!(send1.starts_with("first msg"), "{send1:?}");
    assert!(send1.contains("Working directory: "), "{send1:?}");

    // Switch Mode::Build -> Mode::Plan and write a huge plan item (> CONTEXT_UPDATE_CAP)
    // to verify boundedness. Neither lives in the dynamic prompt any more: they reach
    // the CLI as a `<state_update>` user message after the user's own.
    session.set_mode(Mode::Plan);
    session.set_plan(pled_harness_types::Plan {
        version: 1,
        items: vec![pled_harness_types::PlanItem {
            id: "p1".to_string(),
            content: "X".repeat(super::super::external_helpers::CONTEXT_UPDATE_CAP * 2),
            status: pled_harness_types::PlanStatus::Active,
            progress: Some(10),
        }],
    });

    // Turn 2: reuses the SAME external session; the change rides after the message.
    session
        .submit_user_message("second msg".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport.opens().len(), 1, "state change must not reopen");
    assert_eq!(transport.closes(), 0);

    let send2 = &transport.sends()[1].text;
    assert!(
        send2.starts_with("second msg"),
        "the user's message comes first, got {send2:?}"
    );
    assert!(send2.contains("<state_update>"), "{send2:?}");
    assert!(send2.contains("Mode: plan."), "must include changed mode");
    assert!(
        send2.len() <= super::super::external_helpers::CONTEXT_UPDATE_CAP + 512,
        "the update must be bounded, got {} bytes",
        send2.len()
    );

    // Turn 3: no dynamic prompt change -> plain user message without prefix.
    session
        .submit_user_message("third msg".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport.opens().len(), 1);
    assert_eq!(transport.sends()[2].text, "third msg");
}

/// Finding #5 (stable prompt / tool-set change): changing the tool set or the
/// stable system prompt closes the live external session, clears its persisted
/// id, and opens a fresh seeded session.
#[tokio::test]
async fn tool_set_and_stable_prompt_changes_close_and_reseed_external_session() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::ExternalSessionId("ext-v1".to_string())));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "turn-1-answer".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport.push_text_turn("turn-2-answer", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Turn 1 opens with `[echo]` and persists `ext-v1`.
    session
        .submit_user_message("turn 1".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport.opens().len(), 1);
    assert_eq!(transport.opens()[0].mcp.tools, vec!["echo".to_string()]);

    // Add a second tool to the agent's registry -> stable hash changes!
    let agent = session.main_agent().unwrap();
    agent
        .tools
        .write()
        .unwrap()
        .register(Arc::new(SecondEchoTool));

    // Turn 2 must close the old session, NOT resume `ext-v1`, and reseed with both tools.
    session
        .submit_user_message("turn 2".to_string())
        .await
        .unwrap();
    assert_eq!(wait_for_turn_end(&mut events).await.0, TurnStop::Completed);
    assert_eq!(transport.closes(), 1, "tool change must close old session");
    let opens = transport.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[1].resume, None, "must not resume stale external id");
    assert!(
        opens[1]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("turn-1-answer"),
        "reseeded session must carry prior turn answer"
    );
    assert!(opens[1].mcp.tools.iter().any(|t| t == "echo"));
    assert!(opens[1].mcp.tools.iter().any(|t| t == "echo2"));

    // Directly test stable system prompt change via `ensure_external_session`.
    let provider = session
        .providers
        .resolve(&ModelRoute::new(CLAUDE_ID, "model-a"))
        .await
        .unwrap();
    let cancel = tokio_util::sync::CancellationToken::new();
    let defs = agent.tools.read().unwrap().definitions();
    let outcome = super::super::external_open::ensure_external_session(
        &session,
        &agent,
        &cancel,
        provider.as_ref(),
        &(Arc::clone(&transport) as Arc<dyn LoopTransport>),
        &ModelRoute::new(CLAUDE_ID, "model-a"),
        Effort::Medium,
        "MODIFIED STABLE PROMPT",
        "## Environment\n- Mode: build\n",
        &defs,
        None,
    )
    .await;
    assert!(matches!(
        outcome,
        super::super::external_open::EnsureOutcome::Ready(_)
    ));
    assert_eq!(
        transport.closes(),
        2,
        "stable prompt change must close and reopen external session"
    );
    assert_eq!(transport.opens().len(), 3);
    assert_eq!(transport.opens()[2].system.stable, "MODIFIED STABLE PROMPT");
}

/// Finding #8: MCP `tools/call` arriving before the stream's `ToolCallStart`
/// (Antigravity race) is remembered and adopted by the late `ToolCallStart`/args
/// instead of creating a duplicate transcript cell or dangling `ToolUse`.
/// Tests stream-first, MCP-first with matching args, MCP-first without args,
/// and same-name calls with different args.
#[tokio::test]
async fn mcp_and_stream_tool_call_race_orders_avoid_duplicate_cells_and_dangling_tool_use() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, false);
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    let mut cells = events.resubscribe();

    async fn wait_for_cell(
        events: &mut tokio::sync::broadcast::Receiver<(u64, Event)>,
        expected: &str,
    ) {
        loop {
            if let Event::ItemAdded(item) = events.recv().await.unwrap().1
                && let TranscriptKind::ToolCall { call_id, .. } = &item.kind
                && call_id.as_str() == expected
            {
                return;
            }
        }
    }

    transport.push_turn(move |spec, _input, tx| async move {
        let sock = socket_path_from_spec(&spec);
        let mut mcp = McpSocketClient::connect(&sock).await;

        // 1. Order A (stream first -> MCP second): normal pairing.
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("stream_first_1"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"msg":"order-a"}"#.to_string(),
        })));
        wait_for_cell(&mut cells, "stream_first_1").await;
        let r_a = mcp.call_tool("echo", json!({ "msg": "order-a" })).await;
        assert_eq!(r_a["isError"], Value::Bool(false));

        // 2. Order B (MCP first -> late stream ToolCallStart + matching args): adopts!
        let r_b = mcp
            .call_tool("echo", json!({ "msg": "race-with-args" }))
            .await;
        assert_eq!(r_b["isError"], Value::Bool(false));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 1,
            id: CallId::new("late_stream_with_args"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 1,
            delta: r#"{"msg":"race-with-args"}"#.to_string(),
        })));

        // 3. Order C (MCP first -> late stream ToolCallStart WITHOUT args): adopts at commit!
        let r_c = mcp
            .call_tool("echo", json!({ "msg": "race-no-args" }))
            .await;
        assert_eq!(r_c["isError"], Value::Bool(false));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 2,
            id: CallId::new("late_stream_no_args"),
            name: "echo".to_string(),
        })));

        // 4. Order D (MCP call D1 first, then stream starts DIFFERENT call D2 with
        //    different args, then stream sends late D1, then MCP runs D2): both distinct!
        let r_d1 = mcp.call_tool("echo", json!({ "msg": "d1" })).await;
        assert_eq!(r_d1["isError"], Value::Bool(false));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 3,
            id: CallId::new("stream_d2"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 3,
            delta: r#"{"msg":"d2"}"#.to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 4,
            id: CallId::new("late_stream_d1"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 4,
            delta: r#"{"msg":"d1"}"#.to_string(),
        })));
        wait_for_cell(&mut cells, "stream_d2").await;
        let r_d2 = mcp.call_tool("echo", json!({ "msg": "d2" })).await;
        assert_eq!(r_d2["isError"], Value::Bool(false));

        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "All 5 calls finished.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    session
        .submit_user_message("run race".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let agent = session.main_agent().unwrap();
    // Exactly 5 tool cells (order-a, race-with-args, race-no-args, d1, d2) — all Ok!
    let items = agent.transcript.lock().unwrap().tail.clone();
    let tool_cells: Vec<_> = items
        .iter()
        .filter_map(|it| match &it.kind {
            TranscriptKind::ToolCall {
                call_id,
                name,
                status,
                ..
            } => Some((call_id.clone(), name.clone(), *status)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tool_cells.len(),
        5,
        "expected exactly 5 tool cells with zero duplicates, got {tool_cells:?}"
    );
    assert!(
        tool_cells
            .iter()
            .all(|(_, _, status)| *status == ToolStatus::Ok),
        "every tool cell must complete Ok (no dangling Error stubs), got {tool_cells:?}"
    );
    assert!(
        tool_cells
            .iter()
            .any(|(id, _, _)| id == &CallId::new("stream_first_1")),
        "stream-first call keeps its streamed id"
    );
    assert!(
        tool_cells
            .iter()
            .any(|(id, _, _)| id == &CallId::new("stream_d2")),
        "distinct-args streamed call must be promoted and paired"
    );

    // History: every ToolUse has a matching ToolResult (all non-error, exact 1:1).
    let msgs = agent.history.lock().unwrap().for_model();
    let mut tool_use_ids = Vec::new();
    let mut tool_result_ids = Vec::new();
    for msg in &msgs {
        for block in &msg.content {
            match block {
                ContentBlock::ToolUse { id, .. } => tool_use_ids.push(id.clone()),
                ContentBlock::ToolResult {
                    call_id, is_error, ..
                } => {
                    assert!(!*is_error, "no tool result should be an interrupted stub");
                    tool_result_ids.push(call_id.clone());
                }
                _ => {}
            }
        }
    }
    assert_eq!(tool_use_ids.len(), 5);
    assert_eq!(tool_use_ids, tool_result_ids);
}

/// Finding #11: `TransportToolServer` holds `Weak<Agent>` so dropping the `Agent`
/// without calling `close_external_session` still drops the agent (no ref cycle),
/// removes the MCP Unix socket, stops the accept task, and closes the transport session.
#[tokio::test]
async fn dropping_agent_without_close_external_session_releases_endpoint_and_session() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));

    let agent = Arc::new(crate::agent::Agent::new(
        pled_harness_types::AgentId::main(),
        pled_harness_types::AgentInfo {
            id: pled_harness_types::AgentId::main(),
            name: "main".to_string(),
            kind: pled_harness_types::AgentKind::Main,
            status: pled_harness_types::AgentStatus::Idle,
            activity: None,
            started_at_ms: pled_harness_types::now_ms(),
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model: ModelRoute::new(CLAUDE_ID, "model-a"),
            effort: Effort::Medium,
            parent: None,
            summary: None,
            error: None,
        },
        crate::agent::History::default(),
        tools,
        50,
        None,
    ));

    let defs = agent.tools.read().unwrap().definitions();
    let mcp = crate::transport_mcp::TransportMcpEndpoint::start(CLAUDE_ID, defs)
        .expect("start MCP endpoint");
    let socket_path = mcp.socket_path().to_path_buf();
    assert!(socket_path.exists());

    // Confirm the accept task is live and serves the agent's tools.
    {
        let mut client = McpSocketClient::connect(&socket_path).await;
        let listed = client.list_tools().await;
        assert!(listed.iter().any(|t| t["name"] == "echo"));
    }

    let ext_session: Arc<dyn TransportSession> = Arc::from(
        transport
            .open(SessionSpec {
                cwd: temp.path().to_path_buf(),
                model: "model-a".to_string(),
                effort: Some(Effort::Medium),
                system: pled_harness_transport::SystemPrompt::default(),
                mcp: pled_harness_transport::McpServerSpec {
                    command: PathBuf::from("pled"),
                    args: vec![
                        "mcp-bridge".to_string(),
                        "--socket".to_string(),
                        socket_path.to_string_lossy().into_owned(),
                    ],
                    tools: vec!["echo".to_string()],
                    http: None,
                },
                native_web_search: false,
                resume: None,
                fork_from: None,
                seed: None,
            })
            .await
            .unwrap(),
    );

    *agent.external.lock().await = Some(crate::agent::external::ExternalState::new(
        CLAUDE_ID.to_string(),
        ext_session,
        mcp,
        "model-a".to_string(),
        Effort::Medium,
        0,
        0,
        Vec::new(),
        crate::agent::external::SentUserSeqs::default(),
    ));

    let weak_agent = Arc::downgrade(&agent);
    // Drop `agent` directly WITHOUT calling `close_external_session`.
    drop(agent);

    assert!(
        weak_agent.upgrade().is_none(),
        "Agent must drop cleanly without a reference cycle through TransportToolServer"
    );
    assert!(
        !socket_path.exists(),
        "MCP socket file must be removed when Agent drops"
    );
    assert!(
        ipc::connect(&Endpoint::new(&socket_path)).await.is_err(),
        "accept loop must no longer accept connections after Agent drop"
    );

    transport.wait_for_close().await;
    assert_eq!(transport.closes(), 1);
}

/// Finding #15: if a turn is cancelled while `transport.open` is in flight and
/// the transport finishes creating a session anyway, Pled Harness closes the session
/// and shuts down the MCP endpoint instead of leaking it.
#[tokio::test]
async fn cancelled_transport_open_closes_created_session_without_leak() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, false);
    let open_entered = Arc::new(Notify::new());
    let open_release = Arc::new(Notify::new());
    transport.set_open_gate(Arc::clone(&open_entered), Arc::clone(&open_release));

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));

    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();

    // Start a turn -> blocks inside `FakeTransport::open`.
    session
        .submit_user_message("open race".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(60), open_entered.notified())
        .await
        .expect("entered transport.open");

    let opens = transport.opens();
    assert_eq!(opens.len(), 1);
    let socket_path = socket_path_from_spec(&opens[0]);

    // Cancel the turn while `transport.open` is in flight.
    let agent = session.main_agent().unwrap();
    session.interrupt();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Interrupted);

    // MCP socket is already shut down and no session is installed on the agent.
    assert!(
        !socket_path.exists(),
        "MCP socket must be cleaned up on cancel"
    );
    assert!(agent.external.lock().await.is_none());

    // Now let the in-flight `transport.open` finish returning its newly created session.
    open_release.notify_one();

    // Cleanup task must close the returned session so nothing leaks.
    transport.wait_for_close().await;
    assert_eq!(transport.closes(), 1);
}

/// Runs one scripted turn on `transport_id` and returns its `RequestThroughput` events.
async fn throughput_of_turn<F, Fut>(transport_id: &'static str, script: F) -> Vec<(u64, u64)>
where
    F: FnOnce(
            SessionSpec,
            UserInput,
            mpsc::UnboundedSender<Result<TransportEvent, TransportError>>,
        ) -> Fut
        + Send
        + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(transport_id, 200_000, true);
    transport.push_turn(script);
    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(transport_id, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    session.submit_user_message("hi".to_string()).await.unwrap();
    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    collected
        .into_iter()
        .filter_map(|ev| match ev {
            Event::RequestThroughput {
                output_tokens,
                stream_ms,
                ..
            } => Some((output_tokens, stream_ms)),
            _ => None,
        })
        .collect()
}

fn text(text: &str) -> Result<TransportEvent, TransportError> {
    Ok(TransportEvent::Stream(StreamEvent::TextDelta {
        text: text.to_string(),
    }))
}

/// A transport with message bounds is timed per message, from its first output
/// to its end; the wait before the first output is latency, not speed.
#[tokio::test]
async fn message_bounded_transport_reports_speed_per_message() {
    let samples = throughput_of_turn(CLAUDE_ID, |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageStart {
            model: None,
        })));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = tx.send(text("Hello "));
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = tx.send(text("world."));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::Usage(Usage {
            input_tokens: 100,
            output_tokens: 30,
            ..Usage::default()
        }))));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 100,
                output_tokens: 30,
                ..Usage::default()
            },
        }));
    })
    .await;
    assert_eq!(samples.len(), 1, "one message, one sample: {samples:?}");
    let (tokens, ms) = samples[0];
    assert_eq!(tokens, 30);
    assert!((180..450).contains(&ms), "streaming time only, got {ms} ms");
}

/// A transport that reports only the send's total (Antigravity) is timed over its
/// output spans: the time between a tool call and the next output is left out.
#[tokio::test]
async fn total_only_transport_times_output_spans_without_tool_gaps() {
    let samples = throughput_of_turn(ANTIGRAVITY_ID, |_spec, _input, tx| async move {
        let _ = tx.send(text("Looking "));
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("call_span"),
            name: "echo".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"msg":"x"}"#.to_string(),
        })));
        // The tool runs and the next request waits for its first token.
        tokio::time::sleep(Duration::from_millis(600)).await;
        let _ = tx.send(text("Done "));
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = tx.send(text("now."));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage {
                input_tokens: 100,
                output_tokens: 40,
                ..Usage::default()
            },
        }));
    })
    .await;
    assert_eq!(
        samples.len(),
        1,
        "the send's total, one sample: {samples:?}"
    );
    let (tokens, ms) = samples[0];
    assert_eq!(tokens, 40);
    assert!(
        (360..750).contains(&ms),
        "two spans without the gap, got {ms} ms"
    );
}

/// Waits on `rx` for the main agent's `AgentUpdated` carrying `activity`.
async fn wait_for_activity(
    rx: &mut tokio::sync::broadcast::Receiver<(u64, Event)>,
    activity: &str,
) {
    timeout(Duration::from_secs(10), async {
        loop {
            if let Ok((_, Event::AgentUpdated(info))) = rx.recv().await
                && info.id.is_main()
                && info.activity.as_deref() == Some(activity)
            {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for activity {activity:?}"));
}

/// The rail's status line follows what a loop-transport agent does: `writing` while
/// its model streams prose, `preparing <tool>` while it streams a call, the call's
/// title while the MCP call runs, `thinking` while the CLI waits on its model again.
/// It used to read `thinking` for the whole turn except the instant a tool ran.
#[tokio::test]
async fn loop_transport_activity_follows_stream_and_mcp_calls() {
    use pled_harness_types::AgentStatus;

    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(CLAUDE_ID, 200_000, true);
    type Probe = Arc<Mutex<Option<tokio::sync::broadcast::Receiver<(u64, Event)>>>>;
    let probe: Probe = Arc::new(Mutex::new(None));
    let probe_in_turn = Arc::clone(&probe);

    transport.push_turn(move |spec, _input, tx| async move {
        let mut rx = probe_in_turn.lock().unwrap().take().expect("probe set");
        let sock = socket_path_from_spec(&spec);
        let send = |event| {
            let _ = tx.send(Ok(TransportEvent::Stream(event)));
        };
        send(StreamEvent::ReasoningDelta {
            text: "hmm".to_string(),
        });
        send(StreamEvent::TextDelta {
            text: "Running ".to_string(),
        });
        send(StreamEvent::TextDelta {
            text: "echo...".to_string(),
        });
        wait_for_activity(&mut rx, "writing").await;
        send(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("call_activity_1"),
            name: "echo".to_string(),
        });
        send(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"msg":"hi"}"#.to_string(),
        });
        send(StreamEvent::MessageEnd {
            stop: StopReason::ToolUse,
        });
        // The MCP call must not race the stream loop's view of the call.
        wait_for_activity(&mut rx, "preparing echo").await;

        let mut mcp = McpSocketClient::connect(&sock).await;
        let result = mcp.call_tool("echo", json!({ "msg": "hi" })).await;
        assert_eq!(result["isError"], Value::Bool(false));

        send(StreamEvent::TextDelta {
            text: "Done.".to_string(),
        });
        send(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        });
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));
    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    *probe.lock().unwrap() = Some(core.subscribe(&sid).unwrap());
    let session = core.session(&sid).unwrap();
    session
        .submit_user_message("run echo".to_string())
        .await
        .unwrap();

    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let updates: Vec<(AgentStatus, Option<String>)> = collected
        .iter()
        .filter_map(|event| match event {
            Event::AgentUpdated(info) if info.id.is_main() => {
                Some((info.status, info.activity.clone()))
            }
            _ => None,
        })
        .collect();
    // Usage updates re-send the current state; only the changes matter here.
    let mut changes = updates.clone();
    changes.dedup();
    let live = |s: &str| (AgentStatus::Thinking, Some(s.to_string()));
    assert_eq!(
        changes,
        vec![
            live("thinking"),
            live("writing"),
            live("preparing echo"),
            (AgentStatus::RunningTool, Some("echo hi".to_string())),
            live("thinking"),
            live("writing"),
            (AgentStatus::Idle, None),
        ],
        "all updates: {updates:?}"
    );
    core.close_session(&sid).await;
}

struct FakeWebSearchTool;

#[async_trait]
impl Tool for FakeWebSearchTool {
    fn name(&self) -> &str {
        "websearch"
    }

    fn description(&self) -> &str {
        "Fake websearch"
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": { "query": { "type": "string" } },
            "required": ["query"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Network
    }

    async fn call(&self, _input: Value, _ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("pled websearch"))
    }
}

fn fake_transport_with_native_search(id: &str, native_tool: &'static str) -> Arc<FakeTransport> {
    let base = FakeTransport::new(id, 200_000, true);
    Arc::new(FakeTransport {
        id: base.id.clone(),
        models: base.models.clone(),
        supports_set_model: base.supports_set_model,
        supports_mid_turn_steer: base.supports_mid_turn_steer,
        initial_external_id: base.initial_external_id.clone(),
        native_web_search_tool: Some(native_tool),
        state: Arc::clone(&base.state),
    })
}

#[tokio::test]
async fn native_web_search_drops_pled_websearch_and_updates_dynamic_note() {
    let temp = tempfile::tempdir().unwrap();
    let transport = fake_transport_with_native_search(ANTIGRAVITY_ID, "search_web");
    transport.push_text_turn("done", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));
    tools.register(Arc::new(FakeWebSearchTool));
    let core = build_core(Paths::under(temp.path()), Config::default(), reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("search something".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let opens = transport.opens();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].native_web_search);
    assert!(!opens[0].mcp.tools.iter().any(|t| t == "websearch"));
    assert!(
        opens[0].system.dynamic.contains("native `search_web` tool"),
        "dynamic prompt missing native note:\n{}",
        opens[0].system.dynamic
    );
    core.close_session(&sid).await;
}

#[tokio::test]
async fn native_web_search_disabled_in_config_keeps_pled_websearch() {
    let temp = tempfile::tempdir().unwrap();
    let transport = fake_transport_with_native_search(ANTIGRAVITY_ID, "search_web");
    transport.push_text_turn("done", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(EchoTool));
    tools.register(Arc::new(FakeWebSearchTool));
    let mut cfg = Config::default();
    cfg.transports.antigravity.native_web_search = false;
    let core = build_core(Paths::under(temp.path()), cfg, reg, tools).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("search something".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let opens = transport.opens();
    assert_eq!(opens.len(), 1);
    assert!(!opens[0].native_web_search);
    assert!(
        opens[0]
            .mcp
            .tools
            .iter()
            .any(|t| t == "websearch" || t == "tool")
    );
    core.close_session(&sid).await;
}

#[tokio::test]
async fn native_tool_result_without_message_end_commits_cleanly() {
    let temp = tempfile::tempdir().unwrap();
    let transport = fake_transport_with_native_search(ANTIGRAVITY_ID, "search_web");
    transport.push_turn(|_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("nat_agy_1"),
            name: "search_web".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"query":"rust"}"#.to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::NativeToolResult {
            call_id: CallId::new("nat_agy_1"),
            output: "Rust website".to_string(),
            is_error: false,
        }));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Found it.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    session
        .submit_user_message("find rust".to_string())
        .await
        .unwrap();
    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let agent = session.main_agent().unwrap();
    let history = agent.history.lock().unwrap().messages.clone();
    assert!(history.iter().any(|m| {
        m.content.iter().any(|b| {
            matches!(
                b,
                ContentBlock::ToolUse { id, name, .. }
                    if id.as_str() == "nat_agy_1" && name == "search_web"
            )
        })
    }));
    assert!(history.iter().any(|m| {
        m.content.iter().any(|b| {
            matches!(
                b,
                ContentBlock::ToolResult { call_id, content, is_error }
                    if call_id.as_str() == "nat_agy_1" && content == "Rust website" && !is_error
            )
        })
    }));
    let ok_cell = collected.iter().any(|ev| {
        matches!(
            ev,
            Event::ItemUpdated(item)
                if matches!(
                    &item.kind,
                    TranscriptKind::ToolCall { call_id, status, preview, .. }
                        if call_id.as_str() == "nat_agy_1"
                            && *status == ToolStatus::Ok
                            && preview == "Rust website"
                )
        )
    });
    assert!(ok_cell, "expected Ok ToolCall cell, got: {collected:?}");

    let inspected = crate::tool_inspection::get_tool_call_details(
        &session,
        &agent.id(),
        &CallId::new("nat_agy_1"),
    )
    .await
    .expect("tool inspection saved");
    assert_eq!(inspected.name, "search_web");
    assert_eq!(inspected.result.as_deref(), Some("Rust website"));
    assert!(!inspected.is_error);
    core.close_session(&sid).await;
}

#[tokio::test]
async fn native_tool_result_with_message_end_does_not_stub() {
    let temp = tempfile::tempdir().unwrap();
    let transport = fake_transport_with_native_search(CLAUDE_ID, "WebSearch");
    transport.push_turn(|_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallStart {
            index: 0,
            id: CallId::new("nat_cl_1"),
            name: "WebSearch".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::ToolCallArgsDelta {
            index: 0,
            delta: r#"{"query":"tokio"}"#.to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::ToolUse,
        })));
        let _ = tx.send(Ok(TransportEvent::NativeToolResult {
            call_id: CallId::new("nat_cl_1"),
            output: "Tokio docs".to_string(),
            is_error: false,
        }));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "Done.".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::MessageEnd {
            stop: StopReason::EndTurn,
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(CLAUDE_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    let session = core.session(&sid).unwrap();
    session
        .submit_user_message("find tokio".to_string())
        .await
        .unwrap();
    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let agent = session.main_agent().unwrap();
    let history = agent.history.lock().unwrap().messages.clone();
    let matching_results: Vec<_> = history
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|b| match b {
            ContentBlock::ToolResult {
                call_id,
                content,
                is_error,
            } if call_id.as_str() == "nat_cl_1" => Some((content.as_str(), *is_error)),
            _ => None,
        })
        .collect();
    assert_eq!(matching_results, vec![("Tokio docs", false)]);
    assert!(collected.iter().any(|ev| {
        matches!(
            ev,
            Event::ItemUpdated(item)
                if matches!(
                    &item.kind,
                    TranscriptKind::ToolCall { call_id, status, preview, .. }
                        if call_id.as_str() == "nat_cl_1"
                            && *status == ToolStatus::Ok
                            && preview == "Tokio docs"
                )
        )
    }));
    core.close_session(&sid).await;
}

async fn http_mcp_post(url: &str, bearer: &str, body: Value) -> (u16, String) {
    let without_scheme = url.strip_prefix("http://").expect("http scheme");
    let (addr, path) = without_scheme.split_once('/').expect("url path");
    let payload = body.to_string();
    let req = format!(
        "POST /{path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {bearer}\r\nContent-Type: application/json\r\nAccept: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect HTTP MCP");
    stream.write_all(req.as_bytes()).await.expect("write HTTP");
    let mut raw = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut raw)
        .await
        .expect("read HTTP");
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("HTTP status");
    (status, body.to_string())
}

#[tokio::test]
async fn antigravity_http_mcp_route_guard_serves_always_load_and_unregisters() {
    use pled_harness_mcp::server::HttpMcpHub;
    use pled_harness_types::AntigravityMcpTransport;

    let hub = HttpMcpHub::bind().await.expect("bind HttpMcpHub");
    let defs = vec![ToolDefinition {
        name: "echo".to_string(),
        description: "echo tool".to_string(),
        input_schema: json!({"type": "object"}),
    }];

    // Shutdown path unregisters HTTP route immediately.
    let ep1 = crate::transport_mcp::TransportMcpEndpoint::start_with_http(
        ANTIGRAVITY_ID,
        defs.clone(),
        Some(Arc::clone(&hub)),
        AntigravityMcpTransport::Auto,
    )
    .expect("start endpoint with http");
    let http1 = ep1.http_endpoint().expect("HTTP route registered").clone();
    let (status, body) = http_mcp_post(
        &http1.url,
        &http1.bearer_token,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, 200, "tools/list failed: {body}");
    let parsed: Value = serde_json::from_str(&body).expect("JSON response");
    assert_eq!(
        parsed["result"]["tools"][0]["_meta"]["antigravity/alwaysLoad"],
        Value::Bool(true)
    );
    ep1.shutdown().await;
    let (after_shutdown, _) = http_mcp_post(
        &http1.url,
        &http1.bearer_token,
        json!({"jsonrpc":"2.0","id":2,"method":"ping","params":{}}),
    )
    .await;
    assert_eq!(after_shutdown, 404, "route must be gone after shutdown");

    // Drop path (without shutdown) also unregisters HTTP route cleanly.
    let ep2 = crate::transport_mcp::TransportMcpEndpoint::start_with_http(
        ANTIGRAVITY_ID,
        defs,
        Some(Arc::clone(&hub)),
        AntigravityMcpTransport::Http,
    )
    .expect("start second endpoint");
    let http2 = ep2.http_endpoint().expect("HTTP route registered").clone();
    drop(ep2);
    let (after_drop, _) = http_mcp_post(
        &http2.url,
        &http2.bearer_token,
        json!({"jsonrpc":"2.0","id":3,"method":"ping","params":{}}),
    )
    .await;
    assert_eq!(after_drop, 404, "route must be gone after Drop");
    hub.shutdown();
}

#[tokio::test]
async fn http_mcp_falls_back_to_stdio_when_disabled_or_hub_shutdown() {
    use pled_harness_mcp::server::HttpMcpHub;
    use pled_harness_types::AntigravityMcpTransport;

    let hub = HttpMcpHub::bind().await.expect("bind HttpMcpHub");
    let defs = vec![ToolDefinition {
        name: "echo".to_string(),
        description: "echo tool".to_string(),
        input_schema: json!({"type": "object"}),
    }];

    // Explicit Stdio mode skips HTTP route registration.
    let ep_stdio = crate::transport_mcp::TransportMcpEndpoint::start_with_http(
        ANTIGRAVITY_ID,
        defs.clone(),
        Some(Arc::clone(&hub)),
        AntigravityMcpTransport::Stdio,
    )
    .expect("stdio mode endpoint");
    assert!(ep_stdio.http_endpoint().is_none());
    assert!(ep_stdio.socket_path().exists());
    ep_stdio.shutdown().await;

    // Claude transport skips HTTP route registration.
    let ep_claude = crate::transport_mcp::TransportMcpEndpoint::start_with_http(
        CLAUDE_ID,
        defs.clone(),
        Some(Arc::clone(&hub)),
        AntigravityMcpTransport::Auto,
    )
    .expect("claude endpoint");
    assert!(ep_claude.http_endpoint().is_none());
    ep_claude.shutdown().await;

    // Shut-down hub degrades gracefully to stdio socket.
    hub.shutdown();
    let ep_fb = crate::transport_mcp::TransportMcpEndpoint::start_with_http(
        ANTIGRAVITY_ID,
        defs,
        Some(hub),
        AntigravityMcpTransport::Auto,
    )
    .expect("fallback endpoint");
    assert!(ep_fb.http_endpoint().is_none());
    assert!(ep_fb.socket_path().exists());
    let mut client = McpSocketClient::connect(ep_fb.socket_path()).await;
    assert_eq!(client.list_tools().await.len(), 1);
    ep_fb.shutdown().await;
}

#[tokio::test]
async fn pending_fork_passes_fork_from_and_clears_on_success() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    transport
        .state
        .lock()
        .unwrap()
        .open_external_ids
        .push_back(Some("child-ext-1".to_string()));
    transport.push_text_turn("forked reply", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let agent = session.main_agent().unwrap();
    let pending =
        pled_harness_store::ExternalSessionRef::pending_fork(ANTIGRAVITY_ID, "parent-ext-9");
    agent.set_persisted_external_session(Some(pending.clone()));
    session
        .store
        .set_agent_external_session(&sid, &agent.id(), Some(&pending))
        .await
        .unwrap();

    let mut events = core.subscribe(&sid).unwrap();
    session
        .submit_user_message("continue".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);

    let opens = transport.opens();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].fork_from.as_deref(), Some("parent-ext-9"));
    assert_eq!(opens[0].resume, None);
    assert_eq!(opens[0].seed, None);

    let persisted = agent.persisted_external_session().expect("child persisted");
    assert_eq!(persisted.external_id, "child-ext-1");
    assert_eq!(persisted.pending_fork, None);
    core.close_session(&sid).await;
}

#[tokio::test]
async fn pending_fork_falls_back_to_seed_on_unsupported_and_session_not_found() {
    for err in [
        TransportError::Unsupported("session/fork"),
        TransportError::SessionNotFound("parent gone".to_string()),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
        {
            let mut st = transport.state.lock().unwrap();
            st.open_errors.push_back(err);
            st.open_external_ids.push_back(None);
            st.open_external_ids
                .push_back(Some("fresh-ext-2".to_string()));
        }
        transport.push_text_turn("seeded reply", Usage::default());

        let mut reg = ProviderRegistry::empty();
        reg.insert(Arc::new(TransportProvider::new(
            Arc::clone(&transport) as Arc<dyn LoopTransport>
        )));
        let core = build_core(
            Paths::under(temp.path()),
            Config::default(),
            reg,
            ToolRegistry::new(),
        )
        .await;
        let sid = open_main_session(
            &core,
            temp.path(),
            ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
            Mode::Build,
        )
        .await;
        let session = core.session(&sid).unwrap();
        let agent = session.main_agent().unwrap();
        agent
            .history
            .lock()
            .unwrap()
            .push(pled_harness_types::Message::assistant_text("prior context"));
        let pending =
            pled_harness_store::ExternalSessionRef::pending_fork(ANTIGRAVITY_ID, "parent-ext-1");
        agent.set_persisted_external_session(Some(pending));

        let mut events = core.subscribe(&sid).unwrap();
        session
            .submit_user_message("after fork failure".to_string())
            .await
            .unwrap();
        let (stop, _) = wait_for_turn_end(&mut events).await;
        assert_eq!(stop, TurnStop::Completed);

        let opens = transport.opens();
        assert_eq!(opens.len(), 2, "must fall back once to fresh seeded open");
        assert_eq!(opens[0].fork_from.as_deref(), Some("parent-ext-1"));
        assert_eq!(opens[1].fork_from, None);
        assert_eq!(opens[1].resume, None);
        assert!(
            opens[1]
                .seed
                .as_deref()
                .unwrap_or("")
                .contains("prior context")
        );
        let persisted = agent
            .persisted_external_session()
            .expect("fresh id persisted");
        assert_eq!(persisted.external_id, "fresh-ext-2");
        assert_eq!(persisted.pending_fork, None);
        core.close_session(&sid).await;
    }
}

#[tokio::test]
async fn resume_session_not_found_reseeds_once_and_does_not_loop() {
    // Case 1: first open fails SessionNotFound, second succeeds with seed.
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    {
        let mut st = transport.state.lock().unwrap();
        st.open_errors
            .push_back(TransportError::SessionNotFound("stale".to_string()));
        st.open_external_ids.push_back(None);
        st.open_external_ids
            .push_back(Some("reseeded-id".to_string()));
    }
    transport.push_text_turn("recovered", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let agent = session.main_agent().unwrap();
    agent
        .history
        .lock()
        .unwrap()
        .push(pled_harness_types::Message::assistant_text("remember me"));
    agent.set_persisted_external_session(Some(pled_harness_store::ExternalSessionRef::new(
        ANTIGRAVITY_ID,
        "stale-ext",
    )));

    let mut events = core.subscribe(&sid).unwrap();
    session
        .submit_user_message("hello again".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    let opens = transport.opens();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[0].resume.as_deref(), Some("stale-ext"));
    assert_eq!(opens[1].resume, None);
    assert!(
        opens[1]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("remember me")
    );
    assert_eq!(
        agent.persisted_external_session().unwrap().external_id,
        "reseeded-id"
    );
    core.close_session(&sid).await;

    // Case 2: both opens fail SessionNotFound -> stops after exactly 2 opens.
    let temp2 = tempfile::tempdir().unwrap();
    let transport2 = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    {
        let mut st = transport2.state.lock().unwrap();
        st.open_errors
            .push_back(TransportError::SessionNotFound("gone-1".to_string()));
        st.open_errors
            .push_back(TransportError::SessionNotFound("gone-2".to_string()));
    }
    let mut reg2 = ProviderRegistry::empty();
    reg2.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport2) as Arc<dyn LoopTransport>
    )));
    let core2 = build_core(
        Paths::under(temp2.path()),
        Config::default(),
        reg2,
        ToolRegistry::new(),
    )
    .await;
    let sid2 = open_main_session(
        &core2,
        temp2.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session2 = core2.session(&sid2).unwrap();
    session2
        .main_agent()
        .unwrap()
        .set_persisted_external_session(Some(pled_harness_store::ExternalSessionRef::new(
            ANTIGRAVITY_ID,
            "stale-ext",
        )));
    let mut events2 = core2.subscribe(&sid2).unwrap();
    session2
        .submit_user_message("hi".to_string())
        .await
        .unwrap();
    let (stop2, _) = wait_for_turn_end(&mut events2).await;
    assert!(matches!(stop2, TurnStop::Failed { .. }));
    assert_eq!(
        transport2.opens().len(),
        2,
        "must not retry infinitely on open"
    );
    core2.close_session(&sid2).await;
}

#[tokio::test]
async fn send_session_not_found_reseeds_once_and_does_not_loop() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    {
        let mut st = transport.state.lock().unwrap();
        st.send_errors
            .push_back(TransportError::SessionNotFound("evicted gone".to_string()));
        st.open_external_ids.push_back(Some("old-ext".to_string()));
        st.open_external_ids.push_back(Some("new-ext".to_string()));
    }
    transport.push_text_turn("replayed ok", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    session
        .main_agent()
        .unwrap()
        .history
        .lock()
        .unwrap()
        .push(pled_harness_types::Message::assistant_text("seed fact"));

    let mut events = core.subscribe(&sid).unwrap();
    session
        .submit_user_message("replay me".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    assert_eq!(transport.opens().len(), 2);
    assert!(
        transport.opens()[1]
            .seed
            .as_deref()
            .unwrap_or("")
            .contains("seed fact")
    );
    assert_eq!(transport.sends().len(), 2);
    assert!(transport.sends()[1].text.contains("replay me"));
    assert_eq!(
        session
            .main_agent()
            .unwrap()
            .persisted_external_session()
            .unwrap()
            .external_id,
        "new-ext"
    );
    core.close_session(&sid).await;

    // Repeated SessionNotFound on send stops after a single reseed.
    let temp2 = tempfile::tempdir().unwrap();
    let transport2 = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    {
        let mut st = transport2.state.lock().unwrap();
        st.send_errors
            .push_back(TransportError::SessionNotFound("gone-1".to_string()));
        st.send_errors
            .push_back(TransportError::SessionNotFound("gone-2".to_string()));
    }
    let mut reg2 = ProviderRegistry::empty();
    reg2.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport2) as Arc<dyn LoopTransport>
    )));
    let core2 = build_core(
        Paths::under(temp2.path()),
        Config::default(),
        reg2,
        ToolRegistry::new(),
    )
    .await;
    let sid2 = open_main_session(
        &core2,
        temp2.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events2 = core2.subscribe(&sid2).unwrap();
    core2
        .session(&sid2)
        .unwrap()
        .submit_user_message("fail once".to_string())
        .await
        .unwrap();
    let (stop2, _) = wait_for_turn_end(&mut events2).await;
    assert!(matches!(stop2, TurnStop::Failed { .. }));
    assert_eq!(
        transport2.sends().len(),
        2,
        "must not retry send infinitely"
    );
    core2.close_session(&sid2).await;
}

#[tokio::test]
async fn context_window_event_updates_registry_and_publishes_usage() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 128_000, true);
    transport.push_turn(|_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::ContextWindow(1_048_576)));
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "big window".to_string(),
        })));
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let route = ModelRoute::new(ANTIGRAVITY_ID, "model-a");
    let sid = open_main_session(&core, temp.path(), route.clone(), Mode::Build).await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("check window".to_string())
        .await
        .unwrap();
    let (stop, collected) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    assert_eq!(core.providers().context_window(&route), Some(1_048_576));
    assert!(
        collected.iter().any(|ev| {
            matches!(ev, Event::UsageUpdated(u) if u.context_window == Some(1_048_576))
        })
    );
    core.close_session(&sid).await;
}

#[tokio::test]
async fn mid_turn_steer_delivers_in_flight_and_respects_cap_and_rollback() {
    // 1. In-flight delivery + cap of 32 steers per active turn; 33rd goes post-turn.
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::with_steer(ANTIGRAVITY_ID, 200_000);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let started_t = Arc::clone(&started);
    let release_t = Arc::clone(&release);
    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "working".to_string(),
        })));
        started_t.notify_one();
        release_t.notified().await;
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport.push_text_turn("post-turn drained", Usage::default());

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let agent = session.main_agent().unwrap();
    let mut events = core.subscribe(&sid).unwrap();
    let steer_notify = transport.state.lock().unwrap().steer_notify.clone();

    session
        .submit_user_message("start".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(5), started.notified())
        .await
        .unwrap();

    for i in 0..33 {
        agent
            .injections
            .push(crate::inject::Injection::SystemNotice(format!("steer-{i}")));
        if i < 32 {
            timeout(Duration::from_secs(5), steer_notify.notified())
                .await
                .unwrap();
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        transport.steers().len(),
        32,
        "must cap mid-turn steers at 32"
    );
    release.notify_one();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    assert_eq!(
        transport.sends().len(),
        2,
        "33rd steer must fall back to post-turn send"
    );
    assert!(transport.sends()[1].text.contains("steer-32"));
    core.close_session(&sid).await;

    // 2. Steer error rolls back injection for post-turn delivery.
    let temp2 = tempfile::tempdir().unwrap();
    let transport2 = FakeTransport::with_steer(ANTIGRAVITY_ID, 200_000);
    transport2
        .state
        .lock()
        .unwrap()
        .steer_results
        .push_back(Err(TransportError::Unsupported("no steer")));
    let started2 = Arc::new(Notify::new());
    let release2 = Arc::new(Notify::new());
    let started2_t = Arc::clone(&started2);
    let release2_t = Arc::clone(&release2);
    transport2.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "working".to_string(),
        })));
        started2_t.notify_one();
        release2_t.notified().await;
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });
    transport2.push_text_turn("recovered steer", Usage::default());

    let mut reg2 = ProviderRegistry::empty();
    reg2.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport2) as Arc<dyn LoopTransport>
    )));
    let core2 = build_core(
        Paths::under(temp2.path()),
        Config::default(),
        reg2,
        ToolRegistry::new(),
    )
    .await;
    let sid2 = open_main_session(
        &core2,
        temp2.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session2 = core2.session(&sid2).unwrap();
    let agent2 = session2.main_agent().unwrap();
    let mut events2 = core2.subscribe(&sid2).unwrap();
    let steer_notify2 = transport2.state.lock().unwrap().steer_notify.clone();

    session2
        .submit_user_message("start".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(5), started2.notified())
        .await
        .unwrap();
    agent2
        .injections
        .push(crate::inject::Injection::SystemNotice(
            "must-survive".to_string(),
        ));
    timeout(Duration::from_secs(5), steer_notify2.notified())
        .await
        .unwrap();
    release2.notify_one();
    let (stop2, _) = wait_for_turn_end(&mut events2).await;
    assert_eq!(stop2, TurnStop::Completed);
    assert_eq!(transport2.steers().len(), 1);
    assert_eq!(transport2.sends().len(), 2);
    assert!(transport2.sends()[1].text.contains("must-survive"));
    core2.close_session(&sid2).await;
}

#[tokio::test]
async fn mid_turn_admitted_user_steer_commits_once_without_resending() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::with_steer(ANTIGRAVITY_ID, 200_000);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let started_t = Arc::clone(&started);
    let release_t = Arc::clone(&release);
    transport.push_turn(move |_spec, _input, tx| async move {
        let _ = tx.send(Ok(TransportEvent::Stream(StreamEvent::TextDelta {
            text: "first step".to_string(),
        })));
        started_t.notify_one();
        release_t.notified().await;
        let _ = tx.send(Ok(TransportEvent::TurnEnd {
            stop: StopReason::EndTurn,
            usage: Usage::default(),
        }));
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(
        Paths::under(temp.path()),
        Config::default(),
        reg,
        ToolRegistry::new(),
    )
    .await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let session = core.session(&sid).unwrap();
    let mut events = core.subscribe(&sid).unwrap();
    let steer_notify = transport.state.lock().unwrap().steer_notify.clone();

    session
        .submit_user_message("initial prompt".to_string())
        .await
        .unwrap();
    timeout(Duration::from_secs(5), started.notified())
        .await
        .unwrap();

    // Submit an admitted user message while the turn is active -> mid-turn steer.
    session
        .submit_user_message_with_images_idempotent(
            "mid-turn guidance".to_string(),
            Vec::new(),
            "steer-msg-1".to_string(),
            42,
        )
        .await
        .unwrap();
    timeout(Duration::from_secs(5), steer_notify.notified())
        .await
        .unwrap();
    let steers = transport.steers();
    assert_eq!(steers.len(), 1);
    assert!(
        steers[0].text.contains("mid-turn guidance"),
        "got {:?}",
        steers[0].text
    );

    release.notify_one();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    assert_eq!(
        transport.sends().len(),
        1,
        "steered admission must not re-send post-turn"
    );

    let record = session
        .store
        .get_message_admission(&sid, "steer-msg-1")
        .await
        .unwrap()
        .expect("admission exists");
    assert_eq!(
        record.state,
        pled_harness_store::MessageAdmissionState::Terminal
    );
    assert_eq!(record.terminal_stop.as_deref(), Some("completed"));
    core.close_session(&sid).await;
}

#[tokio::test]
async fn external_turn_stop_hook_continues_once_and_respects_cap() {
    let temp = tempfile::tempdir().unwrap();
    let transport = FakeTransport::new(ANTIGRAVITY_ID, 200_000, true);
    transport.push_text_turn("attempt 1", Usage::default());
    transport.push_text_turn("attempt 2", Usage::default());
    transport.push_text_turn("attempt 3", Usage::default());
    transport.push_text_turn("attempt 4", Usage::default());

    let mut cfg = Config::default();
    cfg.hooks.stop.push(pled_harness_types::HookRule {
        matcher: String::new(),
        command: "echo keep going >&2; exit 2".to_string(),
        timeout_secs: 5,
    });

    let mut reg = ProviderRegistry::empty();
    reg.insert(Arc::new(TransportProvider::new(
        Arc::clone(&transport) as Arc<dyn LoopTransport>
    )));
    let core = build_core(Paths::under(temp.path()), cfg, reg, ToolRegistry::new()).await;
    let sid = open_main_session(
        &core,
        temp.path(),
        ModelRoute::new(ANTIGRAVITY_ID, "model-a"),
        Mode::Build,
    )
    .await;
    let mut events = core.subscribe(&sid).unwrap();
    core.session(&sid)
        .unwrap()
        .submit_user_message("run".to_string())
        .await
        .unwrap();
    let (stop, _) = wait_for_turn_end(&mut events).await;
    assert_eq!(stop, TurnStop::Completed);
    // Initial send + MAX_STOP_CONTINUATIONS (3) continuations.
    assert_eq!(
        transport.sends().len(),
        1 + crate::hooks::MAX_STOP_CONTINUATIONS as usize
    );
    assert!(transport.sends()[1].text.contains("keep going"));
    core.close_session(&sid).await;
}
