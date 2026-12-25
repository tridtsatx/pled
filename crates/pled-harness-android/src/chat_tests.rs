use std::path::PathBuf;

use pled_harness_types::{
    AgentId, CallId, Event, ModelRoute, PermissionDecision, PermissionId, PermissionRequest, Plan,
    Question, QuestionAnswer, QuestionId, QuestionOption, QuestionOrigin, SessionId, SessionMeta,
    SessionSnapshot, ToastLevel, ToolStatus, TranscriptItem, TranscriptKind, TurnId, TurnStop,
    UsageTotals,
};

use super::*;

fn meta() -> SessionMeta {
    SessionMeta::new(
        SessionId::new("ses_1"),
        PathBuf::from("/work/app"),
        ModelRoute::new("mock", "mock-model"),
    )
}

fn snapshot(transcript: Vec<TranscriptItem>) -> SessionSnapshot {
    SessionSnapshot {
        meta: meta(),
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript,
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 1,
    }
}

fn item(seq: u64, kind: TranscriptKind) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind,
    }
}

fn user(seq: u64, text: &str) -> TranscriptItem {
    item(seq, TranscriptKind::User { text: text.into() })
}

fn assistant(seq: u64, text: &str, complete: bool) -> TranscriptItem {
    item(
        seq,
        TranscriptKind::Assistant {
            text: text.into(),
            complete,
        },
    )
}

fn tool(seq: u64, status: ToolStatus, preview: &str) -> TranscriptItem {
    item(
        seq,
        TranscriptKind::ToolCall {
            call_id: CallId::new(format!("call_{seq}")),
            name: "bash".into(),
            title: "Bash ls".into(),
            intent: None,
            status,
            preview: preview.into(),
            diff: None,
            duration_ms: None,
            task: None,
        },
    )
}

fn permission(id: &str) -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::new(id),
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: CallId::new("call_9"),
        tool: "bash".into(),
        title: "Bash: rm -rf target".into(),
        detail: "rm -rf target".into(),
        risk: None,
        created_at_ms: 1,
        project_rule: None,
    }
}

fn text_of(model: &ChatModel, ix: usize) -> String {
    match model.row(ix) {
        Some(Row::Item(TranscriptItem {
            kind: TranscriptKind::Assistant { text, .. } | TranscriptKind::User { text },
            ..
        })) => text.clone(),
        other => panic!("not a text row: {other:?}"),
    }
}

#[test]
fn a_snapshot_becomes_rows_in_order() {
    let model = ChatModel::new(snapshot(vec![user(1, "hi"), assistant(2, "hello", true)]));
    assert_eq!(model.len(), 2);
    assert_eq!(text_of(&model, 0), "hi");
    assert_eq!(text_of(&model, 1), "hello");
    assert!(model.row(2).is_none());
}

#[test]
fn deltas_append_to_the_streaming_answer_and_the_final_item_replaces_it() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "hi")]));
    model.apply(Event::ItemAdded(assistant(2, "", false)));
    model.apply(Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 2,
        text: "Hello ".into(),
    });
    model.apply(Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 2,
        text: "world".into(),
    });
    assert_eq!(text_of(&model, 1), "Hello world");
    model.apply(Event::ItemUpdated(assistant(2, "Hello world.", true)));
    assert_eq!(model.len(), 2);
    assert_eq!(text_of(&model, 1), "Hello world.");
}

#[test]
fn a_delta_changes_only_its_rows_revision() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "hi"), assistant(2, "a", false)]));
    let before = model.signature();
    model.apply(Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 2,
        text: "b".into(),
    });
    let after = model.signature();
    assert_eq!(before[0], after[0]);
    assert_eq!(before[1].0, after[1].0);
    assert_ne!(before[1].1, after[1].1);
}

#[test]
fn other_agents_and_other_items_are_ignored() {
    let mut model = ChatModel::new(snapshot(vec![assistant(2, "a", false)]));
    model.apply(Event::TextDelta {
        agent: AgentId::new("agt_1"),
        item_seq: 2,
        text: "x".into(),
    });
    model.apply(Event::TextDelta {
        agent: AgentId::main(),
        item_seq: 99,
        text: "x".into(),
    });
    let mut sub = user(3, "from a subagent");
    sub.agent = AgentId::new("agt_1");
    model.apply(Event::ItemAdded(sub));
    assert_eq!(model.len(), 1);
    assert_eq!(text_of(&model, 0), "a");
}

