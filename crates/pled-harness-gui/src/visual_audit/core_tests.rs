//! Core visual audit captures moved verbatim from visual_audit_tests.rs.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, Render, ScrollHandle, SharedString, Window, div, point, px, size,
};
use pled_harness_app::state::{Connection, FilesState, RailState};
use pled_harness_types::question::{Question, QuestionOption};
use pled_harness_types::state::{PermissionRequest, Plan, PlanItem, PlanStatus, RiskLevel};
use pled_harness_types::time::now_ms;
use pled_harness_types::{
    AgentId, CallId, Effort, PermissionId, QuestionId, SessionId, UsageTotals,
};

use crate::app::AppModel;
use crate::composer::{Composer, ComposerFile};
use crate::markdown::MarkdownView;
use crate::overlays::sessions::{SessionEntry, SessionStatus, SessionSwitcher};
use crate::prompts::{PermissionCard, QuestionCard};
use crate::shell::layout::{DockLayout, RailCollapsed};
use crate::shell::rail::{RailActions, RailModel, render_rail_overview};
use crate::shell::session_menu::SessionMenu;
use crate::shell::session_menu_logic::{MenuTarget, SpoilerSummary};
use crate::shell::sidebar::{SidebarActions, SidebarModel, render_sidebar};
use crate::shell::sidebar_select::SidebarSelection;
use crate::shell::toasts::{ToastActions, render_toasts};
use crate::shell::topbar::{TopBarActions, TopBarModel, render_topbar};
use crate::theme::{ActiveTheme as _, ThemeMode};
use crate::transcript::cells::{render_branch_button, render_copy_button, render_user_cell};
use crate::transcript::thinking::{ThinkingCell, render_thinking_cell};
use crate::transcript::tools::{GroupRow, ToolRow};
use crate::views::empty_session::{
    ContextFileEntry, EmptySessionInput, EmptySessionView, RecentSessionItem,
};
use crate::widgets::{Diff, DiffMode};

use super::{
    bash_repro_row, draw_and_save, move_mouse, new_headless, rich_markdown_sample,
    sample_app_model, sample_composer_image, sample_diff_patch, sample_group_row, sample_meta,
    sample_usage, step_and_draw,
};

struct TranscriptBoard {
    md: Entity<MarkdownView>,
    narrow: bool,
}

impl TranscriptBoard {
    fn new(narrow: bool, cx: &mut Context<Self>) -> Self {
        let md = cx.new(|cx| MarkdownView::new("audit-transcript-md", rich_markdown_sample(), cx));
        Self { md, narrow }
    }
}

impl Render for TranscriptBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let now = now_ms();
        let branch_controls = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme.spacing.s8)
            .child(render_branch_button(
                ("b-from", 3),
                "Branch from here",
                |_, _| {},
                cx,
            ))
            .child(render_branch_button(
                ("b-before", 3),
                "Branch before & edit",
                |_, _| {},
                cx,
            ))
            .into_any_element();
        let user_cell = render_user_cell(
            3,
            3,
            if self.narrow {
                "чето умирает постоянно"
            } else {
                "чето умирает постоянно — проверь, почему строки улетают и 8 скриншотов не отправляются"
            },
            None,
            now.saturating_sub(35_000),
            None,
            None,
            Some(branch_controls),
            now,
            cx,
        );
        let thinking = render_thinking_cell(
            ThinkingCell {
                cell_id: 1,
                text: "Проверяю вёрстку раскрытого Bash ToolRow, длинных строк без пробелов и кнопок ветвления в узком окне.",
                live: false,
                started: None,
                duration_label: Some("1.4s"),
                wait_label: None,
                open: true,
                preview_scroll: None,
            },
            |_, _| {},
            cx,
        );
        let bash_row = ToolRow::new("audit-bash-row", bash_repro_row())
            .open(true)
            .default_open(true);
        let group_collapsed = GroupRow::new("audit-group-closed", sample_group_row())
            .open(false)
            .default_open(false);
        let group_open = GroupRow::new("audit-group-open", sample_group_row())
            .open(true)
            .default_open(true);
        let diff_card = Diff::from_unified("audit-diff", sample_diff_patch())
            .mode(DiffMode::Unified)
            .file_path("crates/pled-harness-gui/src/widgets/spoiler.rs")
            .max_height(px(220.0));
        let assistant_footer = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme.spacing.s8)
            .child(render_copy_button(("copy-a", 1), false, |_, _| {}, cx))
            .child(render_branch_button(
                ("branch-a", 1),
                "Branch from here",
                |_, _| {},
                cx,
            ));

        div()
            .id("audit-transcript-scroll")
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .overflow_y_scroll()
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.s12)
            .child(user_cell)
            .child(thinking)
            .child(bash_row)
            .when(!self.narrow, |this| {
                this.child(group_collapsed).child(group_open)
            })
            .child(diff_card)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(self.md.clone()),
            )
            .child(assistant_footer)
    }
}

