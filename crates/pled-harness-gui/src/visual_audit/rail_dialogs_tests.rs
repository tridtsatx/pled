//! Visual audit captures for Activity Rail, rail detail panels, dialogs, and prompt cards.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, Entity, Render, ScrollHandle, Window, div, px, size};
use pled_harness_app::state::session::PanelDiff;
use pled_harness_app::state::{FilesState, PanelState, PanelTarget, RailState};
use pled_harness_types::question::{Question, QuestionOption};
use pled_harness_types::state::{
    PermissionRequest, Plan, PlanItem, PlanStatus, ProgressSource, RiskLevel,
};
use pled_harness_types::time::now_ms;
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, BugReportPreview, CallId, DiffStat, DirEntry,
    Effort, ExplainLevel, ModelRoute, PathKind, PathPage, PermissionId, PrivacyCheckSummary,
    QuestionId, RateWindowInfo, SIDEKICK_NAME, SessionId, TaskId, TaskInfo, TaskProgress,
    TaskStatus, ToolOutputPage, TranscriptItem, TranscriptKind, UsageTotals,
};
use serde_json::json;

use crate::app::{EvictionNotice, FileViewer, GuiRenderedDiff, GuiTranscriptRender, OutputViewer};
use crate::prompts::{InlineInput, PermissionCard, QuestionCard};
use crate::shell::cli_dialog::CliDialog;
use crate::shell::eviction_dialog::EvictionDialog;
use crate::shell::layout::{RailCollapsed, RailDetail};
use crate::shell::message_jump::MessageJump;
use crate::shell::rail::{RailActions, RailModel, render_rail_overview};
use crate::shell::rail_detail::{
    RailDetailActions, RailDetailModel, TaskLogFilter, render_rail_detail,
};
use crate::shell::rail_find::{RailFindState, RailFindView};
use crate::shell::report_dialog::{ReportDialog, ReportDialogKind};
use crate::shell::setup_passphrase_dialog::SetupPassphraseDialog;
use crate::theme::{ActiveTheme as _, ThemeMode};

use super::{LocaleGuard, draw_and_save_in, new_headless, sample_diff_patch};

const SUBDIR: &str = "rail_dialogs";

fn rail_actions() -> RailActions {
    RailActions {
        on_open_detail: Rc::new(|_, _, _| {}),
        on_peek_agent: Rc::new(|_, _, _| {}),
        on_open_context: Rc::new(|_, _| {}),
        on_load_agents: Rc::new(|_, _| {}),
        on_toggle_card: Rc::new(|_, _, _, _| {}),
    }
}

fn rail_detail_actions() -> RailDetailActions {
    RailDetailActions {
        on_back: Rc::new(|_, _| {}),
        on_stop_agent: Rc::new(|_, _, _| {}),
        on_steer_agent: Rc::new(|_, _, _, _| {}),
        on_kill_task: Rc::new(|_, _, _| {}),
        on_ack_task: Rc::new(|_, _, _| {}),
        on_set_task_filter: Rc::new(|_, _, _| {}),
        on_output_nav: Rc::new(|_, _, _| {}),
        on_file_nav: Rc::new(|_, _, _| {}),
        on_file_reload: Rc::new(|_, _| {}),
        on_file_view_mode: Rc::new(|_, _, _| {}),
        on_file_copy_content: Rc::new(|_, _| {}),
        on_file_copy_path: Rc::new(|_, _| {}),
        on_preview: Rc::new(|_, _, _, _| {}),
        on_open_link: Rc::new(|_, _, _| {}),
        on_load_older_agent: Some(Rc::new(|_, _, _| {})),
    }
}

