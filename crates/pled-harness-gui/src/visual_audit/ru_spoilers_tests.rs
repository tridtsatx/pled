//! Visual audit tests for Russian (`ru`) locale chrome stress-testing, Light-theme
//! spoilers across all 5 surfaces, extreme spoiler title lengths, and drawer sidebar.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{Bounds, Context, Entity, Render, ScrollHandle, Window, div, point, px, size};
use pled_harness_app::state::Connection;
use pled_harness_types::time::now_ms;
use pled_harness_types::{Effort, RateWindowInfo, SessionId, ToastLevel, UsageTotals};

use crate::app::AppModel;
use crate::overlays::sessions::{SessionEntry, SessionStatus, SessionSwitcher};
use crate::shell::layout::DockLayout;
use crate::shell::overlays::render_drawer_layer;
use crate::shell::session_menu::SessionMenu;
use crate::shell::session_menu_logic::{MenuTarget, SpoilerSummary};
use crate::shell::sidebar::{
    SidebarActions, SidebarModel, render_sidebar, render_sidebar_with_usage,
};
use crate::shell::sidebar_select::SidebarSelection;
use crate::shell::toasts::{ToastActions, render_toasts};
use crate::shell::topbar::{TopBarActions, TopBarModel, render_topbar};
use crate::theme::{ActiveTheme as _, ThemeMode};
use crate::views::empty_session::{
    ContextFileEntry, EmptySessionInput, EmptySessionView, RecentSessionItem,
};
use crate::widgets::spoiler_seed;

use super::{
    LocaleGuard, draw_and_save_in, move_mouse, new_headless, sample_app_model, sample_meta,
    sample_usage, step_and_draw,
};

const SUBDIR: &str = "ru_spoilers";

/// 70+ character Cyrillic+English title for extreme truncation / zero-shift tests.
const LONG_RU_EN_TITLE: &str =
    "Секретный отчёт по миграции prod-БД PostgreSQL 17 и проверке TLS-ключей";
const SHORT_RU_TITLE: &str = "да";
const SHORT_EN_TITLE: &str = "hi";

fn sample_rate_limits() -> Vec<RateWindowInfo> {
    vec![RateWindowInfo {
        id: "five_hour".to_owned(),
        utilization: 0.72,
        resets_at: Some((now_ms() / 1000) as i64 + 3_600),
    }]
}

fn sample_usage_with_elapsed() -> UsageTotals {
    let now = now_ms();
    let mut usage = sample_usage();
    usage.context_tokens = 112_000;
    usage.context_window = Some(200_000);
    usage.started_at_ms = now.saturating_sub(245_000);
    usage.last_activity_ms = now;
    usage
}

fn ru_entries() -> Vec<SessionEntry> {
    let mut active = SessionEntry::new(sample_meta(
        "ses_ru_1",
        "План миграции зарплатной базы Q4",
        "feat/spoiler-ru-очень-длинная-ветка",
        true,
        42,
    ))
    .status(SessionStatus::WaitingForInput)
    .current(true)
    .spoilered(true)
    .usage(&sample_usage_with_elapsed())
    .last_messages(["Скрытое сообщение для проверки предпросмотра на русском языке"]);
    active.meta.pinned = true;

    let mut running = SessionEntry::new(sample_meta(
        "ses_ru_2",
        "Рефакторинг потокового парсера NDJSON и проверок",
        "dev",
        false,
        12,
    ))
    .status(SessionStatus::Running);
    running.meta.cwd =
        PathBuf::from("/home/hadvart/Documents/zed/очень-длинное-имя-проекта-инфраструктуры");

    let failed = SessionEntry::new(sample_meta(
        "ses_ru_3",
        "Инцидент в продакшене: отказ реплики БД",
        "fix/db-replica",
        true,
        360,
    ))
    .status(SessionStatus::Failed)
    .spoilered(true);

    let mut pinned = SessionEntry::new(sample_meta(
        "ses_ru_4",
        "Закреплённая задача по визуальному аудиту",
        "audit/ru",
        false,
        1800,
    ))
    .status(SessionStatus::Idle);
    pinned.meta.pinned = true;

    let mut child = SessionEntry::new(sample_meta(
        "ses_ru_5",
        "Ветка проверки кириллицы и переносов",
        "feat/cyrillic-wrap",
        false,
        7200,
    ))
    .status(SessionStatus::Idle);
    child.meta.parent_session = Some(SessionId::new("ses_ru_3"));
    child.meta.branched_from_seq = Some(4);

    vec![active, running, failed, pinned, child]
}