struct ComposerBoard {
    composer: Entity<Composer>,
    narrow: bool,
}

impl ComposerBoard {
    fn new(narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            let mut c = Composer::new(window, cx);
            c.set_model_label("Sonnet 4.6", cx);
            c.set_effort_label("High", cx);
            c.set_mode_label("Auto", cx);
            c.set_busy(true, cx);
            c.set_queued_steers(
                vec![SharedString::from(
                    "После проверки обнови скриншоты и убедись, что ничего не обрезано",
                )],
                cx,
            );
            let images = vec![
                sample_composer_image("shot_1.png", 210, 68, 68),
                sample_composer_image("shot_2.png", 68, 160, 210),
                sample_composer_image("shot_3.png", 68, 180, 110),
                sample_composer_image("shot_4.png", 215, 165, 62),
                sample_composer_image("shot_5.png", 160, 95, 220),
                sample_composer_image("shot_6.png", 95, 115, 145),
            ];
            let files = vec![
                ComposerFile {
                    path: Some(PathBuf::from(
                        "crates/pled-harness-gui/src/widgets/spoiler.rs",
                    )),
                    name: "spoiler.rs".to_owned(),
                    size_bytes: Some(14_200),
                    is_dir: false,
                    uploaded: None,
                    inline_bytes: None,
                },
                ComposerFile {
                    path: None,
                    name: "pasted.txt".to_owned(),
                    size_bytes: Some(8_192),
                    is_dir: false,
                    uploaded: None,
                    inline_bytes: Some(Arc::from(b"pasted multiline text payload\nline 2\nline 3" as &[u8])),
                },
            ];
            c.restore_draft_payload(
                "Проверь все 6 скриншотов и очень длинную строку без_пробелов_для_проверки_переносов_в_композере",
                images,
                files,
                cx,
            );
            c
        });
        Self { composer, narrow }
    }
}

impl Render for ComposerBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .bg(theme.bg)
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .justify_end()
            .child(self.composer.clone())
    }
}

struct SpoilerBoard {
    entries: Vec<SessionEntry>,
    empty_view: Entity<EmptySessionView>,
    usage: UsageTotals,
}

impl SpoilerBoard {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let secret_active = SessionEntry::new(sample_meta(
            "ses_secret_1",
            "Q4 Payroll Migration Plan",
            "feat/spoiler-hover",
            true,
            45,
        ))
        .status(SessionStatus::Idle)
        .current(true)
        .spoilered(true)
        .usage(&sample_usage())
        .last_messages(["Скрытое сообщение для проверки предпросмотра"]);
        let secret_other = SessionEntry::new(sample_meta(
            "ses_secret_2",
            "Private Incident Postmortem — prod DB",
            "fix/ndjson-limit",
            false,
            300,
        ))
        .status(SessionStatus::Idle)
        .spoilered(true);
        let visible_running = SessionEntry::new(sample_meta(
            "ses_visible_3",
            "Visible Active Build",
            "dev",
            false,
            15,
        ))
        .status(SessionStatus::Running);
        let entries = vec![secret_active, secret_other, visible_running];

        let empty_input = EmptySessionInput {
            project_name: "codeapp".into(),
            cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
            git_branch: Some("dev".into()),
            git_dirty: Some(true),
            model_label: "Sonnet 4.6".into(),
            effort: Some(Effort::High),
            context_files: vec![ContextFileEntry::file("CLAUDE.md", "Project instructions")],
            recent_sessions: vec![
                RecentSessionItem {
                    id: SessionId::new("ses_secret_1"),
                    title: "Q4 Payroll Migration Plan".into(),
                    age: "45s".into(),
                    spoilered: true,
                },
                RecentSessionItem {
                    id: SessionId::new("ses_secret_2"),
                    title: "Private Incident Postmortem — prod DB".into(),
                    age: "5m".into(),
                    spoilered: true,
                },
                RecentSessionItem {
                    id: SessionId::new("ses_visible_3"),
                    title: "Visible Active Build".into(),
                    age: "15s".into(),
                    spoilered: false,
                },
            ],
            ..EmptySessionInput::default()
        };
        let empty_view = cx.new(|cx| EmptySessionView::new(empty_input, window, cx));
        Self {
            entries,
            empty_view,
            usage: sample_usage(),
        }
    }
}

