//! Unit tests for pure transcript projection (`build_timeline`), tool grouping,
//! user+images merging, thinking visibility, and minimal `ListState` diff patches.

use pled_harness_app::state::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, PendingQuestions,
    Transcript,
};
use pled_harness_types::{
    AgentId, CallId, ImageRef, SessionId, TaskId, TaskInfo, TaskStatus, ToolStatus, TranscriptItem,
    TranscriptKind,
};

use crate::app::{GuiTranscriptRender, TaskTailCache, ToolDetailsCache};

use super::diff::{TimelinePatch, ToolToggleTarget, diff_timeline, last_toggleable_tool_target};
use super::model::{TimelineBuildInput, TimelineEntryKind, TimelineKey, build_timeline};

fn tool_item(
    seq: u64,
    call_id: &str,
    name: &str,
    title: &str,
    status: ToolStatus,
) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq * 1000,
        kind: TranscriptKind::ToolCall {
            call_id: CallId::new(call_id),
            name: name.to_owned(),
            title: title.to_owned(),
            intent: None,
            status,
            preview: String::new(),
            diff: None,
            duration_ms: Some(12),
            task: None,
        },
    }
}

#[test]
fn user_message_merges_following_images_cell() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1000,
        kind: TranscriptKind::User {
            text: "look at this".to_owned(),
        },
    });
    transcript.upsert(TranscriptItem {
        seq: 2,
        agent: AgentId::main(),
        ts_ms: 1001,
        kind: TranscriptKind::Images {
            images: vec![ImageRef {
                hash: "abc".to_owned(),
                mime: "image/png".to_owned(),
                width: Some(640),
                height: Some(480),
                name: Some("screen.png".to_owned()),
            }],
        },
    });

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let entries = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });

    assert_eq!(entries.len(), 1);
    match &entries[0].kind {
        TimelineEntryKind::User {
            turn_number,
            text,
            images,
            ..
        } => {
            assert_eq!(*turn_number, 1);
            assert_eq!(text, "look at this");
            assert_eq!(images.len(), 1);
            assert_eq!(images[0].width, Some(640));
        }
        other => panic!("expected User entry, got {other:?}"),
    }
}

#[test]
fn user_message_merges_the_images_and_the_files_that_follow_it() {
    use pled_harness_types::{FileKind, FileRef};

    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    let item = |seq: u64, kind: TranscriptKind| TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: 1000 + seq,
        kind,
    };
    let file = FileRef {
        path: "/srv/inbox/report.pdf".to_owned(),
        name: "report.pdf".to_owned(),
        size: 2_202_009,
        kind: FileKind::Pdf,
    };
    transcript.upsert(item(
        1,
        TranscriptKind::User {
            text: "see".to_owned(),
        },
    ));
    let before = transcript.cells[0].version;
    transcript.upsert(item(
        2,
        TranscriptKind::Images {
            images: vec![ImageRef {
                hash: "abc".to_owned(),
                mime: "image/png".to_owned(),
                width: None,
                height: None,
                name: None,
            }],
        },
    ));
    transcript.upsert(item(
        3,
        TranscriptKind::Files {
            files: vec![file.clone()],
        },
    ));
    transcript.upsert(item(
        4,
        TranscriptKind::User {
            text: "only files".to_owned(),
        },
    ));
    transcript.upsert(item(
        5,
        TranscriptKind::Files {
            files: vec![file.clone()],
        },
    ));
    assert!(
        transcript.cells[0].version != before,
        "the message redraws when its attachments land"
    );

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let entries = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });

    assert_eq!(
        entries.len(),
        2,
        "attachments are part of their message, not rows"
    );
    match (&entries[0].kind, &entries[1].kind) {
        (
            TimelineEntryKind::User {
                images: first_images,
                files: first_files,
                ..
            },
            TimelineEntryKind::User {
                images: second_images,
                files: second_files,
                ..
            },
        ) => {
            assert_eq!(first_images.len(), 1);
            assert_eq!(first_files, &vec![file.clone()]);
            assert!(second_images.is_empty());
            assert_eq!(second_files, &vec![file]);
        }
        other => panic!("expected two User entries, got {other:?}"),
    }
}

#[test]
fn consecutive_exploration_tools_group_while_errors_and_edits_stay_separate() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(tool_item(1, "c1", "grep", "grep foo", ToolStatus::Ok));
    transcript.upsert(tool_item(2, "c2", "read", "read a.rs", ToolStatus::Ok));
    transcript.upsert(tool_item(3, "c3", "read", "read b.rs", ToolStatus::Ok));
    transcript.upsert(tool_item(4, "c4", "edit", "edit a.rs", ToolStatus::Ok));
    transcript.upsert(tool_item(
        5,
        "c5",
        "read",
        "read missing.rs",
        ToolStatus::Error,
    ));

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let entries = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });

    assert_eq!(entries.len(), 3);
    assert!(matches!(
        &entries[0].kind,
        TimelineEntryKind::ToolGroup { group, .. } if group.items.len() == 3
    ));
    assert!(matches!(
        &entries[1].kind,
        TimelineEntryKind::Tool { cell_id: 4, .. }
    ));
    assert!(matches!(
        &entries[2].kind,
        TimelineEntryKind::Tool { cell_id: 5, .. }
    ));
    assert_eq!(
        last_toggleable_tool_target(&entries),
        Some(ToolToggleTarget::Tool(5))
    );
}

