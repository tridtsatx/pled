//! Visual audit captures for overlays, lightbox, and anchored popovers.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, FocusHandle, Image, ImageFormat, ImageSource, Render, SharedString,
    Window, div, point, px, size,
};
use pled_harness_app::model_catalog::Flags;
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, AuthState, AutoEffortMode, CallId, Effort,
    FUSION_MODEL_ID, FusionPick, ModelFlags, ModelInfo, ModelKind, ModelRoute, ModelTier,
    ProviderAuthInfo, RateWindowInfo, ResetCredit, ResetCredits, ToastLevel, ToolStatus,
    TranscriptItem, TranscriptKind, UsageTotals,
};

use crate::lightbox::{LightboxContent, render_lightbox};
use crate::overlays::folder_picker::{FolderPicker, FolderSource};
use crate::overlays::models::{
    BenchmarkRanks, ModelBenchmarks, ModelPicker, ModelPickerInput, ModelPickerView,
};
use crate::overlays::palette::{CommandPalette, PaletteCategory, PaletteItem};
use crate::overlays::paste_editor::PasteEditorOverlay;
use crate::overlays::peek::{AgentPeek, AgentPeekData};
use crate::overlays::prompt_history::PromptHistoryOverlay;
use crate::overlays::shortcuts::{ShortcutEntry, ShortcutsSheet};
use crate::shell::context_popover::{SubscriptionPanel, render_context_popover};
use crate::shell::effort_popover::render_effort_popover;
use crate::shell::reset_panel::ResetPanelView;
use crate::shell::reset_popover_block::ResetCallbacks;
use crate::shell::voice_menu::VoiceMenu;
use crate::theme::{ActiveTheme as _, ThemeMode};

use super::{LocaleGuard, draw_and_save_in, new_headless, sample_png_bytes, step_and_draw};

fn save(cx: &mut gpui::HeadlessAppContext, window: gpui::AnyWindowHandle, name: &str) {
    draw_and_save_in(cx, window, "overlays", name);
}

struct EntityHost<T> {
    child: Entity<T>,
}

impl<T: Render + 'static> Render for EntityHost<T> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .relative()
            .size_full()
            .bg(theme.bg)
            .child(self.child.clone())
    }
}

struct PopoverHost {
    kind: PopoverKind,
}

enum PopoverKind {
    Context {
        usage: Box<UsageTotals>,
        model_label: String,
        rate_windows: Vec<RateWindowInfo>,
        reset: Option<ResetPanelView>,
    },
    Effort {
        current: Effort,
    },
}

impl Render for PopoverHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let noop = Rc::new(|_: &mut Window, _: &mut gpui::App| {});
        let popover = match &self.kind {
            PopoverKind::Context {
                usage,
                model_label,
                rate_windows,
                reset,
            } => {
                let anchor = Bounds::new(point(px(260.0), px(20.0)), size(px(140.0), px(28.0)));
                let reset_pair = reset.clone().map(|v| {
                    (
                        v,
                        ResetCallbacks {
                            on_arm: noop.clone(),
                            on_confirm: noop.clone(),
                            on_cancel: noop.clone(),
                        },
                    )
                });
                render_context_popover(
                    anchor,
                    usage,
                    Some(model_label.as_str()),
                    SubscriptionPanel {
                        rate_windows,
                        reset: reset_pair,
                    },
                    noop.clone(),
                    noop.clone(),
                    noop,
                )
            }
            PopoverKind::Effort { current } => {
                let anchor = Bounds::new(point(px(300.0), px(260.0)), size(px(110.0), px(28.0)));
                let on_select = Rc::new(|_: Effort, _: &mut Window, _: &mut gpui::App| {});
                let on_select_auto =
                    Rc::new(|_: AutoEffortMode, _: &mut Window, _: &mut gpui::App| {});
                render_effort_popover(
                    anchor,
                    *current,
                    AutoEffortMode::Off,
                    false,
                    None,
                    on_select,
                    on_select_auto,
                    noop,
                )
            }
        };
        div().relative().size_full().bg(theme.bg).child(popover)
    }
}

struct LightboxHost {
    id: u64,
    name: SharedString,
    meta: SharedString,
    image: Option<ImageSource>,
    focus: FocusHandle,
}