impl Render for SpoilerBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let top_meta = &self.entries[0].meta;
        let layout = DockLayout::compute(1100.0, true, false, None, false, 300.0, 420.0);
        let mut top_model = TopBarModel::from_meta(
            Some(top_meta),
            &[],
            &self.usage,
            layout,
            false,
            Rc::new(Cell::new(Bounds::default())),
        );
        top_model.title_spoilered = true;
        top_model.title_spoiler_seed = crate::widgets::spoiler_seed(top_meta.id.as_str());

        let sidebar = render_sidebar(
            SidebarModel {
                entries: &self.entries,
                pinned_projects: &[],
                selection: &SidebarSelection::default(),
                connection: &Connection::Connected,
                daemon_version: Some("1.2.1"),
                remote: None,
                is_drawer: false,
                scroll_handle: ScrollHandle::new(),
            },
            SidebarActions {
                on_row_click: Rc::new(|_, _, _| {}),
                on_session_menu: Rc::new(|_, _, _| {}),
                on_project_menu: Rc::new(|_, _, _| {}),
                on_new_session: Rc::new(|_, _| {}),
                on_find_session: Rc::new(|_, _| {}),
                on_open_settings: Rc::new(|_, _| {}),
                on_close_drawer: None,
            },
            cx,
        );
        let topbar = render_topbar(
            top_model,
            TopBarActions {
                on_toggle_sidebar: Rc::new(|_, _| {}),
                on_toggle_rail: Rc::new(|_, _| {}),
                on_toggle_context_popover: Rc::new(|_, _| {}),
                on_open_settings: Rc::new(|_, _| {}),
                on_open_updates: Rc::new(|_, _| {}),
            },
            cx,
        );

        div()
            .size_full()
            .bg(theme.bg)
            .flex()
            .flex_row()
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(topbar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .p(theme.spacing.s16)
                            .child(self.empty_view.clone()),
                    ),
            )
    }
}

struct SessionsSpoilerBoard {
    switcher: Entity<SessionSwitcher>,
}

impl SessionsSpoilerBoard {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let secret_active = SessionEntry::new(sample_meta(
            "ses_secret_1",
            "Q4 Payroll Migration Plan",
            "feat/spoiler-hover",
            true,
            45,
        ))
        .status(SessionStatus::Idle)
        .current(true)
        .spoilered(true)
        .usage(&sample_usage())
        .last_messages(["Скрытое сообщение для проверки предпросмотра"]);
        let secret_other = SessionEntry::new(sample_meta(
            "ses_secret_2",
            "Private Incident Postmortem — prod DB",
            "fix/ndjson-limit",
            false,
            300,
        ))
        .status(SessionStatus::Idle)
        .spoilered(true);
        let switcher =
            cx.new(|cx| SessionSwitcher::new(vec![secret_active, secret_other], window, cx));
        Self { switcher }
    }
}

impl Render for SessionsSpoilerBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .bg(theme.bg)
            .flex()
            .items_center()
            .justify_center()
            .child(self.switcher.clone())
    }
}

struct CardsToastsMenuBoard {
    perm: Entity<PermissionCard>,
    question: Entity<QuestionCard>,
    menu: Entity<SessionMenu>,
    app: AppModel,
    _rt: tokio::runtime::Runtime,
}

