use super::*;
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, TaskId, TaskInfo, TaskStatus,
};

#[test]
fn test_render_injections_tags_and_caps() {
    let task = TaskInfo {
        id: TaskId::generate(),
        session: pled_harness_types::SessionId::generate(),
        owner: AgentId::main(),
        label: "cargo test".into(),
        command: "cargo test".into(),
        cwd: std::path::PathBuf::from("/tmp"),
        status: TaskStatus::Completed,
        backgrounded: false,
        exit_code: Some(0),
        started_at_ms: 1000,
        ended_at_ms: Some(3000),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::from("/tmp/task.log"),
        output_bytes: 100,
        acked: true,
        timed_out: false,
    };

    let agent = AgentInfo {
        id: AgentId::generate(),
        name: "sub-worker".into(),
        kind: AgentKind::Sub,
        status: AgentStatus::Finished,
        activity: None,
        started_at_ms: 1000,
        finished_at_ms: Some(2000),
        tokens_in: 50,
        tokens_out: 50,
        model: pled_harness_types::ModelRoute {
            provider: "mock".into(),
            model: "mock-model".into(),
        },
        effort: pled_harness_types::Effort::Low,
        parent: Some(AgentId::main()),
        summary: Some("done".into()),
        error: None,
    };

    let items = vec![
        Injection::TaskFinished {
            task: task.clone(),
            tail: "test passed completely".into(),
        },
        Injection::AgentFinished {
            agent: agent.clone(),
            answer: "all files modified successfully".into(),
        },
        Injection::SystemNotice("system warning".into()),
    ];

    let msg = render_injections_budgeted(&items, 1000, DEFAULT_INJECTION_BUDGET);
    assert_eq!(msg.meta.kind, MessageKind::Injected);
    assert!(msg.meta.hidden, "newly rendered injections must be hidden");
    let text = msg.text();
    assert!(text.contains("<task_finished id="));
    assert!(text.contains("label=\"cargo test\""));
    assert!(text.contains("test passed completely"));
    assert!(text.contains("<agent_finished id="));
    assert!(text.contains("name=\"sub-worker\""));
    assert!(text.contains("all files modified successfully"));
    assert!(text.contains("<notice>system warning</notice>"));

    // Test capping
    let overlong = "A".repeat(500);
    let capped_msg = render_injections(&[Injection::SystemNotice(overlong)], 100);
    let capped_text = capped_msg.text();
    assert!(capped_text.contains("characters truncated"));
    assert!(
        render_injections(&[Injection::UserSteer { admission: None }], 100)
            .text()
            .is_empty()
    );
}

#[test]
fn exchange_injections_are_tagged_whole() {
    let question = Injection::AgentQuestion {
        agent: AgentId::new("agt_1"),
        name: "tests".into(),
        call_id: CallId::new("call_1"),
        question: "Q".repeat(300),
    };
    let message = Injection::ParentMessage {
        text: "M".repeat(300),
    };
    let landed = Injection::SendLanded {
        agent: AgentId::new("agt_1"),
        name: "tests".into(),
        outcome: pled_harness_tools::SendOutcome::Resumed {
            previous_report: Some("R".repeat(300)),
        },
    };

    // Capped at the door, so the report cap does not cut them again.
    let text = render_injections(&[message, question, landed], 100).text();
    assert!(text.contains("<send_result id=\"agt_1\" name=\"tests\">"));
    assert!(text.contains("do not send the message again"));
    assert!(text.contains(&"R".repeat(300)));
    assert!(text.contains(&format!(
        "<orchestrator_message>\n{}\n</orchestrator_message>",
        "M".repeat(300)
    )));
    assert!(text.contains("<agent_question id=\"agt_1\" name=\"tests\">"));
    assert!(text.contains(&"Q".repeat(300)));
    assert!(text.contains("`agent send`"));
    assert!(!text.contains("truncated"));
}