fn ru_empty_input(recent: Vec<RecentSessionItem>) -> EmptySessionInput {
    EmptySessionInput {
        project_name: "код-приложение-миграции".into(),
        cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
        git_branch: Some("feat/spoiler-hover-ru".into()),
        git_dirty: Some(true),
        model_label: "Sonnet 4.6".into(),
        effort: Some(Effort::High),
        context_files: vec![
            ContextFileEntry::file("CLAUDE.md", "Инструкции проекта"),
            ContextFileEntry::dir("crates/pled-harness-gui", "Интерфейс GPUI"),
        ],
        recent_sessions: recent,
        ..EmptySessionInput::default()
    }
}

fn ru_toasts_app(
    tmp: &tempfile::TempDir,
    include_login: bool,
) -> (AppModel, tokio::runtime::Runtime) {
    let (mut app, rt) = sample_app_model(tmp);
    app.core.toasts.clear();
    let now = Instant::now();
    // Repeated toast to verify count badge in Russian layout.
    app.core.push_toast(
        ToastLevel::Info,
        "Сессия сохранена локально".to_owned(),
        None,
        now,
    );
    app.core.push_toast(
        ToastLevel::Info,
        "Сессия сохранена локально".to_owned(),
        None,
        now,
    );
    // Turn failed with Russian detail and long unbreakable token.
    app.core.push_toast(
        ToastLevel::Error,
        "turn failed".to_owned(),
        Some(
            "превышен лимит 8 МиБ для фрагмента /home/hadvart/very_long_unbreakable_filename_0123456789_abcdef.png"
                .to_owned(),
        ),
        now,
    );
    if include_login {
        app.core.push_toast(
            ToastLevel::Info,
            "Вход через Anthropic…".to_owned(),
            Some("Ожидаем подтверждение в браузере".to_owned()),
            now,
        );
        if let Some(t) = app.core.toasts.back_mut() {
            t.cancel_login_provider = Some("anthropic".to_owned());
        }
    } else {
        // Model unavailable error triggers localized "Выбрать модель" CTA.
        app.core.push_toast(
            ToastLevel::Warn,
            "model not found".to_owned(),
            Some("model is unavailable: anthropic/claude-sonnet-4-6".to_owned()),
            now,
        );
    }
    (app, rt)
}

fn noop_sidebar_actions() -> SidebarActions {
    SidebarActions {
        on_row_click: Rc::new(|_, _, _| {}),
        on_session_menu: Rc::new(|_, _, _| {}),
        on_project_menu: Rc::new(|_, _, _| {}),
        on_new_session: Rc::new(|_, _| {}),
        on_find_session: Rc::new(|_, _| {}),
        on_open_settings: Rc::new(|_, _| {}),
        on_close_drawer: Some(Rc::new(|_, _| {})),
    }
}

fn noop_topbar_actions() -> TopBarActions {
    TopBarActions {
        on_toggle_sidebar: Rc::new(|_, _| {}),
        on_toggle_rail: Rc::new(|_, _| {}),
        on_toggle_context_popover: Rc::new(|_, _| {}),
        on_open_settings: Rc::new(|_, _| {}),
        on_open_updates: Rc::new(|_, _| {}),
    }
}

fn noop_toast_actions() -> ToastActions {
    ToastActions {
        on_dismiss: Rc::new(|_, _, _| {}),
        on_choose_model: Rc::new(|_, _| {}),
        on_cancel_login: Rc::new(|_, _, _| {}),
        on_hover: Rc::new(|_, _, _| {}),
    }
}

struct RuChromeBoard {
    entries: Vec<SessionEntry>,
    usage: UsageTotals,
    rate_limits: Vec<RateWindowInfo>,
    empty_view: Entity<EmptySessionView>,
    app: AppModel,
    _rt: tokio::runtime::Runtime,
    width: f32,
    narrow: bool,
    selection: SidebarSelection,
}