impl CardsToastsMenuBoard {
    fn new(tmp: &tempfile::TempDir, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = now_ms();
        let req = PermissionRequest {
            id: PermissionId::new("perm_1"),
            agent: AgentId::new("agt_main"),
            agent_name: "main".to_owned(),
            call_id: CallId::new("call_perm_1"),
            tool: "Bash".to_owned(),
            title: "Bash: cargo clippy --all-targets -- -D warnings".to_owned(),
            detail: "cargo test -p pled-harness-daemon --test upload_e2e_tests && python3 -c \"print('very_long_command_arg_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz')\"".to_owned(),
            risk: Some(RiskLevel::Confirm),
            created_at_ms: now,
            project_rule: Some("bash:cargo test *".to_owned()),
        };
        let q = Question {
            id: QuestionId::new("q_1"),
            agent: AgentId::new("agt_main"),
            agent_name: "main".to_owned(),
            call_id: CallId::new("call_q_1"),
            header: "Storage".to_owned(),
            question: "Куда сохранять скриншоты визуального аудита?".to_owned(),
            options: vec![
                QuestionOption::new("scratch dir", "Не загрязняет git working tree").recommended(),
                QuestionOption::new("/tmp", "Временная папка, чистится при перезагрузке"),
            ],
            multi_select: false,
            created_at_ms: now,
        };
        let perm = cx.new(|cx| PermissionCard::new(req, window, cx));
        let question = cx.new(|cx| QuestionCard::new(vec![q], window, cx));
        let menu = cx.new(|cx| {
            SessionMenu::new(
                MenuTarget::Session {
                    id: SessionId::new("ses_secret_1"),
                    title: "Q4 Payroll Migration Plan".to_owned(),
                    cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
                    pinned: false,
                    busy: false,
                    spoilered: true,
                },
                vec![SessionId::new("ses_secret_1")],
                SpoilerSummary {
                    any_spoilered: true,
                    all_spoilered: false,
                },
                true,
                point(px(740.0), px(24.0)),
                window,
                cx,
            )
        });
        let (app, _rt) = sample_app_model(tmp);
        Self {
            perm,
            question,
            menu,
            app,
            _rt,
        }
    }
}

impl Render for CardsToastsMenuBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let toasts = render_toasts(
            &self.app,
            ToastActions {
                on_dismiss: Rc::new(|_, _, _| {}),
                on_choose_model: Rc::new(|_, _| {}),
                on_cancel_login: Rc::new(|_, _, _| {}),
                on_hover: Rc::new(|_, _, _| {}),
            },
            cx,
        );
        div()
            .size_full()
            .bg(theme.bg)
            .p(theme.spacing.s20)
            .flex()
            .flex_row()
            .gap(theme.spacing.s20)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s16)
                    .child(self.perm.clone())
                    .child(self.question.clone()),
            )
            .child(
                div()
                    .w(px(360.0))
                    .flex_shrink_0()
                    .relative()
                    .h_full()
                    .child(self.menu.clone())
                    .children(toasts),
            )
    }
}

struct FullShellBoard {
    entries: Vec<SessionEntry>,
    usage: UsageTotals,
    rail: RailState,
    files: FilesState,
    md: Entity<MarkdownView>,
    composer: Entity<Composer>,
    width: f32,
}

impl FullShellBoard {
    fn new(width: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let entries = vec![
            SessionEntry::new(sample_meta(
                "ses_1",
                "Visual Audit Harness",
                "dev",
                true,
                20,
            ))
            .status(SessionStatus::Idle)
            .current(true)
            .usage(&sample_usage()),
            SessionEntry::new(sample_meta(
                "ses_2",
                "Private Keys Audit",
                "fix/upload",
                false,
                180,
            ))
            .spoilered(true),
            SessionEntry::new(sample_meta(
                "ses_3",
                "Streaming Parser Refactor",
                "dev",
                false,
                900,
            ))
            .status(SessionStatus::Running),
        ];
        let mut rail = RailState::default();
        rail.usage = sample_usage();
        rail.plan = Plan {
            version: 1,
            items: vec![
                PlanItem {
                    id: "1".to_owned(),
                    content: "Implement hover-to-reveal Spoiler".to_owned(),
                    status: PlanStatus::Done,
                    progress: None,
                },
                PlanItem {
                    id: "2".to_owned(),
                    content: "Run multi-photo upload E2E".to_owned(),
                    status: PlanStatus::Done,
                    progress: None,
                },
                PlanItem {
                    id: "3".to_owned(),
                    content: "Inspect WGPU screenshots".to_owned(),
                    status: PlanStatus::Active,
                    progress: Some(70),
                },
            ],
        };
        let md = cx.new(|cx| MarkdownView::new("audit-shell-md", rich_markdown_sample(), cx));
        let composer = cx.new(|cx| {
            let mut c = Composer::new(window, cx);
            c.set_model_label("Sonnet 4.6", cx);
            c.set_effort_label("High", cx);
            c.set_mode_label("Auto", cx);
            c.set_text("Проверь финальные правки", cx);
            c
        });
        Self {
            entries,
            usage: sample_usage(),
            rail,
            files: FilesState::default(),
            md,
            composer,
            width,
        }
    }
}

