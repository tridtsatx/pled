use super::*;
use pled_harness_types::RiskLevel;

#[test]
fn test_gate_table_all_modes() {
    // ReadOnly & Network: Allow in all modes
    for mode in [Mode::Build, Mode::Auto, Mode::Plan, Mode::Bypass] {
        assert_eq!(
            gate(mode, ToolKind::ReadOnly, None, false),
            GateDecision::Allow
        );
        assert_eq!(
            gate(mode, ToolKind::Network, None, false),
            GateDecision::Allow
        );
    }

    // Edit
    assert_eq!(
        gate(Mode::Build, ToolKind::Edit, None, false),
        GateDecision::Ask
    );
    assert_eq!(
        gate(Mode::Auto, ToolKind::Edit, None, false),
        GateDecision::Allow
    );
    assert!(matches!(
        gate(Mode::Plan, ToolKind::Edit, None, false),
        GateDecision::Deny(_)
    ));
    assert_eq!(
        gate(Mode::Bypass, ToolKind::Edit, None, false),
        GateDecision::Allow
    );

    // Exec Safe
    for mode in [Mode::Build, Mode::Auto, Mode::Plan, Mode::Bypass] {
        assert_eq!(
            gate(mode, ToolKind::Exec, Some(RiskLevel::Safe), false),
            GateDecision::Allow
        );
    }

    // Exec Low
    assert_eq!(
        gate(Mode::Build, ToolKind::Exec, Some(RiskLevel::Low), false),
        GateDecision::Ask
    );
    assert_eq!(
        gate(Mode::Auto, ToolKind::Exec, Some(RiskLevel::Low), false),
        GateDecision::Allow
    );
    assert!(matches!(
        gate(Mode::Plan, ToolKind::Exec, Some(RiskLevel::Low), false),
        GateDecision::Deny(_)
    ));
    assert_eq!(
        gate(Mode::Bypass, ToolKind::Exec, Some(RiskLevel::Low), false),
        GateDecision::Allow
    );

    // Exec Confirm
    assert_eq!(
        gate(Mode::Build, ToolKind::Exec, Some(RiskLevel::Confirm), false),
        GateDecision::Ask
    );
    assert_eq!(
        gate(Mode::Auto, ToolKind::Exec, Some(RiskLevel::Confirm), false),
        GateDecision::Ask
    );
    assert!(matches!(
        gate(Mode::Plan, ToolKind::Exec, Some(RiskLevel::Confirm), false),
        GateDecision::Deny(_)
    ));
    assert_eq!(
        gate(
            Mode::Bypass,
            ToolKind::Exec,
            Some(RiskLevel::Confirm),
            false
        ),
        GateDecision::Allow
    );

    // Exec Catastrophic without allow_catastrophic
    for mode in [Mode::Build, Mode::Auto, Mode::Plan, Mode::Bypass] {
        assert!(matches!(
            gate(mode, ToolKind::Exec, Some(RiskLevel::Catastrophic), false),
            GateDecision::Deny(_)
        ));
    }

    for mode in [Mode::Build, Mode::Auto, Mode::Plan] {
        assert!(matches!(
            gate(mode, ToolKind::Exec, Some(RiskLevel::Catastrophic), true),
            GateDecision::Deny(_)
        ));
    }
    assert_eq!(
        gate(
            Mode::Bypass,
            ToolKind::Exec,
            Some(RiskLevel::Catastrophic),
            true
        ),
        GateDecision::Allow
    );
}

/// What `bash` hands the matrix for a command is `pled_harness_risk`'s level: a
/// destructive command hidden behind shell grammar must not come out
/// `Safe`, which is the one exec level allowed in every mode unasked.
#[test]
fn hidden_destructive_commands_are_never_allowed_unasked() {
    let cwd = std::path::Path::new("/home/tester/proj");
    let home = std::path::Path::new("/home/tester");
    for command in [
        "ls & rm -rf ~",
        "ls |& rm -rf ~",
        "{ rm -rf ~; }",
        "! rm -rf ~",
        "X=1 rm -rf ~",
        ">/dev/null rm -rf ~",
        "echo \"$(rm -rf ~)\"",
        "eval 'rm -rf ~'",
        "env -u X rm -rf ~",
        "$CMD -rf ~",
    ] {
        let risk = pled_harness_risk::classify_with_home(command, cwd, home).level;
        for mode in [Mode::Build, Mode::Auto, Mode::Plan] {
            assert_ne!(
                gate(mode, ToolKind::Exec, Some(risk), false),
                GateDecision::Allow,
                "{command:?} in {mode:?}"
            );
        }
    }
}

