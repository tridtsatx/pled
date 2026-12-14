use super::*;

#[test]
fn flattened_kind_tag() {
    let item = TranscriptItem {
        seq: 3,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::User { text: "hi".into() },
    };
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["kind"], "user");
    assert_eq!(json["text"], "hi");
    assert_eq!(json["seq"], 3);
    let back: TranscriptItem = serde_json::from_value(json).unwrap();
    assert_eq!(back, item);
}

/// `Permission`/`Question` carry their own `agent` which used to collide
/// with the item's on flatten — serde rejected the duplicate key and the
/// client dropped the whole `item_added` event. The inner field now
/// serializes as `asking_agent`.
#[test]
fn nested_agent_does_not_duplicate_on_flatten() {
    let perm = TranscriptItem {
        seq: 5,
        agent: AgentId::main(),
        ts_ms: 3,
        kind: TranscriptKind::Permission(PermissionRequest {
            id: crate::ids::PermissionId::new("perm_1"),
            agent: AgentId::new("sub-1"),
            agent_name: "sub".into(),
            call_id: CallId::new("call_1"),
            tool: "bash".into(),
            title: "Bash: ls".into(),
            detail: String::new(),
            risk: None,
            created_at_ms: 1,
            project_rule: None,
        }),
    };
    let json = serde_json::to_string(&perm).unwrap();
    assert_eq!(json.matches("\"agent\":").count(), 1, "{json}");
    assert_eq!(json.matches("\"asking_agent\":").count(), 1, "{json}");
    let back: TranscriptItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back, perm);

    let question = TranscriptItem {
        seq: 6,
        agent: AgentId::main(),
        ts_ms: 4,
        kind: TranscriptKind::Question {
            question: crate::question::Question {
                id: crate::ids::QuestionId::new("q_1"),
                agent: AgentId::new("sub-1"),
                agent_name: "sub".into(),
                call_id: CallId::new("call_2"),
                header: "h".into(),
                question: "which?".into(),
                options: Vec::new(),
                multi_select: false,
                created_at_ms: 2,
            },
            answer: None,
        },
    };
    let json = serde_json::to_string(&question).unwrap();
    assert_eq!(json.matches("\"agent\":").count(), 1, "{json}");
    let back: TranscriptItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back, question);
}

/// The exchange item flattens into the item without an `agent` key clash
/// and carries its reply as a nested, tagged object.
#[test]
fn agent_message_kind_tag() {
    let item = TranscriptItem {
        seq: 7,
        agent: AgentId::main(),
        ts_ms: 5,
        kind: TranscriptKind::AgentMessage {
            subagent: AgentId::new("agt_1"),
            subagent_name: "tests".into(),
            direction: AgentMessageDirection::Question,
            text: "which db?".into(),
            reply: Some(AgentReply::Answered {
                text: "postgres".into(),
            }),
        },
    };
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["kind"], "agent_message");
    assert_eq!(json["agent"], "main");
    assert_eq!(json["direction"], "question");
    assert_eq!(json["reply"]["outcome"], "answered");
    let back: TranscriptItem = serde_json::from_value(json).unwrap();
    assert_eq!(back, item);

    let open = serde_json::json!({
        "seq": 8, "agent": "agt_1", "ts_ms": 6, "kind": "agent_message",
        "subagent": "agt_1", "subagent_name": "tests",
        "direction": "to_subagent", "text": "go on"
    });
    let back: TranscriptItem = serde_json::from_value(open).unwrap();
    assert!(matches!(
        back.kind,
        TranscriptKind::AgentMessage { reply: None, .. }
    ));
}

#[test]
fn bash_command_kind_tag() {
    let item = TranscriptItem {
        seq: 4,
        agent: AgentId::main(),
        ts_ms: 2,
        kind: TranscriptKind::BashCommand {
            command: "cargo test".into(),
            output: "ok\n".into(),
            exit_code: Some(0),
            truncated: false,
        },
    };
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["kind"], "bash_command");
    assert_eq!(json["command"], "cargo test");
    assert_eq!(json["exit_code"], 0);
    let back: TranscriptItem = serde_json::from_value(json).unwrap();
    assert_eq!(back, item);
}