fn sample_rail_state() -> RailState {
    let now = now_ms();
    let sid = SessionId::new("audit_rail_session");
    let mut rail = RailState::default();
    rail.plan = Plan {
        version: 1,
        items: vec![
            PlanItem {
                id: "p1".to_owned(),
                content: "Проверить вёрстку карточек боковой панели и перенос кириллицы".to_owned(),
                status: PlanStatus::Done,
                progress: None,
            },
            PlanItem {
                id: "p2".to_owned(),
                content:
                    "Inspect overflow in narrow 240px Activity Rail layout with progress badge"
                        .to_owned(),
                status: PlanStatus::Active,
                progress: Some(65),
            },
            PlanItem {
                id: "p3".to_owned(),
                content: "Re-capture and verify all dialog screenshots".to_owned(),
                status: PlanStatus::Pending,
                progress: None,
            },
            PlanItem {
                id: "p4".to_owned(),
                content: "Deprecated step kept for layout check".to_owned(),
                status: PlanStatus::Cancelled,
                progress: None,
            },
        ],
    };

    rail.agents = vec![
        AgentInfo {
            id: AgentId::new("main"),
            name: "Lead".to_owned(),
            kind: AgentKind::Main,
            status: AgentStatus::Thinking,
            activity: Some("Analyzing layout constraints across 14 components".to_owned()),
            started_at_ms: now.saturating_sub(142_000),
            finished_at_ms: None,
            tokens_in: 62_400,
            tokens_out: 4_120,
            model: ModelRoute::new("anthropic", "claude-sonnet-4-6"),
            effort: Effort::High,
            parent: None,
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("sidekick_1"),
            name: SIDEKICK_NAME.to_owned(),
            kind: AgentKind::Sub,
            status: AgentStatus::WaitingParent,
            activity: Some("Waiting on permission confirmation".to_owned()),
            started_at_ms: now.saturating_sub(84_000),
            finished_at_ms: None,
            tokens_in: 18_300,
            tokens_out: 1_940,
            model: ModelRoute::new("anthropic", "claude-haiku-4-5"),
            effort: Effort::Medium,
            parent: Some(AgentId::new("main")),
            summary: None,
            error: None,
        },
        AgentInfo {
            id: AgentId::new("sub_done"),
            name: "audit-typography-long-agent-name-check".to_owned(),
            kind: AgentKind::Sub,
            status: AgentStatus::Finished,
            activity: Some("Finished checking Cyrillic glyphs".to_owned()),
            started_at_ms: now.saturating_sub(95_000),
            finished_at_ms: Some(now.saturating_sub(12_000)),
            tokens_in: 9_800,
            tokens_out: 1_120,
            model: ModelRoute::new("openai", "gpt-5-mini"),
            effort: Effort::Low,
            parent: Some(AgentId::new("main")),
            summary: Some("All headings aligned".to_owned()),
            error: None,
        },
    ];

    rail.tasks = vec![
        TaskInfo {
            id: TaskId::new("task_build"),
            session: sid.clone(),
            owner: AgentId::new("main"),
            label: "cargo test -p pled-harness-gui --lib visual_audit_long_label".to_owned(),
            command: "cargo test -p pled-harness-gui --lib --no-fail-fast -- --ignored --nocapture --test-threads=1".to_owned(),
            cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
            status: TaskStatus::Running,
            backgrounded: true,
            exit_code: None,
            started_at_ms: now.saturating_sub(48_000),
            ended_at_ms: None,
            progress: Some(TaskProgress {
                current: Some(14),
                total: Some(22),
                percent: Some(63.6),
                message: Some("compiling crates".to_owned()),
                source: ProgressSource::Parsed,
                updated_at_ms: now,
            }),
            warnings: 2,
            errors: 0,
            output_path: PathBuf::from("/tmp/task_build.log"),
            output_bytes: 18_432,
            acked: false,
            timed_out: false,
        },
        TaskInfo {
            id: TaskId::new("task_done"),
            session: sid.clone(),
            owner: AgentId::new("main"),
            label: "rustfmt --check crates/pled-harness-gui/src/shell/rail.rs".to_owned(),
            command: "rustfmt --check crates/pled-harness-gui/src/shell/rail.rs".to_owned(),
            cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
            status: TaskStatus::Completed,
            backgrounded: true,
            exit_code: Some(0),
            started_at_ms: now.saturating_sub(65_000),
            ended_at_ms: Some(now.saturating_sub(62_000)),
            progress: None,
            warnings: 0,
            errors: 0,
            output_path: PathBuf::from("/tmp/task_done.log"),
            output_bytes: 512,
            acked: true,
            timed_out: false,
        },
        TaskInfo {
            id: TaskId::new("task_fail"),
            session: sid,
            owner: AgentId::new("main"),
            label: "upload_bundle_chunked_verifier".to_owned(),
            command: "./scripts/verify_upload.sh --strict --timeout=30".to_owned(),
            cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
            status: TaskStatus::Failed,
            backgrounded: true,
            exit_code: Some(1),
            started_at_ms: now.saturating_sub(120_000),
            ended_at_ms: Some(now.saturating_sub(110_000)),
            progress: None,
            warnings: 1,
            errors: 3,
            output_path: PathBuf::from("/tmp/task_fail.log"),
            output_bytes: 4_096,
            acked: false,
            timed_out: false,
        },
    ];

    rail
}

fn sample_files_state() -> FilesState {
    let now = now_ms();
    let mut files = FilesState::default();
    let long_paths = [
        (
            "crates/pled-harness-gui/src/shell/very_deeply_nested_directory/rail_cards_layout_and_wrapping.rs",
            42,
            18,
        ),
        (
            "crates/pled-harness-gui/src/prompts/permission_render.rs",
            12,
            4,
        ),
        (
            "crates/pled-harness-gui/src/shell/setup_passphrase_dialog.rs",
            8,
            0,
        ),
    ];
    for (ix, (path, added, removed)) in long_paths.into_iter().enumerate() {
        files.apply_diff(
            "edit_file",
            &json!({ "path": path }),
            &CallId::new(format!("call_file_{ix}")),
            DiffStat { added, removed },
            now,
        );
    }
    files
}

fn sample_rail_usage() -> UsageTotals {
    UsageTotals {
        input: 94_000,
        output: 12_400,
        cache_read: 64_000,
        cache_write: 5_200,
        context_tokens: 128_400,
        context_window: Some(200_000),
        turns: 14,
        cost_usd: Some(1.38),
        unpriced_requests: 0,
        ..UsageTotals::default()
    }
}

