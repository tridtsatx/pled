//! Fixture builders shared by the snapshot tests and the `#[ignore]`d
//! gallery. Public API only, so the pair can be dropped into an older
//! checkout to render "before" shots. Each test crate uses a subset.
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::Instant;

use pled_harness_client::{ClientEvent, ClientEventContext};
use pled_harness_tui::layout::ScreenLayout;
use pled_harness_tui::state::AppState;
use pled_harness_tui::ui;
use pled_harness_types::ids::{AgentId, SessionId, TaskId};
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{
    AgentKind, AgentStatus, Mode, PlanStatus, ProgressSource, TaskProgress, TaskStatus,
};
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{
    AgentInfo, Config, Plan, PlanItem, SessionMeta, SessionSnapshot, TaskInfo, TranscriptItem,
    TranscriptKind, UsageTotals,
};
use ratatui::Frame;

pub fn make_task(
    id: &str,
    label: &str,
    status: TaskStatus,
    progress: Option<TaskProgress>,
    started: u64,
    ended: Option<u64>,
    errors: u32,
) -> TaskInfo {
    TaskInfo {
        id: TaskId::new(id),
        session: SessionId::new("ses_abcdef123"),
        owner: AgentId::main(),
        label: label.into(),
        command: label.into(),
        cwd: PathBuf::from("/home/user/project"),
        status,
        backgrounded: true,
        exit_code: if status == TaskStatus::Failed {
            Some(1)
        } else {
            Some(0)
        },
        started_at_ms: started,
        ended_at_ms: ended,
        progress,
        warnings: 0,
        errors,
        output_path: PathBuf::from("/tmp/task.log"),
        output_bytes: 1024,
        acked: false,
        timed_out: false,
    }
}

pub fn make_base_snapshot() -> SessionSnapshot {
    let now = pled_harness_types::time::now_ms();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let cwd = PathBuf::from(home).join("zed/pled");

    let meta = SessionMeta {
        name: Some("Refactor TUI layout".into()),
        git_branch: Some("master".into()),
        created_at_ms: now - 120_000,
        updated_at_ms: now - 1000,
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("ses_abcdef123"),
            cwd,
            ModelRoute::new("anthropic", "claude-3-7-sonnet"),
        )
    };

    let plan = Plan {
        version: 1,
        items: vec![
            PlanItem {
                id: "1".into(),
                content: "Read codebase & analyze architecture".into(),
                status: PlanStatus::Done,
                progress: None,
            },
            PlanItem {
                id: "2".into(),
                content: "Implement TUI layout & widgets".into(),
                status: PlanStatus::Active,
                progress: Some(60),
            },
            PlanItem {
                id: "3".into(),
                content: "Add key bindings & event loop".into(),
                status: PlanStatus::Pending,
                progress: None,
            },
            PlanItem {
                id: "4".into(),
                content: "Write unit tests & snapshot tests".into(),
                status: PlanStatus::Pending,
                progress: None,
            },
        ],
    };

    let agents = vec![
        AgentInfo {
            id: AgentId::main(),
            name: "main".into(),
            kind: AgentKind::Main,
            status: AgentStatus::Thinking,
            activity: Some("thinking".into()),
            started_at_ms: now - 400,
            finished_at_ms: Some(now),
            tokens_in: 5400,
            tokens_out: 1200,
            model: ModelRoute::new("anthropic", "claude-3-7-sonnet"),
            effort: Effort::High,
            parent: None,
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("agt_1"),
            name: "indexer".into(),
            kind: AgentKind::Sub,
            status: AgentStatus::Finished,
            activity: Some("scanned 142 files".into()),
            started_at_ms: now - 2000,
            finished_at_ms: Some(now - 1600),
            tokens_in: 12000,
            tokens_out: 340,
            model: ModelRoute::new("anthropic", "claude-3-7-sonnet"),
            effort: Effort::Low,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("agt_2"),
            name: "parser".into(),
            kind: AgentKind::Sub,
            status: AgentStatus::Finished,
            activity: Some("parsed syntax trees".into()),
            started_at_ms: now - 1800,
            finished_at_ms: Some(now - 1400),
            tokens_in: 8500,
            tokens_out: 512,
            model: ModelRoute::new("anthropic", "claude-3-7-sonnet"),
            effort: Effort::Low,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("agt_3"),
            name: "codegen".into(),
            kind: AgentKind::Sub,
            status: AgentStatus::RunningTool,
            activity: Some("writing ui/rail.rs".into()),
            started_at_ms: now - 107_000,
            finished_at_ms: None,
            tokens_in: 9100,
            tokens_out: 2400,
            model: ModelRoute::new("anthropic", "claude-3-7-sonnet"),
            effort: Effort::High,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("agt_4"),
            name: "tester".into(),
            kind: AgentKind::Sub,
            status: AgentStatus::RunningTool,
            activity: Some("cargo test -p pled-harness-tui".into()),
            started_at_ms: now - 23_000,
            finished_at_ms: None,
            tokens_in: 4200,
            tokens_out: 180,
            model: ModelRoute::new("anthropic", "claude-3-7-sonnet"),
            effort: Effort::Medium,
            parent: Some(AgentId::main()),
            summary: None,
            error: None,
        },
    ];

    let prog = TaskProgress {
        current: Some(214),
        total: Some(380),
        percent: None,
        message: None,
        source: ProgressSource::Reported,
        updated_at_ms: now - 10_000,
    };
    let tasks = vec![make_task(
        "tsk_1",
        "cargo test --all",
        TaskStatus::Running,
        Some(prog),
        now - 12_000,
        None,
        0,
    )];

    let usage = UsageTotals {
        input: 214_000,
        output: 12_400,
        reasoning: 8_100,
        cache_read: 152_000,
        cache_write: 61_000,
        cost_usd: Some(1.84),
        unpriced_requests: 0,
        turns: 18,
        warm_pings: 0,
        context_tokens: 10_700,
        context_window: Some(1_000_000),
        started_at_ms: now - 120_000,
        last_activity_ms: now - 1000,
    };

    let transcript = vec![
        TranscriptItem {
            seq: 1,
            agent: AgentId::main(),
            ts_ms: 1000,
            kind: TranscriptKind::User {
                text: "Refactor TUI layout and split into modules".into(),
            },
        },
        TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 1010,
            kind: TranscriptKind::Assistant {
                text: "I'll help you organize the TUI crate with a persistent rail and separate dialog column.".into(),
                complete: true,
            },
        },
        TranscriptItem {
            seq: 3,
            agent: AgentId::main(),
            ts_ms: 1020,
            kind: TranscriptKind::ToolCall {
                call_id: "call_1".into(),
                name: "read_file".into(),
                title: "crates/pled-harness-tui/src/layout.rs".into(),
                intent: None,
                status: ToolStatus::Ok,
                preview: "pub fn compute(area: Rect) -> ScreenLayout...".into(),
                diff: None,
                duration_ms: Some(120),
                task: None,
            },
        },
    ];

    SessionSnapshot {
        pending_questions: Vec::new(),
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 10,
        meta,
        transcript,
        has_more_history: false,
        turn_active: true,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        plan,
        agents,
        next_agent: None,
        tasks,
        usage,
        pending_permissions: vec![],
    }
}

