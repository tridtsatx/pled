//! Session DTO wire compatibility, validation and derived values.

use super::*;
use crate::ids::{AgentId, CallId, PermissionId, TaskId};

/// The wire names are what the store and old clients already hold: adding
/// `waiting_parent` must not move any of them, and the new one is live.
#[test]
fn agent_status_wire_names_are_stable() {
    let names = [
        (AgentStatus::Idle, "idle"),
        (AgentStatus::Thinking, "thinking"),
        (AgentStatus::RunningTool, "running_tool"),
        (AgentStatus::WaitingApproval, "waiting_approval"),
        (AgentStatus::WaitingParent, "waiting_parent"),
        (AgentStatus::Finished, "finished"),
        (AgentStatus::Failed, "failed"),
        (AgentStatus::Stopped, "stopped"),
    ];
    for (status, name) in names {
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(json, format!("\"{name}\""));
        let back: AgentStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(back, status);
    }
    assert!(AgentStatus::WaitingParent.is_live());
    assert!(AgentStatus::WaitingParent.is_active());
}

/// A pre-merge branch build serialized the same status as
/// `waiting_orchestrator`; it still decodes, and re-encodes under the new name.
#[test]
fn agent_status_accepts_the_old_waiting_orchestrator_name() {
    let back: AgentStatus = serde_json::from_str("\"waiting_orchestrator\"").unwrap();
    assert_eq!(back, AgentStatus::WaitingParent);
    assert_eq!(serde_json::to_string(&back).unwrap(), "\"waiting_parent\"");
}

fn item(status: PlanStatus, progress: Option<u8>) -> PlanItem {
    PlanItem {
        id: "x".into(),
        content: "c".into(),
        status,
        progress,
    }
}

#[test]
fn plan_percent_matches_spec_example() {
    // [✓] [•60%] [ ] [ ] → (100 + 60 + 0 + 0) / 4 = 40; the mockup's 43% used 70.
    let plan = Plan {
        version: 1,
        items: vec![
            item(PlanStatus::Done, None),
            item(PlanStatus::Active, Some(60)),
            item(PlanStatus::Pending, None),
            item(PlanStatus::Pending, None),
        ],
    };
    assert_eq!(plan.percent(), 40);
    assert_eq!(plan.done(), 1);
    assert_eq!(plan.total(), 4);
    let plan = Plan {
        version: 1,
        items: vec![item(PlanStatus::Done, None), item(PlanStatus::Active, None)],
    };
    assert_eq!(plan.percent(), 75);
    assert_eq!(Plan::default().percent(), 0);
}

#[test]
fn mode_cycle() {
    assert_eq!(Mode::Build.next(), Mode::Auto);
    assert_eq!(Mode::Bypass.next(), Mode::Build);
}

#[test]
fn task_labels() {
    assert_eq!(
        task_label_from_command("cargo build --release"),
        "cargo build"
    );
    assert_eq!(task_label_from_command("npm run lint"), "npm run");
    assert_eq!(task_label_from_command("FOO=1 cargo test"), "cargo test");
    assert_eq!(task_label_from_command("ls -la"), "ls");
}

#[test]
fn progress_normalize() {
    let p = TaskProgress {
        current: Some(2),
        total: Some(10),
        percent: Some(80.0),
        message: None,
        source: ProgressSource::Reported,
        updated_at_ms: 0,
    }
    .normalize();
    assert_eq!(p.percent, Some(20.0));
    assert_eq!(p.short_label().as_deref(), Some("2/10"));
}

#[test]
fn progress_percent_known() {
    let at = |current, total, percent, message: Option<&str>| TaskProgress {
        current,
        total,
        percent,
        message: message.map(str::to_owned),
        source: ProgressSource::Parsed,
        updated_at_ms: 0,
    };
    assert_eq!(at(None, None, Some(60.0), None).percent_known(), Some(60.0));
    assert_eq!(at(Some(1), Some(4), None, None).percent_known(), Some(25.0));
    assert_eq!(at(Some(1), Some(0), None, None).percent_known(), None);
    assert_eq!(
        at(None, None, Some(140.0), None).percent_known(),
        Some(100.0)
    );
    // A throughput message has no number to fill a bar with.
    let measured = at(None, None, None, Some("≈ 42 MB/s"));
    assert_eq!(measured.percent_known(), None);
    assert_eq!(measured.short_label().as_deref(), Some("≈ 42 MB/s"));
}