impl LightboxHost {
    fn close(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
}

impl Render for LightboxHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let content = LightboxContent {
            id: self.id,
            name: self.name.clone(),
            meta: self.meta.clone(),
            image: self.image.clone(),
        };
        div()
            .relative()
            .size_full()
            .bg(theme.bg)
            .child(render_lightbox(
                content,
                Self::close,
                &self.focus,
                &theme,
                window,
                cx,
            ))
    }
}

fn palette_items() -> Vec<PaletteItem> {
    vec![
        PaletteItem::new("action:new", "New session", PaletteCategory::Action)
            .keys(["Ctrl", "N"])
            .description("Start a fresh coding session"),
        PaletteItem::new(
            "action:review",
            "Review changes in diff view",
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "D"])
        .description("Inspect modified files and staged hunks"),
        PaletteItem::new(
            "action:перезапуск",
            "Перезапустить фоновый демон и обновить сессию",
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "Shift", "R"])
        .description("Переподключение к сокету и перечитывание конфигурации"),
        PaletteItem::new("cmd:compact", "/compact", PaletteCategory::SlashCommand)
            .description("Summarize history to reclaim context window"),
        PaletteItem::new("cmd:model", "/model", PaletteCategory::SlashCommand)
            .keys(["Ctrl", "M"])
            .description("Switch active provider and reasoning model"),
        PaletteItem::new("skill:release", "/release", PaletteCategory::Skill)
            .description("Prepare changelog, tag, and release verification"),
        PaletteItem::new(
            "set:theme",
            "Appearance · Theme mode",
            PaletteCategory::Setting,
        )
        .description("Переключить светлую или тёмную тему интерфейса"),
        PaletteItem::new(
            "model:anthropic/claude-sonnet-4-6",
            "anthropic/claude-sonnet-4-6",
            PaletteCategory::Model,
        )
        .description("200K context · Frontier reasoning"),
        PaletteItem::new(
            "session:s_secret",
            "Секретный аудит безопасности и ротация ключей продакшена",
            PaletteCategory::Session,
        )
        .description("~/Documents/zed/codeapp · current"),
        PaletteItem::new(
            "file:overlays_palette",
            "crates/pled-harness-gui/src/overlays/palette/render.rs",
            PaletteCategory::File,
        )
        .description("Command palette row renderer"),
        PaletteItem::new(
            "key:shortcuts",
            "Keyboard shortcuts sheet",
            PaletteCategory::Key,
        )
        .keys(["Ctrl", "/"])
        .description("Show filterable keybinding reference"),
    ]
}

fn model_info(
    provider: &str,
    id: &str,
    name: &str,
    kind: ModelKind,
    tier: Option<ModelTier>,
    vision: bool,
    reasoning: bool,
) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: name.to_owned(),
        context_window: Some(200_000),
        supports_reasoning: reasoning,
        supports_vision: vision,
        supported_efforts: reasoning
            .then(|| vec![Effort::Low, Effort::Medium, Effort::High, Effort::Max]),
        pricing: None,
        max_output: Some(32_000),
        kind,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier,
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    }
}

fn signed_in_provider(id: &str, name: &str) -> ProviderAuthInfo {
    ProviderAuthInfo {
        id: id.to_owned(),
        display_name: name.to_owned(),
        auth_kind: "api_key".to_owned(),
        detail: String::new(),
        recommended: id == "anthropic",
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    }
}

