use std::sync::{Arc, Mutex};

use pled_harness_types::PROTOCOL_VERSION;

use crate::RcEngine;
use crate::types::{
    KeyVault, RcAuthInfo, RcConnectionState, RcError, RcEventListener, RcModelInfo,
    RcPermissionRequest, RcQuestionRequest, RcSessionMeta, RcTaskInfo, RcTranscriptItem,
};

struct TestVault;

impl KeyVault for TestVault {
    fn seal(&self, plain: Vec<u8>) -> Result<Vec<u8>, RcError> {
        Ok(plain.into_iter().map(|b| b ^ 0x5a).collect())
    }

    fn unseal(&self, cipher: Vec<u8>) -> Result<Vec<u8>, RcError> {
        Ok(cipher.into_iter().map(|b| b ^ 0x5a).collect())
    }
}

#[derive(Default)]
struct TestListener {
    states: Mutex<Vec<RcConnectionState>>,
}

impl RcEventListener for TestListener {
    fn on_connection_state(&self, state: RcConnectionState) {
        self.states.lock().unwrap().push(state);
    }
    fn on_sessions_changed(&self, _sessions: Vec<RcSessionMeta>) {}
    fn on_session_status(&self, _session_id: String, _status: String) {}
    fn on_transcript_update(&self, _items: Vec<RcTranscriptItem>) {}
    fn on_permission_request(&self, _request: RcPermissionRequest) {}
    fn on_question_request(&self, _request: RcQuestionRequest) {}
    fn on_task_update(&self, _task: RcTaskInfo) {}
    fn on_models_updated(&self, _models: Vec<RcModelInfo>) {}
    fn on_auth_updated(&self, _auth: RcAuthInfo) {}
    fn on_error(&self, _message: String) {}
}

#[test]
fn engine_initializes_and_reports_protocol_version() {
    let dir = std::env::temp_dir().join(format!("pled-ffi-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let listener = Arc::new(TestListener::default());
    let engine = RcEngine::new(
        dir.to_string_lossy().into_owned(),
        Box::new(TestVault),
        Box::new(ForwardListener(Arc::clone(&listener))),
    )
    .unwrap();
    assert_eq!(engine.protocol_version(), PROTOCOL_VERSION);
    assert!(engine.list_hosts().unwrap().is_empty());
    assert!(matches!(
        engine.list_sessions(10, None),
        Err(RcError::NotConnected)
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn session_status_helpers_map_wire_and_snapshot_states() {
    use crate::convert::{session_status_str, snapshot_status_str};
    use pled_harness_types::{
        ModelRoute, PermissionId, PermissionRequest, Plan, SessionId, SessionMeta, SessionSnapshot,
        SessionStatusKind, UsageTotals,
    };

    assert_eq!(session_status_str(SessionStatusKind::Working), "working");
    assert_eq!(
        session_status_str(SessionStatusKind::NeedsInput),
        "needs_input"
    );
    assert_eq!(session_status_str(SessionStatusKind::Done), "done");
    assert_eq!(session_status_str(SessionStatusKind::Idle), "idle");

    let mut snap = SessionSnapshot {
        meta: SessionMeta::new(
            SessionId::new("s1"),
            std::path::PathBuf::from("/tmp/work"),
            ModelRoute::new("openai", "gpt-5"),
        ),
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript: Vec::new(),
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: pled_harness_types::InstructionsInfo::default(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        seq: 1,
    };
    assert_eq!(snapshot_status_str(&snap), "idle");
    snap.turn_active = true;
    assert_eq!(snapshot_status_str(&snap), "working");
    snap.pending_permissions.push(PermissionRequest {
        id: PermissionId::new("p1"),
        agent: pled_harness_types::AgentId::main(),
        agent_name: "main".to_owned(),
        call_id: pled_harness_types::CallId::new("c1"),
        tool: "bash".to_owned(),
        title: "Run".to_owned(),
        detail: "ls".to_owned(),
        risk: None,
        created_at_ms: 0,
        project_rule: None,
    });
    assert_eq!(snapshot_status_str(&snap), "needs_input");
}

#[test]
fn machine_name_persists_and_sanitizes() {
    use crate::hosts::{load_machine_name, sanitize_machine_name, save_machine_name};

    assert_eq!(
        sanitize_machine_name("  svet\nignored\t").as_deref(),
        Some("svet")
    );
    assert_eq!(sanitize_machine_name("   \n\x07  "), None);
    let long = "a".repeat(200);
    assert_eq!(sanitize_machine_name(&long).unwrap().len(), 128);

    let dir = std::env::temp_dir().join(format!("pled-ffi-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(load_machine_name(&dir), None);
    save_machine_name(&dir, "svet\n");
    assert_eq!(load_machine_name(&dir).as_deref(), Some("svet"));
    let _ = std::fs::remove_dir_all(&dir);
}

struct ForwardListener(Arc<TestListener>);

impl RcEventListener for ForwardListener {
    fn on_connection_state(&self, state: RcConnectionState) {
        self.0.on_connection_state(state);
    }
    fn on_sessions_changed(&self, _sessions: Vec<RcSessionMeta>) {}
    fn on_session_status(&self, _session_id: String, _status: String) {}
    fn on_transcript_update(&self, _items: Vec<RcTranscriptItem>) {}
    fn on_permission_request(&self, _request: RcPermissionRequest) {}
    fn on_question_request(&self, _request: RcQuestionRequest) {}
    fn on_task_update(&self, _task: RcTaskInfo) {}
    fn on_models_updated(&self, _models: Vec<RcModelInfo>) {}
    fn on_auth_updated(&self, _auth: RcAuthInfo) {}
    fn on_error(&self, _message: String) {}
}