#[test]
fn queue_reports_messages_and_retracts_questions() {
    let question = |agent: &str, call: &str| Injection::AgentQuestion {
        agent: AgentId::new(agent),
        name: agent.into(),
        call_id: CallId::new(call),
        question: "q".into(),
    };
    let queue = InjectionQueue::default();
    queue.push(question("agt_1", "c1"));
    queue.push(Injection::SystemNotice("n".into()));
    assert!(!queue.has_parent_message());
    queue.push(Injection::ParentMessage { text: "m".into() });
    assert!(queue.has_parent_message());

    queue.retract_question(&AgentId::new("agt_1"), &CallId::new("other"));
    assert_eq!(queue.drain().len(), 3);
}

/// Call ids repeat across agents (`call_0`, …): retracting one agent's
/// question must leave another's with the same id alone.
#[test]
fn a_retract_is_keyed_by_the_asking_agent() {
    let question = |agent: &str| Injection::AgentQuestion {
        agent: AgentId::new(agent),
        name: agent.into(),
        call_id: CallId::new("call_0"),
        question: "q".into(),
    };
    let queue = InjectionQueue::default();
    queue.push(question("agt_1"));
    queue.push(question("agt_2"));
    queue.retract_question(&AgentId::new("agt_1"), &CallId::new("call_0"));
    assert_eq!(queue.drain(), vec![question("agt_2")]);
}