impl Render for FullShellBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let layout = DockLayout::compute(
            self.width,
            true,
            self.width >= 900.0,
            None,
            false,
            280.0,
            380.0,
        );
        let top_model = TopBarModel::from_meta(
            Some(&self.entries[0].meta),
            &[],
            &self.usage,
            layout,
            false,
            Rc::new(Cell::new(Bounds::default())),
        );
        let sidebar = layout.sidebar_docked.then(|| {
            render_sidebar(
                SidebarModel {
                    entries: &self.entries,
                    pinned_projects: &[],
                    selection: &SidebarSelection::default(),
                    connection: &Connection::Connected,
                    daemon_version: Some("1.2.1"),
                    remote: None,
                    is_drawer: false,
                    scroll_handle: ScrollHandle::new(),
                },
                SidebarActions {
                    on_row_click: Rc::new(|_, _, _| {}),
                    on_session_menu: Rc::new(|_, _, _| {}),
                    on_project_menu: Rc::new(|_, _, _| {}),
                    on_new_session: Rc::new(|_, _| {}),
                    on_find_session: Rc::new(|_, _| {}),
                    on_open_settings: Rc::new(|_, _| {}),
                    on_close_drawer: None,
                },
                cx,
            )
        });
        let topbar = render_topbar(
            top_model,
            TopBarActions {
                on_toggle_sidebar: Rc::new(|_, _| {}),
                on_toggle_rail: Rc::new(|_, _| {}),
                on_toggle_context_popover: Rc::new(|_, _| {}),
                on_open_settings: Rc::new(|_, _| {}),
                on_open_updates: Rc::new(|_, _| {}),
            },
            cx,
        );
        let rail_view = layout.rail_docked.then(|| {
            render_rail_overview(
                RailModel {
                    rail: &self.rail,
                    models: &[],
                    usage: self.usage.clone(),
                    files: &self.files,
                    rate_limits: &[],
                    provider_wait: None,
                    phase_elapsed_ms: 0,
                    turn_elapsed_ms: None,
                    turn_active: false,
                    active_detail: None,
                    width: px(layout.rail_w),
                    scroll_handle: ScrollHandle::new(),
                    peek_anchors: Rc::default(),
                    collapsed: &RailCollapsed::default(),
                },
                RailActions {
                    on_open_detail: Rc::new(|_, _, _| {}),
                    on_peek_agent: Rc::new(|_, _, _| {}),
                    on_open_context: Rc::new(|_, _| {}),
                    on_load_agents: Rc::new(|_, _| {}),
                    on_toggle_card: Rc::new(|_, _, _, _| {}),
                },
                cx,
            )
        });
        let now = now_ms();
        let center_scroll = div()
            .id("shell-center-scroll")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(theme.spacing.s16)
            .flex()
            .flex_col()
            .gap(theme.spacing.s12)
            .child(render_user_cell(
                1,
                1,
                "Запусти полный визуальный аудит и проверь спойлеры при наведении",
                None,
                now.saturating_sub(25_000),
                None,
                None,
                Some(render_branch_button(
                    ("shell-b", 1),
                    "Branch from here",
                    |_, _| {},
                    cx,
                )),
                now,
                cx,
            ))
            .child(
                ToolRow::new("shell-bash", bash_repro_row())
                    .open(true)
                    .default_open(true),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.md.clone()),
            );

        div()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .flex()
            .flex_row()
            .children(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(topbar)
                    .child(center_scroll)
                    .child(
                        div()
                            .px(theme.spacing.s16)
                            .pb(theme.spacing.s12)
                            .pt(theme.spacing.s4)
                            .child(self.composer.clone()),
                    ),
            )
            .children(rail_view)
    }
}

#[test]
#[ignore]
fn capture_transcript_audit() {
    for (name, mode, w, h, narrow) in [
        (
            "01_transcript_desktop_dark",
            ThemeMode::Dark,
            1280.0,
            1440.0,
            false,
        ),
        (
            "02_transcript_narrow_dark",
            ThemeMode::Dark,
            360.0,
            1480.0,
            true,
        ),
        (
            "03_transcript_light",
            ThemeMode::Light,
            1280.0,
            1440.0,
            false,
        ),
    ] {
        let mut cx = new_headless(mode);
        let win = cx
            .open_window(size(px(w), px(h)), |_, cx| {
                cx.new(|cx| TranscriptBoard::new(narrow, cx))
            })
            .expect("open transcript window");
        draw_and_save(&mut cx, win.into(), name);
    }
}