#[test]
fn reasoning_and_unanswered_prompts_stay_out_of_the_transcript() {
    let model = ChatModel::new(snapshot(vec![
        item(
            1,
            TranscriptKind::Reasoning {
                text: "hmm".into(),
                complete: true,
            },
        ),
        item(2, TranscriptKind::Permission(permission("perm_1"))),
        user(3, "go"),
    ]));
    assert_eq!(model.len(), 1);
}

#[test]
fn a_permission_is_a_card_until_it_is_resolved() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "go")]));
    model.apply(Event::TurnStarted {
        agent: AgentId::main(),
        turn: TurnId::new("turn_1"),
    });
    assert!(matches!(model.row(1), Some(Row::Working)));
    model.apply(Event::PermissionRequested(permission("perm_1")));
    // The daemon also files the prompt as a transcript item: it adds no second card.
    model.apply(Event::ItemAdded(item(
        2,
        TranscriptKind::Permission(permission("perm_1")),
    )));
    assert!(model.needs_answer());
    assert_eq!(model.len(), 2, "the card replaces the working row");
    assert!(matches!(
        model.row(1),
        Some(Row::Permission {
            answering: false,
            ..
        })
    ));

    model.set_answering(&PermissionId::new("perm_1"), true);
    assert!(matches!(
        model.row(1),
        Some(Row::Permission {
            answering: true,
            ..
        })
    ));

    model.apply(Event::PermissionResolved {
        permission: PermissionId::new("perm_1"),
        decision: PermissionDecision::AllowOnce,
        reason: None,
    });
    model.apply(Event::ItemUpdated(item(
        2,
        TranscriptKind::Notice {
            level: ToastLevel::Info,
            text: "Permission allowed".into(),
        },
    )));
    assert!(!model.needs_answer());
    // The notice took the prompt's place in the transcript; the turn goes on.
    assert!(matches!(
        model.row(1),
        Some(Row::Item(TranscriptItem {
            kind: TranscriptKind::Notice { .. },
            ..
        }))
    ));
    assert!(matches!(model.row(2), Some(Row::Working)));
}

#[test]
fn running_tool_output_streams_into_its_row_and_stays_bounded() {
    let mut model = ChatModel::new(snapshot(vec![tool(1, ToolStatus::Running, "")]));
    for _ in 0..10 {
        model.apply(Event::ToolOutput {
            agent: AgentId::main(),
            item_seq: 1,
            text: "x".repeat(1_000),
        });
    }
    let Some(Row::Item(TranscriptItem {
        kind: TranscriptKind::ToolCall { preview, .. },
        ..
    })) = model.row(0)
    else {
        panic!("not a tool row");
    };
    assert_eq!(preview.chars().count(), TOOL_OUTPUT_TAIL);

    // Output that arrives after the call finished is dropped.
    model.apply(Event::ItemUpdated(tool(1, ToolStatus::Ok, "done")));
    model.apply(Event::ToolOutput {
        agent: AgentId::main(),
        item_seq: 1,
        text: "late".into(),
    });
    let Some(Row::Item(TranscriptItem {
        kind: TranscriptKind::ToolCall { preview, .. },
        ..
    })) = model.row(0)
    else {
        panic!("not a tool row");
    };
    assert_eq!(preview, "done");
}

#[test]
fn turns_toggle_the_working_row_and_a_failure_shows_until_the_next_turn() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "go")]));
    model.apply(Event::TurnStarted {
        agent: AgentId::main(),
        turn: TurnId::new("t1"),
    });
    assert!(model.turn_active());
    model.apply(Event::TurnEnded {
        agent: AgentId::main(),
        turn: TurnId::new("t1"),
        usage: None,
        stop: TurnStop::Failed {
            message: "provider down".into(),
        },
    });
    assert!(!model.turn_active());
    assert!(matches!(model.row(1), Some(Row::Failure("provider down"))));
    model.apply(Event::TurnStarted {
        agent: AgentId::main(),
        turn: TurnId::new("t2"),
    });
    assert!(matches!(model.row(1), Some(Row::Working)));
    assert_eq!(model.len(), 2);
}