fn sample_rate_limits() -> Vec<RateWindowInfo> {
    let future = (now_ms() / 1000) as i64 + 7_200;
    vec![
        RateWindowInfo {
            id: "five_hour_gemini".to_owned(),
            utilization: 0.52,
            resets_at: Some(future),
        },
        RateWindowInfo {
            id: "seven_day_claude/gpt".to_owned(),
            utilization: 0.85,
            resets_at: Some(future + 86_400 * 3),
        },
    ]
}

// ---------------------------------------------------------------------------
// 1. Activity Rail Overview
// ---------------------------------------------------------------------------

struct RailOverviewBoard {
    rail: RailState,
    files: FilesState,
    usage: UsageTotals,
    rate_limits: Vec<RateWindowInfo>,
    collapsed: RailCollapsed,
    width: f32,
    scroll: ScrollHandle,
}

impl RailOverviewBoard {
    fn new(width: f32) -> Self {
        Self {
            rail: sample_rail_state(),
            files: sample_files_state(),
            usage: sample_rail_usage(),
            rate_limits: sample_rate_limits(),
            collapsed: RailCollapsed::default(),
            width,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for RailOverviewBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .size_full()
            .bg(theme.bg)
            .flex()
            .flex_row()
            .justify_end()
            .child(render_rail_overview(
                RailModel {
                    rail: &self.rail,
                    models: &[],
                    usage: self.usage.clone(),
                    files: &self.files,
                    rate_limits: &self.rate_limits,
                    provider_wait: None,
                    phase_elapsed_ms: 4_200,
                    turn_elapsed_ms: Some(142_000),
                    turn_active: true,
                    active_detail: Some(&RailDetail::Agent(AgentId::new("sidekick_1"))),
                    width: px(self.width),
                    scroll_handle: self.scroll.clone(),
                    peek_anchors: Rc::new(RefCell::new(HashMap::new())),
                    collapsed: &self.collapsed,
                },
                rail_actions(),
                cx,
            ))
    }
}

fn capture_rail_overview(mode: ThemeMode, width: f32, ru: bool, name: &str) {
    let _guard = ru.then(|| LocaleGuard::set("ru"));
    let mut cx = new_headless(mode);
    let win = cx
        .open_window(size(px(width + 40.0), px(1080.0)), |_w, cx| {
            cx.new(|_| RailOverviewBoard::new(width))
        })
        .expect("open rail overview window");
    draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
}

#[test]
#[ignore]
fn audit_rail_overview() {
    capture_rail_overview(ThemeMode::Dark, 320.0, false, "rail_overview_dark");
    capture_rail_overview(ThemeMode::Light, 320.0, false, "rail_overview_light");
    capture_rail_overview(
        ThemeMode::Dark,
        240.0,
        false,
        "rail_overview_narrow_240_dark",
    );
    capture_rail_overview(ThemeMode::Dark, 240.0, true, "rail_overview_narrow_240_ru");
    capture_rail_overview(ThemeMode::Dark, 320.0, true, "rail_overview_ru");
}

// ---------------------------------------------------------------------------
// 2. Rail Detail Views
// ---------------------------------------------------------------------------

enum DetailFixture {
    FileCodeWithFind,
    FileDir,
    FileDiffWithFind,
    OutputLong,
    TaskRunning,
    AgentLive,
}

struct RailDetailBoard {
    detail: RailDetail,
    rail: RailState,
    files: FilesState,
    panel: PanelState<GuiTranscriptRender, GuiRenderedDiff>,
    output: Option<OutputViewer>,
    file: Option<FileViewer>,
    find_state: RailFindState,
    find_input: Entity<InlineInput>,
    steer_input: Entity<InlineInput>,
    focus: gpui::FocusHandle,
    scroll: ScrollHandle,
    width: f32,
}

impl RailDetailBoard {
    fn new(
        fixture: DetailFixture,
        width: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rail = sample_rail_state();
        let files = sample_files_state();
        let mut panel = PanelState::<GuiTranscriptRender, GuiRenderedDiff>::new(120);
        let mut output = None;
        let mut file = None;
        let mut find_state = RailFindState::new();
        let find_input = cx.new(|cx| InlineInput::new("Find in panel…", cx));
        let steer_input = cx.new(|cx| InlineInput::new("Steer this agent…", cx));

        let detail = match fixture {
            DetailFixture::FileCodeWithFind => {
                let path = "crates/pled-harness-gui/src/shell/rail_cards_very_long_module_name.rs";
                let mut viewer = FileViewer::new(path.to_owned());
                let _ = viewer.open();
                let code = "pub fn render_very_long_signature_with_multiple_params(\n\
                            \talpha: &str,\n\
                            \tbeta_value_without_spaces_0123456789_abcdefghijklmnopqrstuvwxyz: usize,\n\
                            ) -> Result<String, &'static str> {\n\
                            \t// Проверяем поиск и подсветку совпадений: target_match\n\
                            \tlet found = \"target_match_in_code_line_number_six\";\n\
                            \tlet second = \"another target_match occurrence\";\n\
                            \tOk(format!(\"{alpha}:{beta_value_without_spaces_0123456789_abcdefghijklmnopqrstuvwxyz}:{found}:{second}\"))\n\
                            }\n";
                viewer.apply(PathPage {
                    asked: path.to_owned(),
                    path: format!("/home/hadvart/Documents/zed/codeapp/{path}"),
                    kind: PathKind::File,
                    offset: 0,
                    next: Some(4096),
                    total_bytes: 12_480,
                    text: code.to_owned(),
                    binary: false,
                    image_base64: None,
                    entries: Vec::new(),
                    more_entries: false,
                });
                find_state.open();
                find_state.set_query("target_match");
                find_state.recompute_in_texts([code]);
                find_input.update(cx, |inp, cx| inp.set_text("target_match", _window, cx));
                file = Some(viewer);
                RailDetail::File(path.to_owned())
            }
            DetailFixture::FileDir => {
                let path = "crates/pled-harness-gui/src/shell";
                let mut viewer = FileViewer::new(path.to_owned());
                let _ = viewer.open();
                viewer.apply(PathPage {
                    asked: path.to_owned(),
                    path: format!("/home/hadvart/Documents/zed/codeapp/{path}"),
                    kind: PathKind::Dir,
                    offset: 0,
                    next: None,
                    total_bytes: 0,
                    text: String::new(),
                    binary: false,
                    image_base64: None,
                    entries: vec![
                        DirEntry {
                            name: "rail_cards_and_submodules".to_owned(),
                            dir: true,
                            bytes: 0,
                        },
                        DirEntry {
                            name: "very_long_filename_for_truncation_verification_check.rs"
                                .to_owned(),
                            dir: false,
                            bytes: 24_812,
                        },
                        DirEntry {
                            name: "report_dialog.rs".to_owned(),
                            dir: false,
                            bytes: 19_400,
                        },
                    ],
                    more_entries: false,
                });
                file = Some(viewer);
                RailDetail::File(path.to_owned())
            }
            DetailFixture::FileDiffWithFind => {
                let path = "crates/pled-harness-gui/src/shell/very_deeply_nested_directory/rail_cards_layout_and_wrapping.rs";
                panel.diff = Some(PanelDiff {
                    path: path.to_owned(),
                    patch: Some(sample_diff_patch().to_owned()),
                    status: None,
                    truncated: false,
                    note: None,
                    rendered: None,
                });
                find_state.open();
                find_state.set_query("spoiler");
                find_state.recompute_in_texts([sample_diff_patch()]);
                find_input.update(cx, |inp, cx| inp.set_text("spoiler", _window, cx));
                RailDetail::FileDiff(path.to_owned())
            }
            DetailFixture::OutputLong => {
                let call_id = CallId::new("call_out_1");
                let mut viewer = OutputViewer::new(AgentId::new("main"), call_id.clone());
                let _ = viewer.open();
                let text = "[INFO] Starting integration suite for pled-harness-gui\n\
                            UNBREAKABLE_LONG_OUTPUT_TOKEN_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_END\n\
                            {\"status\":\"ok\",\"latency_ms\":44,\"bytes\":1572864,\"note\":\"Проверка кириллицы в JSON\"}\n\
                            WARN: slow frame detected (28.4ms) during rail_overview scroll\n\
                            error[E0382]: sample diagnostic line with long path crates/pled-harness-gui/src/shell/rail_output.rs:142:9\n";
                viewer.apply(ToolOutputPage {
                    agent: AgentId::new("main"),
                    call_id: call_id.clone(),
                    offset: 0,
                    next: Some(4096),
                    total_bytes: 18_432,
                    task: Some(TaskId::new("task_build")),
                    text: text.to_owned(),
                });
                output = Some(viewer);
                RailDetail::ToolOutput(call_id)
            }
            DetailFixture::TaskRunning => {
                let tid = TaskId::new("task_build");
                let target = PanelTarget::Task(tid.clone());
                let _ = panel.lines_for(&target);
                panel.task_lines = vec![
                    "   Compiling pled-harness-types v0.1.0".to_owned(),
                    "   Compiling pled-harness-app v0.1.0".to_owned(),
                    "warning: unused variable `temp_label` in crates/pled-harness-gui/src/shell/rail_task_diff.rs".to_owned(),
                    "{\"progress\":\"14/22\",\"crate\":\"pled-harness-gui\"}".to_owned(),
                    "VERY_LONG_UNBREAKABLE_LOG_LINE_0123456789abcdefghijklmnopqrstuvwxyz_0123456789abcdefghijklmnopqrstuvwxyz".to_owned(),
                    "error: simulated test failure in ru_narrow_layout_check".to_owned(),
                ];
                panel.task_total_lines = panel.task_lines.len() as u64;
                RailDetail::Task(tid)
            }
            DetailFixture::AgentLive => {
                let aid = AgentId::new("sidekick_1");
                let tr = panel.agent_transcript_for(&aid);
                tr.reset(
                    vec![
                        TranscriptItem {
                            seq: 1,
                            agent: aid.clone(),
                            ts_ms: now_ms().saturating_sub(25_000),
                            kind: TranscriptKind::Assistant {
                                text:
                                    "Проверяю отступы и переполнение строк в правой панели (260px)."
                                        .to_owned(),
                                complete: true,
                            },
                        },
                        TranscriptItem {
                            seq: 2,
                            agent: aid.clone(),
                            ts_ms: now_ms().saturating_sub(15_000),
                            kind: TranscriptKind::Permission(PermissionRequest {
                                id: PermissionId::new("perm_peek"),
                                agent: aid.clone(),
                                agent_name: "Sidekick".to_owned(),
                                call_id: CallId::new("call_perm_peek"),
                                tool: "Bash".to_owned(),
                                title: "Run cargo check --workspace".to_owned(),
                                detail: "cargo check --workspace".to_owned(),
                                risk: Some(RiskLevel::Confirm),
                                created_at_ms: now_ms().saturating_sub(15_000),
                                project_rule: None,
                            }),
                        },
                    ],
                    true,
                );
                RailDetail::Agent(aid)
            }
        };

        Self {
            detail,
            rail,
            files,
            panel,
            output,
            file,
            find_state,
            find_input,
            steer_input,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            width,
        }
    }
}

impl Render for RailDetailBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let find_view = self.find_state.is_open().then(|| RailFindView {
            state: &self.find_state,
            input: self.find_input.clone(),
            on_step: Rc::new(|_, _, _| {}),
            on_close: Rc::new(|_, _| {}),
        });
        div()
            .size_full()
            .bg(theme.bg)
            .flex()
            .flex_row()
            .justify_end()
            .child(render_rail_detail(
                RailDetailModel {
                    detail: &self.detail,
                    rail: &self.rail,
                    files: &self.files,
                    panel: &self.panel,
                    models: &[],
                    turn_active: true,
                    task_filter: TaskLogFilter::All,
                    output: self.output.as_ref(),
                    file: self.file.as_ref(),
                    file_view: None,
                    file_content_copied: false,
                    file_path_copied: false,
                    remote_host: None,
                    file_preview: None,
                    webview: None,
                    steer_input: self.steer_input.clone(),
                    focus_handle: self.focus.clone(),
                    scroll_handle: self.scroll.clone(),
                    width: px(self.width),
                    find: find_view,
                },
                rail_detail_actions(),
                cx,
            ))
    }
}