impl RuChromeBoard {
    fn new(
        tmp: &tempfile::TempDir,
        width: f32,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entries = ru_entries();
        let mut selection = SidebarSelection::default();
        selection.toggle(&SessionId::new("ses_ru_2"));
        selection.toggle(&SessionId::new("ses_ru_3"));
        let recent = vec![
            RecentSessionItem {
                id: SessionId::new("ses_ru_1"),
                title: "План миграции зарплатной базы Q4".into(),
                age: "42с".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_ru_3"),
                title: "Инцидент в продакшене: отказ реплики БД".into(),
                age: "6м".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_ru_4"),
                title: "Закреплённая задача по визуальному аудиту".into(),
                age: "30м".into(),
                spoilered: false,
            },
        ];
        let empty_view = cx.new(|cx| EmptySessionView::new(ru_empty_input(recent), window, cx));
        let (app, _rt) = ru_toasts_app(tmp, narrow);
        Self {
            entries,
            usage: sample_usage_with_elapsed(),
            rate_limits: sample_rate_limits(),
            empty_view,
            app,
            _rt,
            width,
            narrow,
            selection,
        }
    }
}

impl Render for RuChromeBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let layout =
            DockLayout::compute(self.width, !self.narrow, false, None, false, 280.0, 380.0);
        let top_meta = &self.entries[0].meta;
        let mut top_model = TopBarModel::from_meta(
            Some(top_meta),
            &[],
            &self.usage,
            layout,
            !self.narrow,
            Rc::new(Cell::new(Bounds::default())),
        );
        top_model.tps = Some("84 tok/s".to_owned());
        top_model.rate_limits = &self.rate_limits;
        top_model.update_chip = Some("Обновление 1.3.0".to_owned());
        top_model.title_spoilered = true;
        top_model.title_spoiler_seed = spoiler_seed(top_meta.id.as_str());

        let sidebar = (!self.narrow).then(|| {
            render_sidebar_with_usage(
                SidebarModel {
                    entries: &self.entries,
                    pinned_projects: &[PathBuf::from("/home/hadvart/Documents/zed/codeapp")],
                    selection: &self.selection,
                    connection: &Connection::Reconnecting { attempt: 3 },
                    daemon_version: None,
                    remote: Some("prod-msk-01"),
                    is_drawer: false,
                    scroll_handle: ScrollHandle::new(),
                },
                noop_sidebar_actions(),
                Some(Rc::new(|_, _| {})),
                cx,
            )
        });
        let topbar = render_topbar(top_model, noop_topbar_actions(), cx);
        let toasts = render_toasts(&self.app, noop_toast_actions(), cx);

        div()
            .size_full()
            .relative()
            .bg(theme.bg)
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .p(if self.narrow {
                                theme.spacing.s8
                            } else {
                                theme.spacing.s16
                            })
                            .child(self.empty_view.clone()),
                    ),
            )
            .children(toasts)
    }
}

struct ToastOnlyBoard {
    app: AppModel,
    _rt: tokio::runtime::Runtime,
}

impl Render for ToastOnlyBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let toasts = render_toasts(&self.app, noop_toast_actions(), cx);
        div().size_full().relative().bg(theme.bg).children(toasts)
    }
}

struct RuMenuBoard {
    menu: Entity<SessionMenu>,
}

impl RuMenuBoard {
    fn single(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let menu = cx.new(|cx| {
            SessionMenu::new(
                MenuTarget::Session {
                    id: SessionId::new("ses_ru_1"),
                    title: LONG_RU_EN_TITLE.to_owned(),
                    cwd: PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
                    pinned: false,
                    busy: false,
                    spoilered: true,
                },
                vec![SessionId::new("ses_ru_1")],
                SpoilerSummary {
                    any_spoilered: true,
                    all_spoilered: false,
                },
                true,
                point(px(20.0), px(20.0)),
                window,
                cx,
            )
        });
        Self { menu }
    }