#[test]
#[ignore]
fn capture_composer_audit() {
    for (name, w, h, narrow) in [
        ("04_composer_attachments_dark", 960.0, 380.0, false),
        ("05_composer_narrow_dark", 340.0, 480.0, true),
    ] {
        let mut cx = new_headless(ThemeMode::Dark);
        let win = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                cx.new(|cx| ComposerBoard::new(narrow, window, cx))
            })
            .expect("open composer window");
        draw_and_save(&mut cx, win.into(), name);
    }
}

#[test]
#[ignore]
fn capture_spoilers_hover_audit() {
    let mut cx = new_headless(ThemeMode::Dark);
    let win = cx
        .open_window(size(px(1100.0), px(680.0)), |window, cx| {
            cx.new(|cx| SpoilerBoard::new(window, cx))
        })
        .expect("open spoiler board window");
    let handle = win.into();

    // Default veiled state (Sidebar, Topbar, EmptySession recent sessions).
    draw_and_save(&mut cx, handle, "06_spoilers_veiled_dark");

    // Hover sidebar spoiler row -> mid-transition & settled revealed.
    move_mouse(&mut cx, handle, (110.0, 185.0));
    step_and_draw(&mut cx, handle, 64);
    draw_and_save(&mut cx, handle, "07d_spoiler_mid_transition");
    step_and_draw(&mut cx, handle, 350);
    draw_and_save(&mut cx, handle, "07a_spoiler_sidebar_hovered");

    // Hover topbar spoiler title.
    move_mouse(&mut cx, handle, (420.0, 20.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save(&mut cx, handle, "07b_spoiler_topbar_hovered");

    // Hover EmptySession recent spoiler row (first row under "Recent in this project").
    move_mouse(&mut cx, handle, (500.0, 298.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save(&mut cx, handle, "07c_spoiler_empty_recent_hovered");

    // Move away -> re-veils cleanly.
    move_mouse(&mut cx, handle, (1050.0, 650.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save(&mut cx, handle, "07e_spoiler_unhovered");

    // Dedicated SessionSwitcher board (spoilered row + preview pane header).
    let mut cx2 = new_headless(ThemeMode::Dark);
    let win2 = cx2
        .open_window(size(px(1100.0), px(640.0)), |window, cx| {
            cx.new(|cx| SessionsSpoilerBoard::new(window, cx))
        })
        .expect("open sessions spoiler window");
    let handle2 = win2.into();
    draw_and_save(&mut cx2, handle2, "07f_sessions_veiled_dark");
    move_mouse(&mut cx2, handle2, (200.0, 154.0));
    step_and_draw(&mut cx2, handle2, 350);
    draw_and_save(&mut cx2, handle2, "07g_sessions_row_hovered");
    move_mouse(&mut cx2, handle2, (780.0, 136.0));
    step_and_draw(&mut cx2, handle2, 350);
    draw_and_save(&mut cx2, handle2, "07h_sessions_preview_hovered");
}

#[test]
#[ignore]
fn capture_cards_toasts_menu_audit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cx = new_headless(ThemeMode::Dark);
    let win = cx
        .open_window(size(px(1100.0), px(760.0)), |window, cx| {
            cx.new(|cx| CardsToastsMenuBoard::new(&tmp, window, cx))
        })
        .expect("open cards window");
    draw_and_save(&mut cx, win.into(), "08_cards_toasts_menu_dark");
}

#[test]
#[ignore]
fn capture_full_shell_audit() {
    for (name, mode, w, h) in [
        ("09_shell_full_desktop_dark", ThemeMode::Dark, 1360.0, 860.0),
        ("10_shell_narrow_dark", ThemeMode::Dark, 520.0, 800.0),
        ("11_shell_full_light", ThemeMode::Light, 1360.0, 860.0),
    ] {
        let mut cx = new_headless(mode);
        let win = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                cx.new(|cx| FullShellBoard::new(w, window, cx))
            })
            .expect("open shell window");
        draw_and_save(&mut cx, win.into(), name);
    }
}