fn capture_detail(fixture: DetailFixture, mode: ThemeMode, width: f32, ru: bool, name: &str) {
    let _guard = ru.then(|| LocaleGuard::set("ru"));
    let mut cx = new_headless(mode);
    let win = cx
        .open_window(size(px(width + 40.0), px(640.0)), |w, cx| {
            cx.new(|cx| RailDetailBoard::new(fixture, width, w, cx))
        })
        .expect("open rail detail window");
    draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
}

#[test]
#[ignore]
fn audit_rail_details() {
    capture_detail(
        DetailFixture::FileCodeWithFind,
        ThemeMode::Dark,
        360.0,
        false,
        "rail_detail_file_code_find_dark",
    );
    capture_detail(
        DetailFixture::FileCodeWithFind,
        ThemeMode::Light,
        360.0,
        false,
        "rail_detail_file_code_find_light",
    );
    capture_detail(
        DetailFixture::FileCodeWithFind,
        ThemeMode::Dark,
        280.0,
        true,
        "rail_detail_file_code_find_ru",
    );
    capture_detail(
        DetailFixture::FileDir,
        ThemeMode::Dark,
        320.0,
        false,
        "rail_detail_file_dir_dark",
    );
    capture_detail(
        DetailFixture::FileDiffWithFind,
        ThemeMode::Dark,
        360.0,
        false,
        "rail_detail_file_diff_dark",
    );
    capture_detail(
        DetailFixture::FileDiffWithFind,
        ThemeMode::Light,
        360.0,
        false,
        "rail_detail_file_diff_light",
    );
    capture_detail(
        DetailFixture::FileDiffWithFind,
        ThemeMode::Dark,
        280.0,
        true,
        "rail_detail_file_diff_ru",
    );
    capture_detail(
        DetailFixture::OutputLong,
        ThemeMode::Dark,
        360.0,
        false,
        "rail_detail_output_dark",
    );
    capture_detail(
        DetailFixture::OutputLong,
        ThemeMode::Light,
        360.0,
        false,
        "rail_detail_output_light",
    );
    capture_detail(
        DetailFixture::OutputLong,
        ThemeMode::Dark,
        280.0,
        true,
        "rail_detail_output_ru",
    );
    capture_detail(
        DetailFixture::TaskRunning,
        ThemeMode::Dark,
        360.0,
        false,
        "rail_detail_task_dark",
    );
    capture_detail(
        DetailFixture::TaskRunning,
        ThemeMode::Light,
        360.0,
        false,
        "rail_detail_task_light",
    );
    capture_detail(
        DetailFixture::TaskRunning,
        ThemeMode::Dark,
        260.0,
        true,
        "rail_detail_task_ru_260",
    );
    capture_detail(
        DetailFixture::AgentLive,
        ThemeMode::Dark,
        360.0,
        false,
        "rail_detail_agent_dark",
    );
    capture_detail(
        DetailFixture::AgentLive,
        ThemeMode::Dark,
        280.0,
        true,
        "rail_detail_agent_ru",
    );
}