fn finished(i: usize, answer_len: usize) -> Injection {
    Injection::AgentFinished {
        agent: AgentInfo {
            id: AgentId::new(format!("agt_{i:04}")),
            name: format!("worker-{i}"),
            kind: AgentKind::Sub,
            status: AgentStatus::Finished,
            activity: None,
            started_at_ms: 0,
            finished_at_ms: None,
            tokens_in: 0,
            tokens_out: 0,
            model: pled_harness_types::ModelRoute {
                provider: "mock".into(),
                model: "mock-model".into(),
            },
            effort: pled_harness_types::Effort::Low,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
        answer: "x".repeat(answer_len),
    }
}

#[test]
fn injection_budget_stubs_the_tail_but_keeps_every_id_in_order() {
    let items: Vec<Injection> = (0..256).map(|i| finished(i, 4000)).collect();
    let budget = 24_000;
    let text = render_injections_budgeted(&items, 4000, budget).text();
    assert!(text.len() <= budget + 300 + 256 * 120, "len {}", text.len());
    let mut last = 0;
    for i in 0..256 {
        let pos = text
            .find(&format!("id=\"agt_{i:04}\""))
            .expect("every agent id appears");
        assert!(pos >= last, "ordering preserved");
        last = pos;
    }
    assert!(text.contains("truncated=\"true\"/>"));
    assert!(text.contains("reports truncated; use `agent list`"));
}

#[test]
fn injection_under_budget_has_no_stub_or_notice() {
    let items: Vec<Injection> = (0..3).map(|i| finished(i, 100)).collect();
    let text = render_injections_budgeted(&items, 4000, 24_000).text();
    assert!(!text.contains("truncated=\"true\""));
    assert!(!text.contains("reports truncated"));
}

#[test]
fn single_item_over_budget_is_head_tail_truncated_not_dropped() {
    let text = render_injections_budgeted(&[finished(1, 50_000)], 100_000, 2_000).text();
    assert!(text.contains("id=\"agt_0001\""));
    assert!(text.contains("characters truncated"));
    assert!(!text.contains("truncated=\"true\""));
    assert!(text.len() < 3_000, "len {}", text.len());
}

#[test]
fn exchange_items_past_the_budget_are_never_stubbed() {
    let mut items: Vec<Injection> = (0..50).map(|i| finished(i, 4000)).collect();
    items.push(Injection::ParentMessage {
        text: "M".repeat(900),
    });
    items.push(Injection::AgentQuestion {
        agent: AgentId::new("agt_q"),
        name: "asker".into(),
        call_id: CallId::new("call_q"),
        question: "Q".repeat(900),
    });
    items.push(Injection::PlanReminder {
        open: vec![PlanItem {
            id: "1".into(),
            content: "finish the port".into(),
            status: pled_harness_types::PlanStatus::Pending,
            progress: None,
        }],
        attempt: 1,
        max: 2,
    });
    items.push(Injection::SystemNotice("notice past the budget".into()));
    let text = render_injections_budgeted(&items, 4000, 8_000).text();
    assert!(
        text.contains("truncated=\"true\""),
        "reports past it are stubbed"
    );
    assert!(text.contains(&"M".repeat(900)));
    assert!(text.contains(&"Q".repeat(900)));
    assert!(text.contains("finish the port"));
    assert!(text.contains("<notice>notice past the budget</notice>"));
    // 50 reports at 4k each would be 200k chars; the batch stays near the budget.
    assert!(text.len() < 8_000 + 50 * 120 + 4_000, "len {}", text.len());
}

#[test]
fn an_unset_budget_falls_back_to_the_default() {
    let mut context = pled_harness_types::ContextConfig::default();
    assert_eq!(injection_budget(&context), context.injection_budget_chars);
    context.injection_budget_chars = 0;
    assert_eq!(injection_budget(&context), DEFAULT_INJECTION_BUDGET);
    context.injection_budget_chars = 1_000;
    let items: Vec<Injection> = (0..5).map(|i| finished(i, 900)).collect();
    let text = render_for(&context, &items).text();
    assert!(
        text.contains("truncated=\"true\""),
        "the configured budget applies"
    );
}

fn task_without_exit(status: TaskStatus, timed_out: bool) -> TaskInfo {
    TaskInfo {
        id: TaskId::new("tsk_exit"),
        session: pled_harness_types::SessionId::new("ses_exit"),
        owner: AgentId::main(),
        label: "sleep 999".into(),
        command: "sleep 999".into(),
        cwd: std::path::PathBuf::from("/tmp"),
        status,
        backgrounded: true,
        exit_code: None,
        started_at_ms: 1000,
        ended_at_ms: Some(3000),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::from("/tmp/task.log"),
        output_bytes: 0,
        acked: false,
        timed_out,
    }
}

fn finished_text(task: TaskInfo, tail: &str) -> String {
    render_injections(
        &[Injection::TaskFinished {
            task,
            tail: tail.into(),
        }],
        1000,
    )
    .text()
}

#[test]
fn a_task_without_an_exit_code_never_claims_exit_zero() {
    let killed = finished_text(task_without_exit(TaskStatus::Killed, false), "");
    assert!(killed.contains("exit=\"killed\""), "{killed}");
    let timed_out = finished_text(task_without_exit(TaskStatus::Killed, true), "");
    assert!(timed_out.contains("exit=\"timed_out\""), "{timed_out}");
    let unknown = finished_text(task_without_exit(TaskStatus::Failed, false), "");
    assert!(unknown.contains("exit=\"none\""), "{unknown}");
    let mut with_code = task_without_exit(TaskStatus::Failed, false);
    with_code.exit_code = Some(2);
    assert!(finished_text(with_code, "").contains("exit=\"2\""));
}

#[test]
fn task_tails_lose_their_ansi_escapes() {
    let tail = "\u{1b}[31mFAILED\u{1b}[0m test_a\n10%\r100%";
    let text = finished_text(task_without_exit(TaskStatus::Failed, false), tail);
    assert!(text.contains("FAILED test_a"), "{text}");
    assert!(!text.contains('\u{1b}'), "{text:?}");
    let stalled = render_injections(
        &[Injection::TaskStalled {
            task: task_without_exit(TaskStatus::Running, false),
            tail: "\u{1b}[1mbuilding\u{1b}[0m".into(),
        }],
        1000,
    )
    .text();
    assert!(
        stalled.contains("building") && !stalled.contains('\u{1b}'),
        "{stalled:?}"
    );
}

#[test]
fn only_task_endings_are_task_notices() {
    let queue = InjectionQueue::default();
    queue.push(Injection::SystemNotice("x".into()));
    assert!(!queue.has_task_notice());
    queue.push(Injection::TaskStalled {
        task: task_without_exit(TaskStatus::Running, false),
        tail: String::new(),
    });
    assert!(queue.has_task_notice());
}