#[test]
fn reasoning_is_always_projected() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1000,
        kind: TranscriptKind::Reasoning {
            text: "weighing options".to_owned(),
            complete: true,
        },
    });
    transcript.upsert(TranscriptItem {
        seq: 2,
        agent: AgentId::main(),
        ts_ms: 2000,
        kind: TranscriptKind::Assistant {
            text: "Here is the answer.".to_owned(),
            complete: true,
        },
    });

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();

    // The block is always built (expandable by hand); `ui.show_thinking` only
    // decides whether a streaming thought opens by itself.
    let shown = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].key, TimelineKey::Thinking(1));
    assert_eq!(shown[1].key, TimelineKey::Assistant(2));
}

#[test]
fn diff_timeline_produces_minimal_remeasure_and_splice_patches() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1000,
        kind: TranscriptKind::User {
            text: "hi".to_owned(),
        },
    });
    transcript.upsert(TranscriptItem {
        seq: 2,
        agent: AgentId::main(),
        ts_ms: 2000,
        kind: TranscriptKind::Assistant {
            text: "Hel".to_owned(),
            complete: false,
        },
    });

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();

    let v1 = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: true,
        working_label: Some("Thinking…"),
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });

    // Identical timeline => Noop.
    assert_eq!(diff_timeline(&v1, &v1, false), TimelinePatch::Noop);

    // Streaming delta updates assistant cell 2 in place => Remeasure only that row: the
    // working row animates by itself, so a daemon event never re-measures it.
    transcript.push_delta(2, "lo!", false);
    let v2 = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: true,
        working_label: Some("Thinking…"),
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });
    assert_eq!(
        diff_timeline(&v1, &v2, false),
        TimelinePatch::Remeasure(1..2)
    );

    // Appending a new background result splices only the new tail range.
    transcript.push_cell(Cell {
        id: 0,
        kind: CellKind::BackgroundResult(BackgroundResult {
            kind: BackgroundKind::Task,
            label: "cargo test".to_owned(),
            outcome: BackgroundOutcome::Completed,
            exit_code: Some(0),
            duration_ms: 500,
        }),
        version: 0,
        ts_ms: 3000,
        stats: None,
        perm_explain: None,
    });
    let v3 = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });
    assert_eq!(
        diff_timeline(&v2, &v3, false),
        TimelinePatch::Splice {
            old_range: 2..3,
            new_count: 1,
        }
    );

    // Forced reset (session switch) => Reset.
    assert_eq!(
        diff_timeline(&v2, &v3, true),
        TimelinePatch::Reset(v3.len())
    );
}

#[test]
fn history_banner_appears_when_has_more_is_set() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.reset(
        vec![TranscriptItem {
            seq: 20,
            agent: AgentId::main(),
            ts_ms: 20_000,
            kind: TranscriptKind::User {
                text: "latest".to_owned(),
            },
        }],
        true,
    );
    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let entries = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].key, TimelineKey::HistoryBanner);
    assert_eq!(entries[1].key, TimelineKey::User(20));
}

#[test]
fn provider_wait_overrides_active_thinking_and_working_labels() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1000,
        kind: TranscriptKind::Reasoning {
            text: "planning...".to_owned(),
            complete: false,
        },
    });

    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let entries = build_timeline(&TimelineBuildInput {
        transcript: &transcript,
        tool_details: &details,
        task_tails: &TaskTailCache::default(),
        pending_questions: &questions,
        turn_active: true,
        working_label: Some("Thinking…"),
        wait_label: Some("retrying in 12s · attempt 2/5 (429)"),
        turn_started_at: None,
        effort: None,
        rail_tasks: &[],
    });

    assert_eq!(entries.len(), 2);
    assert!(matches!(
        &entries[0].kind,
        TimelineEntryKind::Thinking {
            wait_label: Some(w),
            ..
        } if w == "retrying in 12s · attempt 2/5 (429)"
    ));
    assert!(matches!(
        &entries[1].kind,
        TimelineEntryKind::Working { label, .. } if label == "retrying in 12s · attempt 2/5 (429)"
    ));
}