// ---------------------------------------------------------------------------
// 3. Dialogs
// ---------------------------------------------------------------------------

struct DialogHost<V: Render + 'static> {
    view: Entity<V>,
}

impl<V: Render + 'static> Render for DialogHost<V> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .relative()
            .size_full()
            .bg(theme.bg)
            .child(self.view.clone())
    }
}

fn capture_dialog<V: Render + 'static>(
    mode: ThemeMode,
    ru: bool,
    win_size: (f32, f32),
    name: &str,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) {
    let _guard = ru.then(|| LocaleGuard::set("ru"));
    let mut cx = new_headless(mode);
    let win = cx
        .open_window(size(px(win_size.0), px(win_size.1)), |w, cx| {
            let view = cx.new(|cx| build(w, cx));
            cx.new(|_| DialogHost { view })
        })
        .expect("open dialog window");
    draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
}

#[test]
#[ignore]
fn audit_dialogs() {
    // CliDialog
    capture_dialog(
        ThemeMode::Dark,
        false,
        (680.0, 480.0),
        "dialog_cli_dark",
        |w, cx| {
            CliDialog::new(
                PathBuf::from("/Applications/Pled.app/Contents/MacOS/pled"),
                true,
                w,
                cx,
            )
        },
    );
    capture_dialog(
        ThemeMode::Light,
        false,
        (680.0, 480.0),
        "dialog_cli_light",
        |w, cx| {
            CliDialog::new(
                PathBuf::from("/Applications/Pled.app/Contents/MacOS/pled"),
                true,
                w,
                cx,
            )
        },
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (460.0, 480.0),
        "dialog_cli_ru",
        |w, cx| {
            CliDialog::new(
                PathBuf::from("/Applications/Pled.app/Contents/MacOS/pled"),
                true,
                w,
                cx,
            )
        },
    );

    // EvictionDialog
    capture_dialog(
        ThemeMode::Dark,
        false,
        (680.0, 480.0),
        "dialog_eviction_dark",
        |w, cx| {
            EvictionDialog::new(
                EvictionNotice {
                    provider: "claude-sub".to_owned(),
                    cap: 3,
                },
                true,
                w,
                cx,
            )
        },
    );
    capture_dialog(
        ThemeMode::Light,
        false,
        (680.0, 480.0),
        "dialog_eviction_light",
        |w, cx| {
            EvictionDialog::new(
                EvictionNotice {
                    provider: "antigravity".to_owned(),
                    cap: 2,
                },
                true,
                w,
                cx,
            )
        },
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (440.0, 480.0),
        "dialog_eviction_ru",
        |w, cx| {
            EvictionDialog::new(
                EvictionNotice {
                    provider: "claude-sub".to_owned(),
                    cap: 3,
                },
                true,
                w,
                cx,
            )
        },
    );

    // ReportDialog
    capture_dialog(
        ThemeMode::Dark,
        false,
        (720.0, 720.0),
        "dialog_report_bug_dark",
        |w, cx| {
            let mut dlg = ReportDialog::new(
                ReportDialogKind::Bug,
                Some("Crash when opening very long diff inside narrow rail".to_owned()),
                w,
                cx,
            );
            dlg.set_preview(
                BugReportPreview {
                    payload_json: "{\n  \"category\": \"ui\",\n  \"os\": \"linux\"\n}".to_owned(),
                    privacy: PrivacyCheckSummary {
                        checked_bytes: 1280,
                        scrubbed_log_lines: 18,
                        dropped_log_lines: 2,
                        diagnostics_included: true,
                        passed: true,
                        violation: None,
                    },
                },
                cx,
            );
            dlg
        },
    );
    capture_dialog(
        ThemeMode::Light,
        false,
        (720.0, 720.0),
        "dialog_report_bug_light",
        |w, cx| {
            let mut dlg = ReportDialog::new(
                ReportDialogKind::Bug,
                Some("Secret token check failure".to_owned()),
                w,
                cx,
            );
            dlg.set_preview(
                BugReportPreview {
                    payload_json: "{}".to_owned(),
                    privacy: PrivacyCheckSummary {
                        checked_bytes: 640,
                        scrubbed_log_lines: 4,
                        dropped_log_lines: 0,
                        diagnostics_included: true,
                        passed: false,
                        violation: Some("detected potential API key in description".to_owned()),
                    },
                },
                cx,
            );
            dlg
        },
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (500.0, 620.0),
        "dialog_report_feedback_ru",
        |w, cx| {
            ReportDialog::new(
                ReportDialogKind::Feedback,
                Some("Очень удобно видеть прогресс задач в правой панели, но на узком экране кнопки обрезаются.".to_owned()),
                w,
                cx,
            )
        },
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (420.0, 640.0),
        "dialog_report_bug_ru_narrow",
        |w, cx| {
            let mut dlg = ReportDialog::new(
                ReportDialogKind::Bug,
                Some("Проверка узкого диалога отчёта об ошибке".to_owned()),
                w,
                cx,
            );
            dlg.set_preview(
                BugReportPreview {
                    payload_json: "{}".to_owned(),
                    privacy: PrivacyCheckSummary {
                        checked_bytes: 2048,
                        scrubbed_log_lines: 12,
                        dropped_log_lines: 1,
                        diagnostics_included: true,
                        passed: true,
                        violation: None,
                    },
                },
                cx,
            );
            dlg
        },
    );

    // SetupPassphraseDialog
    capture_dialog(
        ThemeMode::Dark,
        false,
        (600.0, 420.0),
        "dialog_passphrase_dark",
        |w, cx| SetupPassphraseDialog::new("-----BEGIN AGE ENCRYPTED FILE-----".to_owned(), w, cx),
    );
    capture_dialog(
        ThemeMode::Light,
        false,
        (600.0, 420.0),
        "dialog_passphrase_light",
        |w, cx| {
            let mut dlg =
                SetupPassphraseDialog::new("-----BEGIN AGE ENCRYPTED FILE-----".to_owned(), w, cx);
            dlg.set_error("Invalid passphrase — please try again".to_owned(), cx);
            dlg
        },
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (360.0, 420.0),
        "dialog_passphrase_ru_narrow",
        |w, cx| {
            let mut dlg =
                SetupPassphraseDialog::new("-----BEGIN AGE ENCRYPTED FILE-----".to_owned(), w, cx);
            dlg.set_error(
                "Неверный пароль для расшифровки файла конфигурации".to_owned(),
                cx,
            );
            dlg
        },
    );

    // MessageJump
    let jump_msgs = || {
        vec![
            (
                1,
                1,
                "Проверь вёрстку правой панели и очень длинное сообщение которое не должно ломать высоту строки списка".to_owned(),
            ),
            (
                4,
                2,
                "fix overflow in permission card command box with super_long_unbreakable_argument_0123456789".to_owned(),
            ),
            (
                7,
                3,
                "Сделай скриншоты всех диалогов в тёмной и светлой темах".to_owned(),
            ),
            (
                12,
                124,
                "Run cargo test --lib visual_audit::rail_dialogs_tests".to_owned(),
            ),
        ]
    };
    capture_dialog(
        ThemeMode::Dark,
        false,
        (720.0, 480.0),
        "dialog_message_jump_dark",
        move |w, cx| MessageJump::new(jump_msgs(), w, cx),
    );
    capture_dialog(
        ThemeMode::Light,
        false,
        (720.0, 480.0),
        "dialog_message_jump_light",
        move |w, cx| MessageJump::new(jump_msgs(), w, cx),
    );
    capture_dialog(
        ThemeMode::Dark,
        true,
        (460.0, 480.0),
        "dialog_message_jump_ru",
        move |w, cx| MessageJump::new(jump_msgs(), w, cx),
    );
}