#[test]
fn a_racing_snapshot_cannot_erase_a_prompt_or_reopen_a_finished_turn() {
    let mut stale = snapshot(Vec::new());
    stale.turn_active = true;
    let mut model = ChatModel::new(stale.clone());
    model.apply_at(2, Event::PermissionRequested(permission("p")));
    model.apply_at(
        3,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn: TurnId::new("t"),
            stop: TurnStop::Failed {
                message: "offline".into(),
            },
            usage: None,
        },
    );
    assert!(model.refresh(stale));
    assert!(model.needs_answer());
    assert!(!model.turn_active());

    let mut current = snapshot(Vec::new());
    current.seq = 4;
    assert!(!model.refresh(current));
    model.apply_at(2, Event::PermissionRequested(permission("p")));
    assert!(!model.needs_answer());
}

#[test]
fn a_snapshot_resets_the_rows_under_new_revisions() {
    let mut model = ChatModel::new(snapshot(vec![assistant(1, "old", true)]));
    let before = model.signature();
    model.load(snapshot(vec![assistant(1, "new", true)]));
    assert_eq!(text_of(&model, 0), "new");
    assert_ne!(before, model.signature());
}

#[test]
fn the_oldest_items_go_first_past_the_cap() {
    let items = (1..=(MAX_ITEMS as u64 + 5))
        .map(|seq| user(seq, "m"))
        .collect();
    let model = ChatModel::new(snapshot(items));
    assert_eq!(model.len(), MAX_ITEMS);
    let Some(Row::Item(first)) = model.row(0) else {
        panic!("no first row");
    };
    assert_eq!(first.seq, 6);
}

#[test]
fn clearing_the_context_empties_the_chat() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "a")]));
    model.apply(Event::PermissionRequested(permission("perm_1")));
    model.apply(Event::ContextCleared);
    assert!(model.is_empty());
}

#[test]
fn a_pending_prompt_from_a_snapshot_is_a_card() {
    let mut snap = snapshot(vec![user(1, "go")]);
    snap.pending_permissions.push(permission("perm_7"));
    snap.turn_active = true;
    let model = ChatModel::new(snap);
    assert!(model.needs_answer());
    assert_eq!(model.len(), 2);
}

fn question(id: &str, multi: bool) -> Question {
    Question::new(
        QuestionId::new(id),
        QuestionOrigin::new(AgentId::main(), "main", CallId::new("call_3")),
        "Storage",
        "Which stores?",
        vec![
            QuestionOption::new("sqlite", "one file"),
            QuestionOption::new("postgres", "a server"),
            QuestionOption::new("redis", "in memory"),
        ],
        multi,
        1,
    )
    .expect("a valid question")
}

fn picked(model: &ChatModel, ix: usize) -> Vec<usize> {
    match model.row(ix) {
        Some(Row::Question { picked, .. }) => picked.to_vec(),
        other => panic!("not a question row: {other:?}"),
    }
}

#[test]
fn ticking_options_keeps_the_order_and_a_second_tap_unticks() {
    let mut model = ChatModel::new(snapshot(Vec::new()));
    let id = QuestionId::new("q1");
    model.apply(Event::QuestionAsked(question("q1", true)));
    for option in [2, 0, 1] {
        model.toggle_pick(&id, option);
    }
    assert_eq!(picked(&model, 0), [2, 0, 1]);
    model.toggle_pick(&id, 0);
    assert_eq!(picked(&model, 0), [2, 1]);
    assert_eq!(model.picks(&id), [2, 1]);
    // An option the question does not have is ignored.
    model.toggle_pick(&id, 3);
    assert_eq!(model.picks(&id), [2, 1]);
}

#[test]
fn an_answer_on_its_way_locks_the_ticks_and_a_refusal_unlocks_them() {
    let mut model = ChatModel::new(snapshot(Vec::new()));
    let id = QuestionId::new("q1");
    model.apply(Event::QuestionAsked(question("q1", true)));
    model.toggle_pick(&id, 1);
    let ticked = model.signature();
    model.set_question_answering(&id, true);
    // The card grows a line while it waits, so the list must measure it again.
    assert_ne!(model.signature(), ticked);
    model.toggle_pick(&id, 0);
    assert_eq!(model.picks(&id), [1]);
    assert!(matches!(
        model.row(0),
        Some(Row::Question {
            answering: true,
            ..
        })
    ));
    model.set_question_answering(&id, false);
    assert_eq!(model.signature(), ticked);
    model.toggle_pick(&id, 0);
    assert_eq!(model.picks(&id), [1, 0]);
}