fn rich_model_input(
    view: ModelPickerView,
    query: Option<&str>,
    selected: Option<ModelRoute>,
) -> ModelPickerInput {
    let mut flags: Flags = HashMap::new();
    flags.insert(
        "anthropic/claude-sonnet-4-6".to_owned(),
        ModelFlags {
            favorite: true,
            ..ModelFlags::default()
        },
    );
    flags.insert(
        "devin/fusion".to_owned(),
        ModelFlags {
            favorite: true,
            ..ModelFlags::default()
        },
    );

    let mut benchmarks: HashMap<String, ModelBenchmarks> = HashMap::new();
    benchmarks.insert(
        "claude-sonnet-4-6".to_owned(),
        ModelBenchmarks {
            coding_index: Some(68.4),
            intelligence_index: Some(64.2),
            agentic_index: Some(71.0),
            ranks: Some(BenchmarkRanks {
                coding: Some(1),
                intelligence: Some(2),
                agentic: Some(1),
            }),
            output_tps: Some(82.0),
            ttft_s: Some(0.9),
            blended_price: Some(6.0),
            source_date: Some("2026-12".to_owned()),
        },
    );

    let mut rate_limits = BTreeMap::new();
    rate_limits.insert(
        "anthropic".to_owned(),
        vec![RateWindowInfo {
            id: "five_hour".to_owned(),
            utilization: 0.42,
            resets_at: None,
        }],
    );

    let current_model =
        selected.or_else(|| Some(ModelRoute::new("anthropic", "claude-sonnet-4-6")));

    ModelPickerInput {
        models: vec![
            model_info(
                "devin",
                FUSION_MODEL_ID,
                "Devin Fusion",
                ModelKind::Chat,
                Some(ModelTier::Frontier),
                true,
                true,
            ),
            model_info(
                "devin",
                "swe-1.5",
                "SWE-1.5",
                ModelKind::Chat,
                Some(ModelTier::Frontier),
                true,
                true,
            ),
            model_info(
                "devin",
                "swe-mini",
                "SWE Mini Fast",
                ModelKind::Chat,
                Some(ModelTier::Flash),
                false,
                true,
            ),
            model_info(
                "anthropic",
                "claude-opus-4-6",
                "Claude Opus 4.6",
                ModelKind::Chat,
                Some(ModelTier::Frontier),
                true,
                true,
            ),
            {
                let mut m = model_info(
                    "anthropic",
                    "claude-sonnet-4-6",
                    "Claude Sonnet 4.6",
                    ModelKind::Chat,
                    Some(ModelTier::Standard),
                    true,
                    true,
                );
                m.supports_audio = true;
                m
            },
            {
                let mut m = model_info(
                    "openai",
                    "gpt-5-codex",
                    "GPT-5 Codex",
                    ModelKind::Chat,
                    Some(ModelTier::Frontier),
                    true,
                    true,
                );
                m.supports_audio = true;
                m
            },
            model_info(
                "openai",
                "gpt-5-mini",
                "GPT-5 Mini",
                ModelKind::Chat,
                Some(ModelTier::Flash),
                false,
                false,
            ),
        ],
        flags,
        recent_models: vec![
            "anthropic/claude-sonnet-4-6".to_owned(),
            "openai/gpt-5-codex".to_owned(),
        ],
        auth_providers: vec![
            signed_in_provider("devin", "Devin"),
            signed_in_provider("anthropic", "Anthropic"),
            signed_in_provider("openai", "OpenAI"),
        ],
        provider_icons: HashMap::new(),
        transport_rate_limits: rate_limits,
        benchmarks,
        current_model,
        current_fusion: Some(FusionPick {
            lead: ModelRoute::new("devin", "swe-1.5"),
            sidekick: ModelRoute::new("devin", "swe-mini"),
        }),
        current_effort: Effort::High,
        context_tokens: 48_200,
        initial_query: query.map(str::to_owned),
        initial_scope: None,
        initial_kind: Some(ModelKind::Chat),
        view,
        zdr_only: false,
        strict_zdr: false,
        list_health: Default::default(),
    }
}

fn shortcut_entries() -> Vec<ShortcutEntry> {
    vec![
        ShortcutEntry::new("General", "Open command palette", ["Ctrl", "K"]).note("or Shift Shift"),
        ShortcutEntry::new("General", "Switch model", ["Ctrl", "M"]),
        ShortcutEntry::new("General", "Toggle sidebar", ["Ctrl", "B"])
            .alt_chord(["Ctrl", "Shift", "B"]),
        ShortcutEntry::new("General", "Keyboard shortcuts", ["Ctrl", "/"]),
        ShortcutEntry::new(
            "Session",
            "Открыть выбор папки проекта с длинным путём",
            ["Ctrl", "O"],
        ),
        ShortcutEntry::new("Session", "Search prompt history", ["Ctrl", "R"]),
        ShortcutEntry::new("Session", "Cancel active turn", ["Esc"]),
        ShortcutEntry::new(
            "Composer",
            "Отправить сообщение немедленно (steer)",
            ["Ctrl", "Enter"],
        ),
        ShortcutEntry::new("Composer", "New line in composer", ["Shift", "Enter"]),
        ShortcutEntry::new("Composer", "Toggle voice dictation", ["Ctrl", "Space"]),
    ]
}