pub fn create_state(cols: u16, rows: u16, snapshot: SessionSnapshot) -> AppState {
    let mut config = Config::default();
    // Pin the colour mode so the drawn styles do not follow COLORTERM.
    config.ui.color = "truecolor".into();
    let mut state = AppState::new(config, "0.1.0-dev".into(), cols, rows);
    // The mascot is random per run; pin it so snapshots stay deterministic.
    state.mascot = pled_harness_tui::ui::mascot::MascotKind::Pacman;
    let now = Instant::now();
    state.apply_client_event(
        ClientEvent::Snapshot {
            context: ClientEventContext::unscoped(),
            snapshot,
        },
        now,
    );
    state.turn_started_at = None;
    // The phrase of the day rotates daily; pin it so snapshots stay deterministic.
    if let Some(header) = state.transcript.header.as_mut() {
        header.day = 0;
    }
    // The welcome cascade plays for the first 400 ms; pin the start back so
    // the header is fully arrived and snapshots stay deterministic.
    state.started_at = Instant::now() - std::time::Duration::from_secs(60);
    // The event loop refreshes the activity phase before every draw; these tests
    // drive `ui::draw` directly, so they have to do the same.
    state.tick_phase(now);
    state
}

/// Tests that set `focus` directly skip the event loop, so the first draw would
/// record a fresh `overlay_since` and the overlay would render mid-unfold.
/// Marking the layer already seen keeps the snapshot at full size.
pub fn settle_focus(state: &mut AppState) {
    state.last_focus_key = pled_harness_tui::ui::focus_key(&state.focus);
}

pub fn prepare_and_draw_frame(frame: &mut Frame<'_>, state: &mut AppState) -> ScreenLayout {
    let prepared = ui::prepare_frame(frame.area(), state, Instant::now());
    ui::draw(frame, state, &prepared)
}