#[test]
fn a_question_stays_until_the_daemon_resolves_it() {
    let mut snap = snapshot(Vec::new());
    snap.pending_questions.push(question("q9", false));
    snap.turn_active = true;
    let mut model = ChatModel::new(snap);
    let id = QuestionId::new("q9");
    assert!(model.is_asking(&id));
    assert!(model.needs_answer());
    // Asked again (a replay after a reconnect): still one card.
    model.apply(Event::QuestionAsked(question("q9", false)));
    assert_eq!(model.len(), 1);
    model.set_question_answering(&id, true);
    assert!(model.is_asking(&id));
    model.apply(Event::QuestionResolved {
        question: id.clone(),
        answer: QuestionAnswer::choice(0),
    });
    assert!(!model.is_asking(&id));
    // The turn runs on: the card makes way for the working row.
    assert!(matches!(model.row(0), Some(Row::Working)));
    assert_eq!(model.len(), 1);
    // Ticks of a question that is gone read as none.
    assert!(model.picks(&id).is_empty());
}

#[test]
fn images_and_files_items_render_in_transcript() {
    let img = pled_harness_types::ImageRef {
        hash: "deadbeef".into(),
        mime: "image/png".into(),
        width: Some(1080),
        height: Some(2400),
        name: Some("screen.png".into()),
    };
    let file = pled_harness_types::FileRef {
        path: "/sdcard/report.pdf".into(),
        name: "report.pdf".into(),
        size: 2048,
        kind: pled_harness_types::FileKind::Pdf,
    };
    let model = ChatModel::new(snapshot(vec![
        user(1, "See these"),
        item(
            2,
            TranscriptKind::Images {
                images: vec![img.clone()],
            },
        ),
        item(
            3,
            TranscriptKind::Files {
                files: vec![file.clone()],
            },
        ),
    ]));
    assert_eq!(model.len(), 3);
    assert!(matches!(
        model.row(1),
        Some(Row::Item(TranscriptItem {
            kind: TranscriptKind::Images { .. },
            ..
        }))
    ));
    assert!(matches!(
        model.row(2),
        Some(Row::Item(TranscriptItem {
            kind: TranscriptKind::Files { .. },
            ..
        }))
    ));
    assert_eq!(
        crate::ui::chat_rows::format_image_badge(&img),
        "screen.png (1080×2400, image/png)"
    );
    assert_eq!(
        crate::ui::chat_rows::format_file_badge(&file),
        "report.pdf (2.0 KB, pdf)"
    );
}

#[test]
fn models_updated_event_updates_catalog_even_at_seq_zero() {
    let mut model = ChatModel::new(snapshot(vec![user(1, "hi")]));
    assert!(model.models().is_empty());
    let updated = pled_harness_types::ModelInfo {
        route: ModelRoute::new("openai", "gpt-5"),
        display_name: "GPT 5".into(),
        ..Default::default()
    };
    model.apply_at(
        0,
        Event::ModelsUpdated {
            models: vec![updated.clone()],
        },
    );
    assert_eq!(model.models(), &[updated]);
}

#[test]
fn load_older_history_pages_beyond_max_items_without_evicting() {
    let mut snap = snapshot(
        (101..=(100 + MAX_ITEMS as u64))
            .map(|seq| user(seq, "recent"))
            .collect(),
    );
    snap.has_more_history = true;
    let mut model = ChatModel::new(snap);
    assert_eq!(model.len(), MAX_ITEMS);
    assert!(model.has_more_history());
    assert_eq!(model.oldest_seq(), Some(101));

    let older: Vec<TranscriptItem> = (1..=100).map(|seq| user(seq, "older")).collect();
    let added = model.prepend_history(older, false);
    assert_eq!(added, 100);
    assert_eq!(model.len(), MAX_ITEMS + 100);
    assert!(!model.has_more_history());
    assert_eq!(model.oldest_seq(), Some(1));

    // Subsequent live items keep the expanded cap instead of dropping older paged items.
    model.apply(Event::ItemAdded(user(101 + MAX_ITEMS as u64, "newest")));
    assert_eq!(model.oldest_seq(), Some(2));
}