    fn bulk(confirm: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ids = vec![
            SessionId::new("ses_ru_1"),
            SessionId::new("ses_ru_2"),
            SessionId::new("ses_ru_3"),
        ];
        let menu = cx.new(|cx| {
            let mut m = SessionMenu::new(
                MenuTarget::Selection {
                    ids: ids.clone(),
                    all_ids: ids.clone(),
                    any_spoilered: true,
                    all_spoilered: false,
                },
                vec![SessionId::new("ses_empty_1"), SessionId::new("ses_empty_2")],
                SpoilerSummary {
                    any_spoilered: true,
                    all_spoilered: false,
                },
                true,
                point(px(20.0), px(20.0)),
                window,
                cx,
            );
            if confirm {
                m.ask_delete(
                    ids,
                    pled_harness_i18n::t!("shell-menu-confirm-delete-many", count = 3),
                    cx,
                );
            }
            m
        });
        Self { menu }
    }
}

impl Render for RuMenuBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .relative()
            .bg(theme.bg)
            .child(self.menu.clone())
    }
}

struct SpoilerSurfaceBoard {
    entries: Vec<SessionEntry>,
    empty_view: Entity<EmptySessionView>,
    usage: UsageTotals,
}

impl SpoilerSurfaceBoard {
    fn light_ru(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let entries = vec![
            SessionEntry::new(sample_meta(
                "ses_secret_1",
                "План миграции зарплат Q4",
                "feat/spoiler-hover",
                true,
                45,
            ))
            .status(SessionStatus::Idle)
            .current(true)
            .spoilered(true)
            .usage(&sample_usage_with_elapsed())
            .last_messages(["Скрытое сообщение для предпросмотра"]),
            SessionEntry::new(sample_meta(
                "ses_secret_2",
                "Инцидент в продакшене — БД",
                "fix/ndjson-limit",
                false,
                300,
            ))
            .status(SessionStatus::Idle)
            .spoilered(true),
            SessionEntry::new(sample_meta(
                "ses_visible_3",
                "Активная сборка релиза",
                "dev",
                false,
                15,
            ))
            .status(SessionStatus::Running),
        ];
        let recent = vec![
            RecentSessionItem {
                id: SessionId::new("ses_secret_1"),
                title: "План миграции зарплат Q4".into(),
                age: "45с".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_secret_2"),
                title: "Инцидент в продакшене — БД".into(),
                age: "5м".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_visible_3"),
                title: "Активная сборка релиза".into(),
                age: "15с".into(),
                spoilered: false,
            },
        ];
        let empty_view = cx.new(|cx| EmptySessionView::new(ru_empty_input(recent), window, cx));
        Self {
            entries,
            empty_view,
            usage: sample_usage_with_elapsed(),
        }
    }

    fn extremes(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let entries = vec![
            SessionEntry::new(sample_meta(
                "ses_ext_long",
                LONG_RU_EN_TITLE,
                "feat/extreme-long-cyrillic-branch",
                true,
                20,
            ))
            .status(SessionStatus::Idle)
            .current(true)
            .spoilered(true)
            .usage(&sample_usage_with_elapsed())
            .last_messages(["Очень длинный заголовок 70+ символов для проверки усечения"]),
            SessionEntry::new(sample_meta(
                "ses_ext_ru_short",
                SHORT_RU_TITLE,
                "dev",
                false,
                90,
            ))
            .status(SessionStatus::Idle)
            .spoilered(true),
            SessionEntry::new(sample_meta(
                "ses_ext_en_short",
                SHORT_EN_TITLE,
                "main",
                false,
                180,
            ))
            .status(SessionStatus::Idle)
            .spoilered(true),
            SessionEntry::new(sample_meta(
                "ses_ext_plain",
                "Обычная видимая сессия",
                "dev",
                false,
                240,
            ))
            .status(SessionStatus::Running),
        ];
        let recent = vec![
            RecentSessionItem {
                id: SessionId::new("ses_ext_long"),
                title: LONG_RU_EN_TITLE.into(),
                age: "20с".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_ext_ru_short"),
                title: SHORT_RU_TITLE.into(),
                age: "1м".into(),
                spoilered: true,
            },
            RecentSessionItem {
                id: SessionId::new("ses_ext_en_short"),
                title: SHORT_EN_TITLE.into(),
                age: "3м".into(),
                spoilered: true,
            },
        ];
        let empty_view = cx.new(|cx| EmptySessionView::new(ru_empty_input(recent), window, cx));
        Self {
            entries,
            empty_view,
            usage: sample_usage_with_elapsed(),
        }
    }
}