/// The session `mockMain` (the approved redesign mockup) draws: one user
/// message, an answer with inline code, a bash card and an edit card with a
/// diff, a warning notice, a five-step plan, two working subagents, a
/// finished background check and the session totals.
pub fn make_mockup_snapshot() -> SessionSnapshot {
    let now = pled_harness_types::time::now_ms();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let meta = SessionMeta {
        git_branch: Some("dev".into()),
        created_at_ms: now - 840_000,
        updated_at_ms: now - 1000,
        effort: Effort::High,
        mode: Mode::Build,
        ..SessionMeta::new(
            SessionId::new("pled-1a2b3c4d-3f2a"),
            PathBuf::from(home).join("Documents/zed/codeapp"),
            ModelRoute::new("anthropic", "claude-opus-5-5"),
        )
    };
    let item = |id: &str, content: &str, status| PlanItem {
        id: id.into(),
        content: content.into(),
        status,
        progress: None,
    };
    let plan = Plan {
        version: 1,
        items: vec![
            item("1", "find the olive source", PlanStatus::Done),
            item("2", "derive a neutral palette", PlanStatus::Done),
            item("3", "graphite theme", PlanStatus::Active),
            item("4", "settings screen", PlanStatus::Pending),
            item("5", "model picker", PlanStatus::Pending),
        ],
    };
    let agent = |id: AgentId, name: &str, model: &str, activity: &str, ago: u64| AgentInfo {
        kind: if id.is_main() {
            AgentKind::Main
        } else {
            AgentKind::Sub
        },
        id,
        name: name.into(),
        status: AgentStatus::RunningTool,
        activity: Some(activity.into()),
        started_at_ms: now - ago,
        finished_at_ms: None,
        tokens_in: 4200,
        tokens_out: 300,
        model: ModelRoute::new("anthropic", model),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    };
    let agents = vec![
        agent(
            AgentId::main(),
            "main",
            "claude-opus-5-5",
            "thinking",
            14_000,
        ),
        agent(
            AgentId::new("agt_1"),
            "explore omp tui",
            "claude-opus",
            "reading theme/…",
            72_400,
        ),
        agent(
            AgentId::new("agt_2"),
            "check palettes",
            "claude-sonnet",
            "rg surface",
            24_400,
        ),
    ];
    let tasks = vec![make_task(
        "tsk_1",
        "cargo check -p tui",
        TaskStatus::Completed,
        None,
        now - 60_000,
        Some(now - 30_000),
        0,
    )];
    let usage = UsageTotals {
        input: 182_000,
        output: 9_000,
        reasoning: 1_200,
        cache_read: 120_000,
        cache_write: 30_000,
        cost_usd: Some(0.84),
        turns: 3,
        context_tokens: 420_000,
        context_window: Some(1_000_000),
        started_at_ms: now - 840_000,
        last_activity_ms: now,
        warm_pings: 0,
        unpriced_requests: 0,
    };
    let at = |seq: u64, kind: TranscriptKind| TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: 1000 + seq,
        kind,
    };
    let tool = |id: &str, name: &str, title: &str, preview: &str| TranscriptKind::ToolCall {
        call_id: id.into(),
        name: name.into(),
        title: title.into(),
        intent: None,
        status: ToolStatus::Ok,
        preview: preview.into(),
        diff: None,
        duration_ms: None,
        task: None,
    };
    let mut bash = tool(
        "call_1",
        "bash",
        "bash rg -n SURFACE_MIX crates/",
        "crates/pled-harness-render/src/theme_derive.rs:66: const SURFACE_MIX: f32 = 0.35;\n\
         crates/pled-harness-render/src/theme_derive.rs:71:     mix(sel, faint, SURFACE_MIX)\n\
         [exit code 0]",
    );
    if let TranscriptKind::ToolCall { duration_ms, .. } = &mut bash {
        *duration_ms = Some(200);
    }
    let mut edit = tool(
        "call_2",
        "edit",
        "Edit crates/pled-harness-render/src/palettes.rs",
        "--- a/crates/pled-harness-render/src/palettes.rs\n\
         +++ b/crates/pled-harness-render/src/palettes.rs\n\
         @@ -22,3 +22,3 @@\n     name: \"graphite\",\n\
         -    surface: derive(SURFACE_MIX),\n\
         +    surface: rgb(0x14, 0x17, 0x1c),\n     panel:   rgb(0x0e, 0x10, 0x14),\n",
    );
    if let TranscriptKind::ToolCall {
        diff, duration_ms, ..
    } = &mut edit
    {
        *diff = Some(pled_harness_types::transcript::DiffStat {
            added: 1,
            removed: 1,
        });
        *duration_ms = Some(30);
    }
    let transcript = vec![
        at(
            1,
            TranscriptKind::User {
                text: "the background is swampy. mock up a cleaner theme and an omp-style model picker"
                    .into(),
            },
        ),
        at(
            2,
            TranscriptKind::Assistant {
                text: "The olive tint comes from the derived `surface` colour. Checking where it is mixed:"
                    .into(),
                complete: true,
            },
        ),
        at(3, bash),
        at(4, edit),
        at(
            5,
            TranscriptKind::Notice {
                level: pled_harness_types::ToastLevel::Warn,
                text: "daemon was running an older build · restarted it, session reattached\n\
                       0.4.1 → 0.5.0 · protocol 13 → 14"
                    .into(),
            },
        ),
    ];

    SessionSnapshot {
        pending_questions: Vec::new(),
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 10,
        meta,
        transcript,
        has_more_history: false,
        turn_active: true,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        plan,
        agents,
        next_agent: None,
        tasks,
        usage,
        pending_permissions: vec![],
    }
}