fn perm_req(agent: &AgentId, tool: &str) -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::generate(),
        agent: agent.clone(),
        agent_name: agent.to_string(),
        call_id: pled_harness_types::CallId::new("call_test"),
        tool: tool.to_string(),
        title: format!("{tool} title"),
        detail: String::new(),
        risk: None,
        created_at_ms: pled_harness_types::now_ms(),
        project_rule: None,
    }
}

#[tokio::test]
async fn resolve_delivers_decision_and_reason() {
    let state = PermissionState::default();
    let req = perm_req(&AgentId::main(), "bash");
    let id = req.id.clone();
    let rx = state.register(req).expect("permission should register");

    assert!(state.resolve(&id, PermissionDecision::Deny, Some("no".to_string())));
    let (decision, reason) = rx.await.unwrap();
    assert_eq!(decision, PermissionDecision::Deny);
    assert_eq!(reason.as_deref(), Some("no"));

    // A resolved id is gone: a second resolve reports unknown.
    assert!(!state.resolve(&id, PermissionDecision::AllowOnce, None));
}

#[tokio::test]
async fn get_returns_pending_request_until_resolved() {
    let state = PermissionState::default();
    let req = perm_req(&AgentId::main(), "write");
    let id = req.id.clone();
    let _rx = state.register(req).expect("permission should register");

    let fetched = state.get(&id).expect("pending request must be fetchable");
    assert_eq!(fetched.id, id);
    assert_eq!(fetched.tool, "write");

    // Resolved is gone — an explain request against it must fail.
    assert!(state.resolve(&id, PermissionDecision::AllowOnce, None));
    assert!(state.get(&id).is_none());
    assert!(state.get(&PermissionId::new("perm_nope")).is_none());
}

#[tokio::test]
async fn cancel_for_agent_removes_only_that_agents_requests() {
    let state = PermissionState::default();
    let main = AgentId::main();
    let sub = AgentId::new("sub_1");

    let rx_main = state
        .register(perm_req(&main, "bash"))
        .expect("permission should register");
    let rx_main2 = state
        .register(perm_req(&main, "write"))
        .expect("permission should register");
    let _rx_sub = state
        .register(perm_req(&sub, "bash"))
        .expect("permission should register");

    let cancelled = state.cancel_for_agent(&main);
    assert_eq!(cancelled.len(), 2);
    assert!(state.pending().len() == 1, "subagent's request stays");
    assert_eq!(state.pending()[0].agent, sub);

    let (decision, reason) = rx_main.await.expect("cancelled permission resolves");
    assert_eq!(decision, PermissionDecision::Deny);
    assert_eq!(reason.as_deref(), Some(CANCELLED_BY_AGENT_REASON));
    let (decision, reason) = rx_main2.await.expect("cancelled permission resolves");
    assert_eq!(decision, PermissionDecision::Deny);
    assert_eq!(reason.as_deref(), Some(CANCELLED_BY_AGENT_REASON));
}

#[test]
fn the_pending_cap_refuses_rather_than_growing_without_bound() {
    let state = PermissionState::default();
    let mut receivers = Vec::new();
    for index in 0..MAX_PENDING {
        receivers.push(
            state
                .register(perm_req(&AgentId::main(), &format!("tool_{index}")))
                .expect("permission should register"),
        );
    }
    assert!(
        state
            .register(perm_req(&AgentId::main(), "tool_overflow"))
            .is_none()
    );
    assert_eq!(state.pending().len(), MAX_PENDING);
    drop(receivers);
}

#[tokio::test]
async fn a_granted_target_short_circuits_the_queue() {
    let state = PermissionState::default();
    assert!(
        matches!(
            state.register_or_cached(perm_req(&AgentId::main(), "bash"), "bash:ls"),
            Registration::Pending(_)
        ),
        "an ungranted target is queued"
    );
    state.allow_for_session("bash:ls".to_string());

    // Same key: no second prompt, and nothing new lands on the queue.
    assert!(matches!(
        state.register_or_cached(perm_req(&AgentId::main(), "bash"), "bash:ls"),
        Registration::Granted
    ));
    assert_eq!(state.pending().len(), 1, "only the first request is queued");

    // The grant is answered from the cache even with the queue at its cap,
    // so a full queue can never push a granted tool back to a prompt.
    while state.pending().len() < MAX_PENDING {
        state.register_or_cached(perm_req(&AgentId::main(), "bash"), "bash:fill");
    }
    assert!(matches!(
        state.register_or_cached(perm_req(&AgentId::main(), "bash"), "bash:fill"),
        Registration::QueueFull
    ));
    assert!(matches!(
        state.register_or_cached(perm_req(&AgentId::main(), "bash"), "bash:ls"),
        Registration::Granted
    ));
}