impl Render for SpoilerSurfaceBoard {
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
        top_model.title_spoiler_seed = spoiler_seed(top_meta.id.as_str());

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
        let topbar = render_topbar(top_model, noop_topbar_actions(), cx);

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

struct SessionsBoard {
    switcher: Entity<SessionSwitcher>,
}

impl SessionsBoard {
    fn new(entries: Vec<SessionEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let switcher = cx.new(|cx| SessionSwitcher::new(entries, window, cx));
        Self { switcher }
    }
}

impl Render for SessionsBoard {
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

struct DrawerSidebarBoard {
    entries: Vec<SessionEntry>,
    selection: SidebarSelection,
}

impl DrawerSidebarBoard {
    fn new() -> Self {
        let mut e1 = SessionEntry::new(sample_meta(
            "ses_dr_1",
            LONG_RU_EN_TITLE,
            "feat/очень-длинная-ветка-инфраструктуры-2026",
            true,
            18,
        ))
        .status(SessionStatus::WaitingForInput)
        .current(true)
        .spoilered(true);
        e1.meta.cwd = PathBuf::from(
            "/home/hadvart/Documents/zed/очень-длинный-проект-миграции-инфраструктуры",
        );

        let mut e2 = SessionEntry::new(sample_meta(
            "ses_dr_2",
            "Отчёт безопасности и ключи TLS",
            "fix/tls-keys",
            false,
            140,
        ))
        .status(SessionStatus::Idle)
        .spoilered(true);
        e2.meta.cwd = e1.meta.cwd.clone();

        let mut e3 = SessionEntry::new(sample_meta("ses_dr_3", SHORT_RU_TITLE, "main", false, 300))
            .status(SessionStatus::Running)
            .spoilered(true);
        e3.meta.cwd = e1.meta.cwd.clone();

        let mut e4 = SessionEntry::new(sample_meta(
            "ses_dr_4",
            "Закреплённая проверка в drawer",
            "feat/drawer-ui",
            false,
            900,
        ))
        .status(SessionStatus::Idle);
        e4.meta.pinned = true;

        let mut e5 = SessionEntry::new(sample_meta(
            "ses_dr_5",
            "Потоковый парсер и тесты",
            "dev",
            false,
            3600,
        ))
        .status(SessionStatus::Failed);
        e5.meta.parent_session = Some(SessionId::new("ses_dr_1"));
        e5.meta.branched_from_seq = Some(7);

        let mut selection = SidebarSelection::default();
        selection.toggle(&SessionId::new("ses_dr_2"));
        selection.toggle(&SessionId::new("ses_dr_3"));
        selection.toggle(&SessionId::new("ses_dr_4"));

        Self {
            entries: vec![e1, e2, e3, e4, e5],
            selection,
        }
    }
}

impl Render for DrawerSidebarBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let sidebar = render_sidebar_with_usage(
            SidebarModel {
                entries: &self.entries,
                pinned_projects: &[],
                selection: &self.selection,
                connection: &Connection::Reconnecting { attempt: 4 },
                daemon_version: None,
                remote: Some("edge-eu-central-01"),
                is_drawer: true,
                scroll_handle: ScrollHandle::new(),
            },
            noop_sidebar_actions(),
            Some(Rc::new(|_, _| {})),
            cx,
        );
        let drawer = render_drawer_layer(sidebar, Rc::new(|_, _| {}), cx);

        div()
            .size_full()
            .relative()
            .bg(theme.bg)
            .p(theme.spacing.s20)
            .text_color(theme.fg_dim)
            .font_family(theme.fonts.ui.clone())
            .child("Фон основного рабочего пространства под боковой панелью drawer")
            .child(drawer)
    }
}