fn sample_peek_data(ru: bool) -> AgentPeekData {
    let id = AgentId::new("agt_sub_1");
    let info = AgentInfo {
        id: id.clone(),
        name: if ru {
            "Инспектор макетов и оверлеев интерфейса с длинным названием".to_owned()
        } else {
            "overlay-layout-inspector".to_owned()
        },
        kind: AgentKind::Sub,
        status: AgentStatus::RunningTool,
        activity: Some(if ru {
            "Проверка переносов и переполнения кириллицы в поповере контекста".to_owned()
        } else {
            "Reading context_popover.rs".to_owned()
        }),
        started_at_ms: 1_000,
        finished_at_ms: None,
        tokens_in: 24_800,
        tokens_out: 5_400,
        model: ModelRoute::new("anthropic", "claude-sonnet-4-6"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    };

    let transcript = vec![
        TranscriptItem {
            seq: 1,
            agent: id.clone(),
            ts_ms: 1_200,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("c1"),
                name: "grep".to_owned(),
                title: "grep min_w_0 crates/pled-harness-gui/src/overlays/".to_owned(),
                intent: None,
                status: ToolStatus::Ok,
                preview: String::new(),
                diff: None,
                duration_ms: Some(18),
                task: None,
            },
        },
        TranscriptItem {
            seq: 2,
            agent: id.clone(),
            ts_ms: 1_400,
            kind: TranscriptKind::ToolCall {
                call_id: CallId::new("c2"),
                name: "read".to_owned(),
                title: "read crates/pled-harness-gui/src/lightbox.rs".to_owned(),
                intent: None,
                status: ToolStatus::Ok,
                preview: String::new(),
                diff: None,
                duration_ms: Some(9),
                task: None,
            },
        },
        TranscriptItem {
            seq: 3,
            agent: id.clone(),
            ts_ms: 1_800,
            kind: TranscriptKind::Assistant {
                text: if ru {
                    "Нашёл возможное переполнение в подписи lightbox.rs при длинном имени файла и в кнопках футера context_popover.rs.".to_owned()
                } else {
                    "Found potential caption overflow in lightbox.rs and footer wrapping risk in context_popover.rs.".to_owned()
                },
                complete: true,
            },
        },
        TranscriptItem {
            seq: 4,
            agent: id,
            ts_ms: 2_100,
            kind: TranscriptKind::Notice {
                level: ToastLevel::Warn,
                text: if ru {
                    "Узкое окно 420px: проверяю ширину футера и кнопок".to_owned()
                } else {
                    "Checking narrow 420px footer button wrapping".to_owned()
                },
            },
        },
    ];

    AgentPeekData::new(
        info,
        if ru {
            "Проверить все модальные окна, лайтбокс и всплывающие панели в тёмной/светлой теме и узком окне".to_owned()
        } else {
            "Audit overlays, lightbox, and anchored popovers for clipping and overflow".to_owned()
        },
    )
    .cost_usd(0.18)
    .elapsed_ms(47_000)
    .transcript(transcript)
    .turn_active(true)
}

fn sample_context_usage(high: bool) -> UsageTotals {
    UsageTotals {
        context_tokens: if high { 168_400 } else { 84_200 },
        context_window: Some(200_000),
        input: 92_400,
        output: 11_300,
        cache_read: 64_000,
        cache_write: 4_200,
        turns: 14,
        cost_usd: Some(0.8421),
        unpriced_requests: 0,
        ..UsageTotals::default()
    }
}

fn sample_rate_windows() -> Vec<RateWindowInfo> {
    vec![
        RateWindowInfo {
            id: "five_hour".to_owned(),
            utilization: 0.72,
            resets_at: Some(1_800_000_000),
        },
        RateWindowInfo {
            id: "seven_day".to_owned(),
            utilization: 0.34,
            resets_at: Some(1_800_400_000),
        },
    ]
}