// ---------------------------------------------------------------------------
// 4. PermissionCard & QuestionCard
// ---------------------------------------------------------------------------

struct PromptHost {
    card: gpui::AnyView,
}

impl Render for PromptHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .size_full()
            .bg(theme.bg)
            .p(theme.spacing.s12)
            .flex()
            .flex_col()
            .child(self.card.clone())
    }
}

fn capture_prompt(
    mode: ThemeMode,
    ru: bool,
    width: f32,
    height: f32,
    name: &str,
    build: impl FnOnce(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static,
) {
    let _guard = ru.then(|| LocaleGuard::set("ru"));
    let mut cx = new_headless(mode);
    let win = cx
        .open_window(size(px(width), px(height)), |w, cx| {
            let card = build(w, cx);
            cx.new(|_| PromptHost { card })
        })
        .expect("open prompt window");
    draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
}

#[test]
#[ignore]
fn audit_prompts() {
    let now = now_ms();
    let cmd_req = move || {
        PermissionRequest {
        id: PermissionId::new("perm_cmd"),
        agent: AgentId::new("main"),
        agent_name: "Lead".to_owned(),
        call_id: CallId::new("call_perm_cmd"),
        tool: "Bash".to_owned(),
        title: "Run deployment verification script".to_owned(),
        detail: "curl -sS https://example.com/api/v1/upload?token=super_long_unbreakable_query_parameter_0123456789abcdefghijklmnopqrstuvwxyz_0123456789abcdefghijklmnopqrstuvwxyz --header X-Long-Header-Value:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\nRisk: Sends network request to an external host with custom headers.".to_owned(),
        risk: Some(RiskLevel::Catastrophic),
        created_at_ms: now,
        project_rule: Some("bash:curl *".to_owned()),
    }
    };

    let edit_req = move || PermissionRequest {
        id: PermissionId::new("perm_edit"),
        agent: AgentId::new("sidekick_1"),
        agent_name: "Sidekick".to_owned(),
        call_id: CallId::new("call_perm_edit"),
        tool: "Edit".to_owned(),
        title: "Edit: crates/pled-harness-gui/src/widgets/spoiler.rs".to_owned(),
        detail: sample_diff_patch().to_owned(),
        risk: Some(RiskLevel::Confirm),
        created_at_ms: now,
        project_rule: None,
    };

    // PermissionCard: Command + Explain Done
    capture_prompt(
        ThemeMode::Dark,
        false,
        680.0,
        520.0,
        "perm_command_explain_done_dark",
        move |w, cx| {
            let req = cmd_req();
            let card = cx.new(|cx| {
                let mut c = PermissionCard::new(req, w, cx);
                c.set_explanation(
                    "This command performs an HTTP GET request to an external endpoint with a long query parameter. Verify the host is trusted before allowing.",
                    Some(ExplainLevel::High),
                    cx,
                );
                c
            });
            card.into()
        },
    );

    // PermissionCard: Command + Explain Requested + narrow 360px + ru
    capture_prompt(
        ThemeMode::Dark,
        true,
        360.0,
        560.0,
        "perm_command_explain_req_ru_360",
        move |w, cx| {
            let req = cmd_req();
            let card = cx.new(|cx| {
                let mut c = PermissionCard::new(req, w, cx);
                c.set_explain_requested(cx);
                c
            });
            card.into()
        },
    );

    // PermissionCard: Edit diff dark & light & narrow ru 360
    capture_prompt(
        ThemeMode::Dark,
        false,
        680.0,
        480.0,
        "perm_edit_diff_dark",
        move |w, cx| {
            let req = edit_req();
            cx.new(|cx| PermissionCard::new(req, w, cx)).into()
        },
    );
    capture_prompt(
        ThemeMode::Light,
        false,
        680.0,
        480.0,
        "perm_edit_diff_light",
        move |w, cx| {
            let req = edit_req();
            cx.new(|cx| PermissionCard::new(req, w, cx)).into()
        },
    );
    capture_prompt(
        ThemeMode::Dark,
        true,
        360.0,
        560.0,
        "perm_edit_diff_ru_360",
        move |w, cx| {
            let req = edit_req();
            let card = cx.new(|cx| {
                let mut c = PermissionCard::new(req, w, cx);
                c.set_explanation(
                    "Изменяется реализация маскирования заголовков в spoiler.rs без удаления существующих тестов.",
                    Some(ExplainLevel::Low),
                    cx,
                );
                c
            });
            card.into()
        },
    );

    // QuestionCard: Single select
    let q_single = move || {
        vec![Question {
            id: QuestionId::new("q_1"),
            agent: AgentId::new("main"),
            agent_name: "Lead".to_owned(),
            call_id: CallId::new("call_q_1"),
            header: "Layout".to_owned(),
            question: "Which wrapping strategy should we apply to long unbreakable command tokens?"
                .to_owned(),
            multi_select: false,
            created_at_ms: now,
            options: vec![
                QuestionOption {
                    label: "Wrap inside bounded box".to_owned(),
                    description: "Keeps the full command readable without horizontal clipping."
                        .to_owned(),
                    recommended: true,
                },
                QuestionOption {
                    label: "Horizontal scroll".to_owned(),
                    description: "Preserves exact command spacing with an inner scroll area."
                        .to_owned(),
                    recommended: false,
                },
            ],
        }]
    };

    // QuestionCard: Multi select + multi step
    let q_multi = move || {
        vec![
            Question {
                id: QuestionId::new("q_m1"),
                agent: AgentId::new("main"),
                agent_name: "Lead".to_owned(),
                call_id: CallId::new("call_q_m1"),
                header: "Проверки".to_owned(),
                question:
                    "Какие состояния карточки разрешения и вопросов нужно дополнительно переснять?"
                        .to_owned(),
                multi_select: true,
                created_at_ms: now,
                options: vec![
                    QuestionOption {
                        label: "Узкий экран 360px с русской локалью".to_owned(),
                        description: "Проверяем перенос чипов и кнопок в заголовке и подвале."
                            .to_owned(),
                        recommended: true,
                    },
                    QuestionOption {
                        label: "Светлая тема с объяснением риска".to_owned(),
                        description: "Проверяем контраст жёлтых и красных бейджей.".to_owned(),
                        recommended: false,
                    },
                    QuestionOption {
                        label: "Свободный текстовый ввод".to_owned(),
                        description: "Проверяем поле ввода и выделение рамкой.".to_owned(),
                        recommended: false,
                    },
                ],
            },
            Question {
                id: QuestionId::new("q_m2"),
                agent: AgentId::new("main"),
                agent_name: "Lead".to_owned(),
                call_id: CallId::new("call_q_m2"),
                header: "Шаг 2".to_owned(),
                question: "Второй вопрос для отображения индикатора прогресса".to_owned(),
                multi_select: false,
                created_at_ms: now,
                options: vec![QuestionOption {
                    label: "Да".to_owned(),
                    description: String::new(),
                    recommended: true,
                }],
            },
        ]
    };

    capture_prompt(
        ThemeMode::Dark,
        false,
        680.0,
        420.0,
        "question_single_dark",
        move |w, cx| cx.new(|cx| QuestionCard::new(q_single(), w, cx)).into(),
    );
    capture_prompt(
        ThemeMode::Light,
        false,
        680.0,
        460.0,
        "question_multi_light",
        move |w, cx| cx.new(|cx| QuestionCard::new(q_multi(), w, cx)).into(),
    );
    capture_prompt(
        ThemeMode::Dark,
        true,
        360.0,
        560.0,
        "question_multi_ru_360",
        move |w, cx| cx.new(|cx| QuestionCard::new(q_multi(), w, cx)).into(),
    );
}