#[test]
#[ignore]
fn capture_ru_chrome_audit() {
    let _lang = LocaleGuard::set("ru");
    let tmp = tempfile::tempdir().expect("tempdir");

    for (name, mode, w, h, narrow) in [
        (
            "01_ru_chrome_desktop_dark",
            ThemeMode::Dark,
            1360.0,
            820.0,
            false,
        ),
        (
            "02_ru_chrome_desktop_light",
            ThemeMode::Light,
            1360.0,
            820.0,
            false,
        ),
        (
            "03_ru_chrome_narrow_dark",
            ThemeMode::Dark,
            480.0,
            860.0,
            true,
        ),
    ] {
        let mut cx = new_headless(mode);
        let win = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                cx.new(|cx| RuChromeBoard::new(&tmp, w, narrow, window, cx))
            })
            .expect("open ru chrome window");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
    }

    // Dedicated Light toast stack verifying count badge (x2) + localized "Выбрать модель" CTA.
    {
        let (mut badge_app, _rt) = sample_app_model(&tmp);
        badge_app.core.toasts.clear();
        let now = Instant::now();
        badge_app.core.push_toast(
            ToastLevel::Info,
            "Сессия сохранена локально".to_owned(),
            None,
            now,
        );
        badge_app.core.push_toast(
            ToastLevel::Info,
            "Сессия сохранена локально".to_owned(),
            None,
            now,
        );
        badge_app.core.push_toast(
            ToastLevel::Warn,
            "model not found".to_owned(),
            Some("model is unavailable: anthropic/claude-sonnet-4-6".to_owned()),
            now,
        );
        let mut cx = new_headless(ThemeMode::Light);
        let win = cx
            .open_window(size(px(480.0), px(260.0)), |_, cx| {
                cx.new(|_| ToastOnlyBoard {
                    app: badge_app,
                    _rt,
                })
            })
            .expect("open toast badge window");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, "03b_ru_toast_badge_cta_light");
    }

    // SessionMenu: single spoilered, bulk multi-select (3), and confirm-delete Light.
    {
        let mut cx = new_headless(ThemeMode::Dark);
        let win = cx
            .open_window(size(px(340.0), px(480.0)), |window, cx| {
                cx.new(|cx| RuMenuBoard::single(window, cx))
            })
            .expect("open single menu");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, "04a_ru_menu_single_dark");
    }
    {
        let mut cx = new_headless(ThemeMode::Dark);
        let win = cx
            .open_window(size(px(340.0), px(380.0)), |window, cx| {
                cx.new(|cx| RuMenuBoard::bulk(false, window, cx))
            })
            .expect("open bulk menu");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, "04b_ru_menu_bulk_dark");
    }
    {
        let mut cx = new_headless(ThemeMode::Light);
        let win = cx
            .open_window(size(px(340.0), px(220.0)), |window, cx| {
                cx.new(|cx| RuMenuBoard::bulk(true, window, cx))
            })
            .expect("open confirm menu");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, "04c_ru_menu_confirm_light");
    }

    // SessionSwitcher in Russian: Dark, Light, and narrow.
    for (name, mode, w, h) in [
        ("05a_ru_sessions_dark", ThemeMode::Dark, 1100.0, 640.0),
        ("05b_ru_sessions_light", ThemeMode::Light, 1100.0, 640.0),
        ("05c_ru_sessions_narrow_dark", ThemeMode::Dark, 520.0, 640.0),
    ] {
        let mut cx = new_headless(mode);
        let entries = ru_entries();
        let win = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                cx.new(|cx| SessionsBoard::new(entries, window, cx))
            })
            .expect("open ru sessions window");
        draw_and_save_in(&mut cx, win.into(), SUBDIR, name);
    }
}