#[test]
fn running_tool_row_remeasures_when_the_turn_ends_under_it() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    transcript.upsert(tool_item(1, "c1", "edit", "Edit", ToolStatus::Running));
    transcript.upsert(tool_item(2, "c2", "edit", "Edit", ToolStatus::Ok));
    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let build = |turn_active| {
        build_timeline(&TimelineBuildInput {
            transcript: &transcript,
            tool_details: &details,
            task_tails: &TaskTailCache::default(),
            pending_questions: &questions,
            turn_active,
            working_label: None,
            wait_label: None,
            turn_started_at: None,
            effort: None,
            rail_tasks: &[],
        })
    };
    let live = build(true);
    let ended = build(false);
    assert_ne!(
        live[0].version, ended[0].version,
        "running row follows the turn"
    );
    assert_eq!(live[1].version, ended[1].version, "finished row does not");
    assert!(matches!(
        &live[2].kind,
        TimelineEntryKind::Working {
            awaiting_approval: false,
            ..
        }
    ));
}

#[test]
fn a_backgrounded_row_reports_how_its_task_ended() {
    use pled_harness_types::{SessionId, TaskId, TaskInfo, TaskStatus};

    let mut transcript = Transcript::<GuiTranscriptRender>::new(64);
    let mut item = tool_item(1, "c1", "bash", "bash sleep 9", ToolStatus::Backgrounded);
    if let TranscriptKind::ToolCall { task, .. } = &mut item.kind {
        *task = Some(TaskId::new("tsk_14"));
    }
    transcript.upsert(item);
    let details = ToolDetailsCache::default();
    let questions = PendingQuestions::default();
    let build = |transcript: &Transcript<GuiTranscriptRender>| {
        build_timeline(&TimelineBuildInput {
            transcript,
            tool_details: &details,
            task_tails: &TaskTailCache::default(),
            pending_questions: &questions,
            turn_active: false,
            working_label: None,
            wait_label: None,
            turn_started_at: None,
            effort: None,
            rail_tasks: &[],
        })
    };
    let chip = |entries: &[super::model::TimelineEntry]| match &entries[0].kind {
        TimelineEntryKind::Tool { row, .. } => row.background_task.as_ref().and_then(|t| t.outcome),
        other => panic!("expected a tool row, got {other:?}"),
    };

    let running = build(&transcript);
    assert_eq!(chip(&running), None);

    let finished = TaskInfo {
        id: TaskId::new("tsk_14"),
        session: SessionId::new("ses_1"),
        owner: AgentId::main(),
        label: "sleep".to_owned(),
        command: "sleep 9".to_owned(),
        cwd: std::path::PathBuf::new(),
        status: TaskStatus::Completed,
        backgrounded: true,
        exit_code: Some(0),
        started_at_ms: 1,
        ended_at_ms: Some(2),
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::new(),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    };
    assert!(transcript.apply_task_update(&finished));
    let done = build(&transcript);
    assert_eq!(chip(&done).map(|o| o.label()), Some("exit 0".to_owned()));
    assert_eq!(
        diff_timeline(&running, &done, false),
        TimelinePatch::Remeasure(0..1),
        "only the task's row is redrawn"
    );
}

fn bg_task(status: TaskStatus, label: &str) -> TaskInfo {
    TaskInfo {
        id: TaskId::new("t1"),
        session: SessionId::new("s1"),
        owner: AgentId::main(),
        label: label.to_owned(),
        command: label.to_owned(),
        cwd: std::path::PathBuf::from("/work"),
        status,
        backgrounded: true,
        exit_code: None,
        started_at_ms: 1000,
        ended_at_ms: None,
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: std::path::PathBuf::from("/tmp/t1.out"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

fn idle_timeline(
    transcript: &Transcript<GuiTranscriptRender>,
    tasks: &[TaskInfo],
) -> Vec<super::model::TimelineEntry> {
    build_timeline(&TimelineBuildInput {
        transcript,
        tool_details: &ToolDetailsCache::default(),
        task_tails: &TaskTailCache::default(),
        pending_questions: &PendingQuestions::default(),
        turn_active: false,
        working_label: None,
        wait_label: None,
        turn_started_at: None,
        effort: None,
        rail_tasks: tasks,
    })
}

#[test]
fn a_running_background_task_keeps_a_waiting_row_until_it_ends() {
    let transcript = Transcript::<GuiTranscriptRender>::new(64);
    let running = [bg_task(TaskStatus::Running, "cargo build\nsecond line")];
    let entries = idle_timeline(&transcript, &running);
    assert!(matches!(
        entries.last().map(|e| (&e.key, &e.kind)),
        Some((
            TimelineKey::Working,
            TimelineEntryKind::Working { label, awaiting_approval: false, tokens: 0, effort: None, .. }
        )) if label.contains("cargo build") && !label.contains("second line")
    ));

    let two = [running[0].clone(), {
        let mut other = bg_task(TaskStatus::Running, "npm run dev");
        other.id = TaskId::new("t2");
        other
    }];
    let entries = idle_timeline(&transcript, &two);
    assert!(matches!(
        entries.last().map(|e| &e.kind),
        Some(TimelineEntryKind::Working { label, .. }) if label.contains('2')
    ));

    let ended = [bg_task(TaskStatus::Completed, "cargo build")];
    assert!(idle_timeline(&transcript, &ended).is_empty());
    assert!(idle_timeline(&transcript, &[]).is_empty());
}