#[test]
fn session_title_fallback() {
    let meta = SessionMeta {
        effort: Effort::High,
        mode: Mode::Build,
        first_prompt: Some("review layout.rs and split into modules, run tests in parallel".into()),
        ..SessionMeta::new(
            SessionId::new("ses_1"),
            PathBuf::from("/tmp"),
            ModelRoute::new("p", "m"),
        )
    };
    // six words, exactly 40 chars: no truncation
    assert_eq!(meta.title(), "review layout.rs and split into modules,");

    let meta = SessionMeta {
        first_prompt: Some(
            "refactoring the scheduler carefully, split it, and keep the tests green".into(),
        ),
        ..meta
    };
    let title = meta.title();
    assert_eq!(title.chars().count(), 40);
    assert!(title.ends_with('…'), "{title}");
}

fn meta() -> SessionMeta {
    SessionMeta {
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_1"),
            PathBuf::from("/tmp"),
            ModelRoute::new("p", "m"),
        )
    }
}

fn agent() -> AgentInfo {
    AgentInfo {
        id: AgentId::new("agt_1"),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    }
}

fn task() -> TaskInfo {
    TaskInfo {
        id: TaskId::new("tsk_1"),
        session: SessionId::new("ses_1"),
        owner: AgentId::main(),
        label: "cargo build".into(),
        command: "cargo build".into(),
        cwd: PathBuf::from("/tmp"),
        status: TaskStatus::Running,
        backgrounded: false,
        exit_code: None,
        started_at_ms: 0,
        ended_at_ms: None,
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: PathBuf::from("/tmp/out.log"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

#[test]
fn task_timed_out_is_omitted_when_false_and_defaults_for_older_peers() {
    let json = serde_json::to_string(&task()).unwrap();
    assert!(!json.contains("timed_out"), "{json}");
    let back: TaskInfo = serde_json::from_str(&json).unwrap();
    assert!(!back.timed_out);

    let timed_out = TaskInfo {
        timed_out: true,
        ..task()
    };
    let json = serde_json::to_string(&timed_out).unwrap();
    let back: TaskInfo = serde_json::from_str(&json).unwrap();
    assert!(back.timed_out);
}

fn permission() -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::new("perm_1"),
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: CallId::new("call_1"),
        tool: "Bash".into(),
        title: "Bash: cargo build".into(),
        detail: "cargo build --release".into(),
        risk: Some(RiskLevel::Low),
        created_at_ms: 0,
        project_rule: None,
    }
}

#[test]
fn limits_report_the_field_and_its_ceiling() {
    let error = check_chars(
        "session name",
        &"x".repeat(NAME_MAX_CHARS + 1),
        NAME_MAX_CHARS,
    )
    .expect_err("one char over the cap");
    assert_eq!(error.field, "session name");
    assert_eq!(error.actual, NAME_MAX_CHARS + 1);
    assert_eq!(error.limit, NAME_MAX_CHARS);
    assert_eq!(error.unit, LimitUnit::Chars);
    assert_eq!(
        error.to_string(),
        format!(
            "session name is {} chars over the limit of {} chars",
            NAME_MAX_CHARS + 1,
            NAME_MAX_CHARS
        )
    );

    let error = check_bytes("cwd", &"x".repeat(9), 8).expect_err("one byte over the cap");
    assert_eq!(error.unit, LimitUnit::Bytes);
    assert_eq!(error.actual, 9);

    let error = check_count("plan items", 3, 2).expect_err("one item over the cap");
    assert_eq!(error.unit, LimitUnit::Items);

    assert!(check_chars("name", "x", 1).is_ok());
    assert!(check_bytes("cwd", "x", 1).is_ok());
    assert!(check_count("items", 2, 2).is_ok());
}

#[test]
fn caps_are_measured_in_the_unit_they_are_written_in() {
    let text = "éé";
    assert_eq!(text.len(), 4);
    assert!(check_bytes("detail", text, 4).is_ok());
    assert!(check_bytes("detail", text, 3).is_err());
    assert!(check_chars("title", text, 2).is_ok());
    assert!(check_chars("title", text, 1).is_err());
}

#[test]
fn truncate_chars_keeps_the_prefix_and_the_characters_intact() {
    assert_eq!(truncate_chars("short", 10), "short");
    assert_eq!(truncate_chars("", 10), "");
    assert_eq!(truncate_chars("abcdef", 3), "abc");
    let cut = truncate_chars("привет", 3);
    assert_eq!(cut, "при");
    assert_eq!(cut.chars().count(), 3);
}

#[test]
fn session_dtos_within_the_caps_validate() {
    assert!(meta().validate().is_ok());
    assert!(agent().validate().is_ok());
    assert!(task().validate().is_ok());
    assert!(permission().validate().is_ok());
    assert!(Plan::default().validate().is_ok());
}

#[test]
fn session_validate_names_the_field_that_broke_the_cap() {
    let error = SessionMeta {
        name: Some("x".repeat(NAME_MAX_CHARS + 1)),
        ..meta()
    }
    .validate()
    .expect_err("overlong session name");
    assert_eq!(error.field, "session name");

    let error = SessionMeta {
        first_prompt: Some("x".repeat(TEXT_MAX_CHARS + 1)),
        ..meta()
    }
    .validate()
    .expect_err("overlong first prompt");
    assert_eq!(error.field, "session first prompt");

    let error = SessionMeta {
        model: ModelRoute::new("provider", "m".repeat(NAME_MAX_CHARS + 1)),
        ..meta()
    }
    .validate()
    .expect_err("overlong model name");
    assert_eq!(error.field, "model name");

    let error = AgentInfo {
        activity: Some("x".repeat(TITLE_MAX_CHARS + 1)),
        ..agent()
    }
    .validate()
    .expect_err("overlong activity");
    assert_eq!(error.field, "agent activity");

    let error = TaskInfo {
        command: "x".repeat(TEXT_MAX_CHARS + 1),
        ..task()
    }
    .validate()
    .expect_err("overlong command");
    assert_eq!(error.field, "task command");

    let error = PermissionRequest {
        detail: "x".repeat(DETAIL_MAX_BYTES + 1),
        ..permission()
    }
    .validate()
    .expect_err("overlong detail");
    assert_eq!(error.field, "permission detail");
}

#[test]
fn plan_validate_caps_items_and_step_text() {
    let plan = Plan {
        version: 1,
        items: vec![item(PlanStatus::Pending, None); PLAN_MAX_ITEMS],
    };
    assert!(plan.validate().is_ok());

    let plan = Plan {
        version: 1,
        items: vec![item(PlanStatus::Pending, None); PLAN_MAX_ITEMS + 1],
    };
    let error = plan.validate().expect_err("one step over the cap");
    assert_eq!(error.field, "plan items");
    assert_eq!(error.unit, LimitUnit::Items);

    let plan = Plan {
        version: 1,
        items: vec![PlanItem {
            content: "x".repeat(TEXT_MAX_CHARS + 1),
            ..item(PlanStatus::Pending, None)
        }],
    };
    assert_eq!(
        plan.validate().expect_err("overlong step").field,
        "plan item content"
    );
}

#[test]
fn plan_percent_averages_over_a_long_plan() {
    let plan = Plan {
        version: 1,
        items: vec![item(PlanStatus::Done, None); 9_000],
    };
    assert_eq!(plan.percent(), 100);

    let mut items = vec![item(PlanStatus::Done, None); 9_000];
    items.push(item(PlanStatus::Active, Some(0)));
    let plan = Plan { version: 1, items };
    assert_eq!(plan.percent(), 99);
}

#[test]
fn the_first_activity_starts_the_span_and_later_ones_only_extend_it() {
    let mut usage = UsageTotals::default();
    usage.mark_activity(5_000);
    assert_eq!(
        (usage.started_at_ms, usage.last_activity_ms),
        (5_000, 5_000)
    );
    usage.mark_activity(9_000);
    assert_eq!(
        (usage.started_at_ms, usage.last_activity_ms),
        (5_000, 9_000)
    );
}

#[test]
fn cache_hit_percent_caps_legacy_rows_at_100() {
    let mut usage = UsageTotals::default();
    assert_eq!(usage.cache_hit_percent(), None);

    usage.input = 200;
    usage.cache_read = 100;
    assert_eq!(usage.cache_hit_percent(), Some(50.0));

    usage.input = 100;
    usage.cache_read = 277;
    assert_eq!(usage.cache_hit_percent(), Some(100.0));
}

#[test]
fn session_meta_branch_fields_default_and_validate() {
    let base = meta();
    let json = serde_json::to_value(&base).unwrap();
    assert!(json.get("parent_session").is_none());
    assert!(json.get("branched_from_seq").is_none());
    let back: SessionMeta = serde_json::from_value(json).unwrap();
    assert_eq!(back.parent_session, None);
    assert_eq!(back.branched_from_seq, None);

    let branched = SessionMeta {
        parent_session: Some(SessionId::new("ses_parent")),
        branched_from_seq: Some(42),
        ..base
    };
    assert!(branched.validate().is_ok());
    let json = serde_json::to_value(&branched).unwrap();
    assert_eq!(json["parent_session"], "ses_parent");
    assert_eq!(json["branched_from_seq"], 42);
    assert_eq!(
        serde_json::from_value::<SessionMeta>(json).unwrap(),
        branched
    );

    let too_long = SessionMeta {
        parent_session: Some(SessionId::new("p".repeat(ID_MAX_CHARS + 1))),
        ..meta()
    };
    assert_eq!(
        too_long
            .validate()
            .expect_err("overlong parent session id")
            .field,
        "parent session id"
    );
}