#[test]
#[ignore]
fn capture_spoilers_light_audit() {
    let _lang = LocaleGuard::set("ru");
    let mut cx = new_headless(ThemeMode::Light);
    let win = cx
        .open_window(size(px(1100.0), px(680.0)), |window, cx| {
            cx.new(|cx| SpoilerSurfaceBoard::light_ru(window, cx))
        })
        .expect("open light spoiler board");
    let handle = win.into();

    draw_and_save_in(&mut cx, handle, SUBDIR, "06_spoilers_light_veiled");

    // Hover sidebar spoiler row -> mid-transition (~64ms) & settled revealed.
    move_mouse(&mut cx, handle, (110.0, 190.0));
    step_and_draw(&mut cx, handle, 64);
    draw_and_save_in(&mut cx, handle, SUBDIR, "07a_spoilers_light_mid_transition");
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(
        &mut cx,
        handle,
        SUBDIR,
        "07b_spoilers_light_sidebar_hovered",
    );

    // Hover topbar spoiler title.
    move_mouse(&mut cx, handle, (420.0, 20.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(&mut cx, handle, SUBDIR, "07c_spoilers_light_topbar_hovered");

    // Hover EmptySession recent spoiler row.
    move_mouse(&mut cx, handle, (480.0, 326.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(&mut cx, handle, SUBDIR, "07d_spoilers_light_empty_hovered");

    // Move away -> re-veils cleanly.
    move_mouse(&mut cx, handle, (1050.0, 650.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(&mut cx, handle, SUBDIR, "07e_spoilers_light_unhovered");

    // SessionSwitcher in Light theme (row + preview header).
    let mut cx2 = new_headless(ThemeMode::Light);
    let entries = vec![
        SessionEntry::new(sample_meta(
            "ses_secret_1",
            "План миграции зарплат Q4",
            "feat/spoiler-hover",
            true,
            45,
        ))
        .status(SessionStatus::Idle)
        .current(true)
        .spoilered(true)
        .usage(&sample_usage_with_elapsed())
        .last_messages(["Скрытое сообщение для проверки предпросмотра"]),
        SessionEntry::new(sample_meta(
            "ses_secret_2",
            "Инцидент в продакшене — БД",
            "fix/ndjson-limit",
            false,
            300,
        ))
        .status(SessionStatus::Idle)
        .spoilered(true),
    ];
    let win2 = cx2
        .open_window(size(px(1100.0), px(640.0)), |window, cx| {
            cx.new(|cx| SessionsBoard::new(entries, window, cx))
        })
        .expect("open light sessions spoiler board");
    let handle2 = win2.into();

    draw_and_save_in(&mut cx2, handle2, SUBDIR, "07f_sessions_light_veiled");
    move_mouse(&mut cx2, handle2, (200.0, 154.0));
    step_and_draw(&mut cx2, handle2, 350);
    draw_and_save_in(&mut cx2, handle2, SUBDIR, "07g_sessions_light_row_hovered");
    move_mouse(&mut cx2, handle2, (780.0, 136.0));
    step_and_draw(&mut cx2, handle2, 350);
    draw_and_save_in(
        &mut cx2,
        handle2,
        SUBDIR,
        "07h_sessions_light_preview_hovered",
    );
}

#[test]
#[ignore]
fn capture_spoiler_extremes_audit() {
    assert!(
        LONG_RU_EN_TITLE.chars().count() >= 70,
        "expected 70+ char title, got {}",
        LONG_RU_EN_TITLE.chars().count()
    );
    let _lang = LocaleGuard::set("ru");

    // Dark theme extreme titles (70-char Cyrillic+EN & 2-char "да"/"hi").
    let mut cx = new_headless(ThemeMode::Dark);
    let win = cx
        .open_window(size(px(1100.0), px(680.0)), |window, cx| {
            cx.new(|cx| SpoilerSurfaceBoard::extremes(window, cx))
        })
        .expect("open dark extremes board");
    let handle = win.into();
    draw_and_save_in(&mut cx, handle, SUBDIR, "08a_extremes_dark_veiled");
    move_mouse(&mut cx, handle, (110.0, 185.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(
        &mut cx,
        handle,
        SUBDIR,
        "08b_extremes_dark_long_hovered_sidebar",
    );
    move_mouse(&mut cx, handle, (430.0, 20.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(
        &mut cx,
        handle,
        SUBDIR,
        "08c_extremes_dark_long_hovered_topbar",
    );
    move_mouse(&mut cx, handle, (440.0, 358.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(
        &mut cx,
        handle,
        SUBDIR,
        "08d_extremes_dark_short_hovered_empty",
    );

    // Light theme extreme titles.
    let mut cx_l = new_headless(ThemeMode::Light);
    let win_l = cx_l
        .open_window(size(px(1100.0), px(680.0)), |window, cx| {
            cx.new(|cx| SpoilerSurfaceBoard::extremes(window, cx))
        })
        .expect("open light extremes board");
    let handle_l = win_l.into();
    draw_and_save_in(&mut cx_l, handle_l, SUBDIR, "08e_extremes_light_veiled");
    move_mouse(&mut cx_l, handle_l, (430.0, 20.0));
    step_and_draw(&mut cx_l, handle_l, 350);
    draw_and_save_in(
        &mut cx_l,
        handle_l,
        SUBDIR,
        "08f_extremes_light_long_hovered_topbar",
    );

    // SessionSwitcher extreme titles (Dark long hovered, Light short hovered).
    let make_entries = || {
        vec![
            SessionEntry::new(sample_meta(
                "ses_ext_long",
                LONG_RU_EN_TITLE,
                "feat/extreme-long-cyrillic-branch",
                true,
                20,
            ))
            .status(SessionStatus::Idle)
            .current(true)
            .spoilered(true)
            .usage(&sample_usage_with_elapsed())
            .last_messages(["Очень длинный заголовок 70+ символов для проверки"]),
            SessionEntry::new(sample_meta(
                "ses_ext_ru_short",
                SHORT_RU_TITLE,
                "dev",
                false,
                90,
            ))
            .status(SessionStatus::Idle)
            .spoilered(true),
            SessionEntry::new(sample_meta(
                "ses_ext_en_short",
                SHORT_EN_TITLE,
                "main",
                false,
                180,
            ))
            .status(SessionStatus::Idle)
            .spoilered(true),
        ]
    };

    let mut cx_sd = new_headless(ThemeMode::Dark);
    let win_sd = cx_sd
        .open_window(size(px(1100.0), px(640.0)), |window, cx| {
            cx.new(|cx| SessionsBoard::new(make_entries(), window, cx))
        })
        .expect("open dark sessions extremes");
    let handle_sd = win_sd.into();
    draw_and_save_in(
        &mut cx_sd,
        handle_sd,
        SUBDIR,
        "08g_extremes_sessions_dark_veiled",
    );
    move_mouse(&mut cx_sd, handle_sd, (220.0, 154.0));
    step_and_draw(&mut cx_sd, handle_sd, 350);
    draw_and_save_in(
        &mut cx_sd,
        handle_sd,
        SUBDIR,
        "08h_extremes_sessions_dark_long_hovered",
    );

    let mut cx_sl = new_headless(ThemeMode::Light);
    let win_sl = cx_sl
        .open_window(size(px(1100.0), px(640.0)), |window, cx| {
            cx.new(|cx| SessionsBoard::new(make_entries(), window, cx))
        })
        .expect("open light sessions extremes");
    let handle_sl = win_sl.into();
    move_mouse(&mut cx_sl, handle_sl, (150.0, 224.0));
    step_and_draw(&mut cx_sl, handle_sl, 350);
    draw_and_save_in(
        &mut cx_sl,
        handle_sl,
        SUBDIR,
        "08i_extremes_sessions_light_short_hovered",
    );
}

#[test]
#[ignore]
fn capture_sidebar_drawer_audit() {
    let _lang = LocaleGuard::set("ru");

    let mut cx = new_headless(ThemeMode::Dark);
    let win = cx
        .open_window(size(px(480.0), px(720.0)), |_, cx| {
            cx.new(|_| DrawerSidebarBoard::new())
        })
        .expect("open dark drawer window");
    let handle = win.into();
    draw_and_save_in(&mut cx, handle, SUBDIR, "09a_drawer_ru_dark_veiled");
    move_mouse(&mut cx, handle, (100.0, 184.0));
    step_and_draw(&mut cx, handle, 350);
    draw_and_save_in(
        &mut cx,
        handle,
        SUBDIR,
        "09b_drawer_ru_dark_spoiler_hovered",
    );

    let mut cx_l = new_headless(ThemeMode::Light);
    let win_l = cx_l
        .open_window(size(px(480.0), px(720.0)), |_, cx| {
            cx.new(|_| DrawerSidebarBoard::new())
        })
        .expect("open light drawer window");
    draw_and_save_in(
        &mut cx_l,
        win_l.into(),
        SUBDIR,
        "09c_drawer_ru_light_veiled",
    );
}