fn sample_reset_view(armed: bool) -> Option<ResetPanelView> {
    let credits = ResetCredits {
        provider: "openai".to_owned(),
        supported: true,
        available: 2,
        credits: vec![ResetCredit {
            id: "rc_1".to_owned(),
            expires_at: Some(1_800_019_200),
        }],
    };
    ResetPanelView::new(Some(&credits), 1_800_000_000, armed)
}

#[test]
#[ignore]
fn audit_palette() {
    let cases = [
        ("palette_dark", ThemeMode::Dark, None, "re", (1100.0, 760.0)),
        (
            "palette_light",
            ThemeMode::Light,
            None,
            "se",
            (1100.0, 760.0),
        ),
        (
            "palette_ru",
            ThemeMode::Dark,
            Some("ru"),
            "пере",
            (1100.0, 760.0),
        ),
        (
            "palette_narrow_ru",
            ThemeMode::Dark,
            Some("ru"),
            "",
            (520.0, 700.0),
        ),
    ];
    for (name, mode, lang, query, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let child =
                    cx.new(|cx| CommandPalette::with_query(palette_items(), query, window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open palette window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_model_picker() {
    let fusion = Some(ModelRoute::new("devin", FUSION_MODEL_ID));
    let codex = Some(ModelRoute::new("openai", "gpt-5-codex"));
    let cases = [
        (
            "model_picker_simple_dark",
            ThemeMode::Dark,
            None,
            ModelPickerView::Simple,
            None,
            fusion.clone(),
            (1100.0, 760.0),
        ),
        (
            "model_picker_simple_light",
            ThemeMode::Light,
            None,
            ModelPickerView::Simple,
            None,
            None,
            (1100.0, 760.0),
        ),
        (
            "model_picker_advanced_dark",
            ThemeMode::Dark,
            None,
            ModelPickerView::Advanced,
            None,
            fusion.clone(),
            (1100.0, 760.0),
        ),
        (
            "model_picker_use_for_4_dark",
            ThemeMode::Dark,
            None,
            ModelPickerView::Advanced,
            None,
            codex.clone(),
            (1100.0, 760.0),
        ),
        (
            "model_picker_use_for_4_ru",
            ThemeMode::Dark,
            Some("ru"),
            ModelPickerView::Advanced,
            None,
            codex,
            (1100.0, 760.0),
        ),
        (
            "model_picker_search_dark",
            ThemeMode::Dark,
            None,
            ModelPickerView::Simple,
            Some("son"),
            None,
            (1100.0, 760.0),
        ),
        (
            "model_picker_narrow_520",
            ThemeMode::Dark,
            None,
            ModelPickerView::Advanced,
            None,
            None,
            (520.0, 720.0),
        ),
        (
            "model_picker_simple_narrow_520_ru",
            ThemeMode::Dark,
            Some("ru"),
            ModelPickerView::Simple,
            None,
            fusion,
            (520.0, 720.0),
        ),
        (
            "model_picker_advanced_ru",
            ThemeMode::Dark,
            Some("ru"),
            ModelPickerView::Advanced,
            None,
            None,
            (1100.0, 760.0),
        ),
    ];
    for (name, mode, lang, view, query, selected, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let input = rich_model_input(view, query, selected);
                let child = cx.new(|cx| ModelPicker::new(input, window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open model picker window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_shortcuts() {
    let cases = [
        ("shortcuts_dark", ThemeMode::Dark, None, "", (1100.0, 760.0)),
        (
            "shortcuts_light",
            ThemeMode::Light,
            None,
            "",
            (1100.0, 760.0),
        ),
        (
            "shortcuts_ru",
            ThemeMode::Dark,
            Some("ru"),
            "отпр",
            (1100.0, 760.0),
        ),
        (
            "shortcuts_narrow_ru",
            ThemeMode::Dark,
            Some("ru"),
            "",
            (520.0, 720.0),
        ),
    ];
    for (name, mode, lang, query, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let child = cx.new(|cx| {
                    let mut sheet = ShortcutsSheet::new(shortcut_entries(), window, cx);
                    if !query.is_empty() {
                        sheet.set_query(query, window, cx);
                    }
                    sheet
                });
                cx.new(|_| EntityHost { child })
            })
            .expect("open shortcuts window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_folder_picker() {
    let recent = vec![
        PathBuf::from(
            "/home/hadvart/Documents/zed/codeapp/crates/pled-harness-gui/src/overlays/models",
        ),
        PathBuf::from(
            "/srv/deployments/production/very-long-service-name-without-breaks-0123456789/current/config",
        ),
        PathBuf::from(
            "/home/hadvart/Проекты/длинный-путь-с-кириллицей-и-пробелами/подпапка интерфейса/модалки",
        ),
    ];
    let cases = [
        ("folder_picker_dark", ThemeMode::Dark, None, (1000.0, 680.0)),
        (
            "folder_picker_ru",
            ThemeMode::Dark,
            Some("ru"),
            (1000.0, 680.0),
        ),
        (
            "folder_picker_narrow_ru",
            ThemeMode::Dark,
            Some("ru"),
            (500.0, 680.0),
        ),
    ];
    for (name, mode, lang, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let recent_clone = recent.clone();
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let start = PathBuf::from("/");
                let source = FolderSource::Host {
                    name: "build-box-eu-west-1.internal".to_owned(),
                    recent: recent_clone,
                };
                let child = cx.new(|cx| FolderPicker::new(start, source, window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open folder picker window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_prompt_history() {
    let entries = vec![
        "Проверь вёрстку модальных окон на кириллице:\n1. Командная палитра с длинными описаниями\n2. Окно выбора модели на 520px\n3. ДлиннаяНеразрывнаяСтрока_0123456789_abcdefghijklmnopqrstuvwxyz_END_MARKER".to_owned(),
        "Audit ContextPopover and ResetPanel in Light theme and narrow widths;\nverify that rate limit rows never clip timestamps or percentages.".to_owned(),
        "Исправить выравнивание иконки закрытия в lightbox.rs когда имя файла занимает больше одной строки и содержит много символов подряд".to_owned(),
    ];
    let cases = [
        (
            "prompt_history_dark",
            ThemeMode::Dark,
            None,
            (1040.0, 720.0),
        ),
        (
            "prompt_history_ru",
            ThemeMode::Dark,
            Some("ru"),
            (1040.0, 720.0),
        ),
        (
            "prompt_history_narrow_ru",
            ThemeMode::Dark,
            Some("ru"),
            (500.0, 700.0),
        ),
    ];
    for (name, mode, lang, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let entries_clone = entries.clone();
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let child = cx.new(|cx| PromptHistoryOverlay::new(entries_clone, window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open prompt history window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_paste_editor() {
    let content = "\
Проверяем редактор большой вставленной заметки с русским текстом и длинными строками без пробелов.\n\
super_long_unbreakable_identifier_0123456789_abcdefghijklmnopqrstuvwxyz_0123456789_abcdefghijklmnopqrstuvwxyz_0123456789_END\n\
Вторая строка: проверка переносов, высоты окна, кнопок Удалить / Развернуть / Отмена / Сохранить.";
    let cases = [
        ("paste_editor_dark", ThemeMode::Dark, None, (1040.0, 720.0)),
        (
            "paste_editor_ru",
            ThemeMode::Dark,
            Some("ru"),
            (560.0, 680.0),
        ),
    ];
    for (name, mode, lang, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let child = cx.new(|cx| {
                    PasteEditorOverlay::new(
                        7,
                        "paste-very-long-filename-without-breaks-2026-12-29.txt",
                        content,
                        window,
                        cx,
                    )
                });
                cx.new(|_| EntityHost { child })
            })
            .expect("open paste editor window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_agent_peek() {
    let cases = [
        ("agent_peek_dark", ThemeMode::Dark, None, (900.0, 660.0)),
        ("agent_peek_ru", ThemeMode::Dark, Some("ru"), (900.0, 660.0)),
        (
            "agent_peek_narrow_ru",
            ThemeMode::Dark,
            Some("ru"),
            (400.0, 660.0),
        ),
    ];
    for (name, mode, lang, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let ru = lang == Some("ru");
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |window, cx| {
                let anchor = Bounds::new(
                    point(px(dims.0 - 160.0), px(24.0)),
                    size(px(140.0), px(28.0)),
                );
                let child = cx.new(|cx| AgentPeek::new(anchor, sample_peek_data(ru), window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open agent peek window");
        step_and_draw(&mut cx, window.into(), 32);
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_lightbox() {
    let png = sample_png_bytes(44, 118, 178);
    let image_src = || {
        Some(ImageSource::Image(Arc::new(Image::from_bytes(
            ImageFormat::Png,
            png.to_vec(),
        ))))
    };
    let long_name = "screenshot_very_long_filename_without_spaces_for_overflow_check_2026_12_29_финальный_снимок.png";
    let cases = [
        (
            "lightbox_loaded_dark",
            ThemeMode::Dark,
            None,
            "preview_sample.png",
            "160×100 · 4.2 KB",
            true,
            (960.0, 640.0),
        ),
        (
            "lightbox_fallback_ru",
            ThemeMode::Dark,
            Some("ru"),
            long_name,
            "image/png · ошибка",
            false,
            (960.0, 640.0),
        ),
        (
            "lightbox_loaded_long_name_ru",
            ThemeMode::Light,
            Some("ru"),
            long_name,
            "160×100 · 4.2 KB",
            true,
            (640.0, 480.0),
        ),
    ];
    for (name, mode, lang, fname, meta, has_img, dims) in cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let img = if has_img { image_src() } else { None };
        let window = cx
            .open_window(size(px(dims.0), px(dims.1)), |_window, cx| {
                cx.new(|cx| LightboxHost {
                    id: 1,
                    name: SharedString::from(fname),
                    meta: SharedString::from(meta),
                    image: img,
                    focus: cx.focus_handle(),
                })
            })
            .expect("open lightbox window");
        save(&mut cx, window.into(), name);
    }
}

#[test]
#[ignore]
fn audit_popovers() {
    let ctx_cases = [
        (
            "context_popover_dark",
            ThemeMode::Dark,
            None,
            "claude-sonnet-4-6",
            false,
            false,
        ),
        (
            "context_popover_light",
            ThemeMode::Light,
            None,
            "gpt-5-codex",
            true,
            true,
        ),
        (
            "context_popover_ru",
            ThemeMode::Dark,
            Some("ru"),
            "anthropic/claude-opus-4-6-extended-thinking",
            true,
            true,
        ),
    ];
    for (name, mode, lang, model, high, armed) in ctx_cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(460.0), px(520.0)), |_window, cx| {
                cx.new(|_| PopoverHost {
                    kind: PopoverKind::Context {
                        usage: Box::new(sample_context_usage(high)),
                        model_label: model.to_owned(),
                        rate_windows: sample_rate_windows(),
                        reset: sample_reset_view(armed),
                    },
                })
            })
            .expect("open context popover window");
        save(&mut cx, window.into(), name);
    }

    let eff_cases = [
        ("effort_popover_dark", ThemeMode::Dark, None, Effort::High),
        (
            "effort_popover_light",
            ThemeMode::Light,
            None,
            Effort::Medium,
        ),
        (
            "effort_popover_ru",
            ThemeMode::Dark,
            Some("ru"),
            Effort::Max,
        ),
    ];
    for (name, mode, lang, effort) in eff_cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(440.0), px(340.0)), |_window, cx| {
                cx.new(|_| PopoverHost {
                    kind: PopoverKind::Effort { current: effort },
                })
            })
            .expect("open effort popover window");
        save(&mut cx, window.into(), name);
    }

    let voice_cases = [
        ("voice_menu_dark", ThemeMode::Dark, None),
        ("voice_menu_light", ThemeMode::Light, None),
        ("voice_menu_ru", ThemeMode::Dark, Some("ru")),
    ];
    for (name, mode, lang) in voice_cases {
        let _guard = lang.map(LocaleGuard::set);
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(440.0), px(460.0)), |window, cx| {
                let anchor = Bounds::new(point(px(280.0), px(400.0)), size(px(120.0), px(28.0)));
                let child = cx.new(|cx| VoiceMenu::new(anchor, None, true, false, window, cx));
                cx.new(|_| EntityHost { child })
            })
            .expect("open voice menu window");
        step_and_draw(&mut cx, window.into(), 32);
        save(&mut cx, window.into(), name);
    }
}
