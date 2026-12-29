//! Overlay host, data snapshot builders for all existing overlays & full-screen views,
//! responsive drawer scrim, and toast notifications.

use std::collections::BTreeMap;

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Entity, MouseButton, Pixels, SharedString, deferred, div};
use pled_harness_app::state::Connection;
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{AgentId, SessionId};

use crate::app::AppModel;
use crate::app::gui_prefs::SessionSpoilers;
use crate::overlays::context_menu::SelectionMenu;
use crate::overlays::folder_picker::FolderPicker;
use crate::overlays::models::{ModelPicker, ModelPickerInput};
use crate::overlays::palette::{
    CommandPalette, PaletteCategory, PaletteItem, slash_command_palette_items,
};
use crate::overlays::paste_editor::PasteEditorOverlay;
use crate::overlays::peek::{AgentPeek, AgentPeekData};
use crate::overlays::prompt_history::PromptHistoryOverlay;
use crate::overlays::sessions::{SessionEntry, SessionSwitcher};
use crate::overlays::shortcuts::ShortcutsSheet;
use crate::theme::ActiveTheme as _;
use crate::views::{
    ContextSnapshot, DaemonSectionInfo, EmptySessionInput, FREE_PROVIDER_ID, FREE_PROVIDER_NAME,
    FirstRunFolderOption, FirstRunInput, FirstRunSelectedProvider, RecentSessionItem,
    SettingsInput, compact_home_path, count_first_run_chat_models,
};

use super::keymap::default_shortcuts;
use super::session_logic::resolve_live_session_meta;

/// Maximum indexed project files pushed into the command palette at once.
pub const MAX_PALETTE_FILES: usize = 200;

/// Currently open overlay hosted above the workspace.
pub enum ActiveOverlay {
    Palette(Entity<CommandPalette>),
    FolderPicker(Entity<FolderPicker>),
    ModelPicker(Entity<ModelPicker>),
    Sessions(Entity<SessionSwitcher>),
    Shortcuts(Entity<ShortcutsSheet>),
    Selection(Entity<SelectionMenu>),
    VoiceMenu(Entity<super::voice_menu::VoiceMenu>),
    PasteEditor(Entity<PasteEditorOverlay>),
    PromptHistory(Entity<PromptHistoryOverlay>),
    AgentPeek {
        agent: AgentId,
        entity: Entity<AgentPeek>,
    },
    EffortPopover {
        anchor: Bounds<Pixels>,
    },
    ContextPopover {
        anchor: Bounds<Pixels>,
    },
}

/// Builds the full [`PaletteItem`] list from core actions, slash commands, skills, models,
/// sessions, settings tabs, shortcuts, and indexed project files.
pub fn build_palette_items(app: &AppModel) -> Vec<PaletteItem> {
    let beginner = app.is_beginner_mode();
    let mut items = vec![
        PaletteItem::new(
            "action:new_session",
            t!("overlay-palette-action-new-session"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "N"])
        .description(t!("overlay-palette-action-new-session-desc")),
        PaletteItem::new(
            "action:clone_session",
            "Clone session",
            PaletteCategory::Action,
        )
        .description("Duplicate the active session with full history, compaction, and plan"),
        PaletteItem::new(
            "action:branch_latest",
            "Branch from latest",
            PaletteCategory::Action,
        )
        .description("Start a new branch from the latest persisted message"),
        PaletteItem::new(
            "action:sessions",
            t!("overlay-palette-action-sessions"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "P"])
        .description(t!("overlay-palette-action-sessions-desc")),
        PaletteItem::new(
            "action:model_picker",
            t!("overlay-palette-action-model-picker"),
            PaletteCategory::Action,
        )
        .keys(["Alt", "M"])
        .description(t!("overlay-palette-action-model-picker-desc")),
        PaletteItem::new(
            "action:voice",
            t!("overlay-palette-action-voice"),
            PaletteCategory::Action,
        )
        .keys(["Alt", "V"])
        .description(t!("overlay-palette-action-voice-desc")),
        PaletteItem::new(
            "action:clear",
            t!("overlay-palette-action-clear"),
            PaletteCategory::Action,
        )
        .description(t!("overlay-palette-action-clear-desc")),
        PaletteItem::new(
            "action:settings",
            t!("overlay-palette-action-settings"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", ","])
        .description(t!("overlay-palette-action-settings-desc")),
        PaletteItem::new(
            "action:usage",
            t!("shell-sidebar-usage"),
            PaletteCategory::Action,
        ),
        PaletteItem::new(
            "action:prompt_history",
            t!("shell-palette-prompt-history"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "Shift", "R"]),
        PaletteItem::new(
            "action:toggle_beginner_mode",
            t!("overlay-palette-action-toggle-beginner"),
            PaletteCategory::Action,
        )
        .description(t!("overlay-palette-action-toggle-beginner-desc")),
        PaletteItem::new(
            "action:shortcuts",
            t!("overlay-palette-action-shortcuts"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "/"])
        .description(t!("overlay-palette-action-shortcuts-desc")),
        PaletteItem::new(
            "action:report_bug",
            t!("overlay-palette-action-report-bug"),
            PaletteCategory::Action,
        )
        .description(t!("overlay-palette-action-report-bug-desc")),
        PaletteItem::new(
            "action:send_feedback",
            t!("overlay-palette-action-send-feedback"),
            PaletteCategory::Action,
        )
        .description(t!("overlay-palette-action-send-feedback-desc")),
        PaletteItem::new(
            "action:toggle_sidebar",
            t!("overlay-palette-action-toggle-sidebar"),
            PaletteCategory::Action,
        )
        .keys(["Ctrl", "B"]),
    ];
    if !beginner {
        items.extend([
            PaletteItem::new(
                "action:cycle_mode",
                t!("overlay-palette-action-cycle-mode"),
                PaletteCategory::Action,
            )
            .keys(["Shift", "Tab"])
            .description(t!("overlay-palette-action-cycle-mode-desc")),
            PaletteItem::new(
                "action:cycle_effort",
                t!("overlay-palette-action-cycle-effort"),
                PaletteCategory::Action,
            )
            .keys(["Alt", "E"])
            .description(t!("overlay-palette-action-cycle-effort-desc")),
            PaletteItem::new(
                "action:context",
                t!("overlay-palette-action-context"),
                PaletteCategory::Action,
            )
            .keys(["Ctrl", "Alt", "C"])
            .description(t!("overlay-palette-action-context-desc")),
            PaletteItem::new(
                "action:compact",
                t!("overlay-palette-action-compact"),
                PaletteCategory::Action,
            )
            .description(t!("overlay-palette-action-compact-desc")),
            PaletteItem::new(
                "action:toggle_rail",
                t!("overlay-palette-action-toggle-rail"),
                PaletteCategory::Action,
            )
            .keys(["Ctrl", "Alt", "B"]),
        ]);
    }

    if app.core.session.turn_active {
        items.push(
            PaletteItem::new(
                "action:stop",
                t!("overlay-palette-action-stop"),
                PaletteCategory::Action,
            )
            .keys(["Esc", "Esc"])
            .description(t!("overlay-palette-action-stop-desc")),
        );
    }

    // Registered slash commands and dynamic skills.
    items.extend(slash_command_palette_items());

    // Models.
    for model in &app.core.models {
        let route_str = model.route.to_string();
        items.push(
            PaletteItem::new(
                format!("model:{route_str}"),
                model.display_name.clone(),
                PaletteCategory::Model,
            )
            .description(route_str),
        );
    }

    // Sessions.
    let live_meta = app.core.session.meta.as_ref();
    let current_id = live_meta.map(|m| &m.id);
    for meta in &app.core.sessions {
        let effective = resolve_live_session_meta(meta, live_meta);
        let mut desc = compact_home_path(&effective.cwd);
        if current_id == Some(&effective.id) {
            desc = t!("overlay-palette-session-current", path = desc);
        }
        items.push(
            PaletteItem::new(
                format!("session:{}", effective.id.as_str()),
                effective.title(),
                PaletteCategory::Session,
            )
            .description(desc),
        );
    }

    // Settings tabs (a remote window's own, and Beginner Mode's subset).
    let remote = app.remote().is_some();
    for tab in SettingsTab::ALL.into_iter().filter(|tab| {
        crate::remote::gate::settings_tab_shown(*tab, remote)
            && crate::views::beginner_gate::settings_tab_shown(*tab, beginner)
    }) {
        items.push(
            PaletteItem::new(
                format!("settings_tab:{}", tab.label()),
                t!(
                    "overlay-palette-settings-tab-title",
                    tab = pled_harness_app::settings_catalog::tab_label(tab),
                ),
                PaletteCategory::Setting,
            )
            .description(t!("overlay-palette-settings-tab-desc")),
        );
    }

    // Indexed project files (bounded to keep fuzzy palette snappy).
    if let Some(index) = app.core.file_index.ready_for(&app.core.cwd()) {
        for path in index.paths().iter().take(MAX_PALETTE_FILES) {
            items.push(PaletteItem::new(
                format!("file:{path}"),
                path.to_string(),
                PaletteCategory::File,
            ));
        }
    }

    items
}

/// Builds sidebar and [`SessionSwitcher`] entries from `app`'s sessions and live status map.
pub fn build_session_entries(app: &AppModel) -> Vec<SessionEntry> {
    let live_meta = app.core.session.meta.as_ref();
    let current_id = live_meta.map(|m| &m.id);
    let mut entries: Vec<SessionEntry> = app
        .core
        .sessions
        .iter()
        .map(|meta| {
            let effective = resolve_live_session_meta(meta, live_meta);
            let is_current = current_id == Some(&effective.id);
            let mut entry = SessionEntry::new(effective.clone())
                .status(app.session_status(&effective.id))
                .current(is_current);
            if is_current {
                entry = entry.usage(&app.core.session.rail.usage);
            }
            entry
        })
        .collect();

    // Ensure the currently attached session always appears even before `ListSessions` arrives.
    if let Some(meta) = &app.core.session.meta
        && !entries.iter().any(|e| e.meta.id == meta.id)
    {
        let entry = SessionEntry::new(meta.clone())
            .status(app.session_status(&meta.id))
            .current(true)
            .usage(&app.core.session.rail.usage);
        entries.insert(0, entry);
    }

    entries
}

/// Applies the persisted spoiler state onto session list entries.
pub fn apply_session_spoilers(entries: &mut [SessionEntry], spoilers: &SessionSpoilers) {
    for entry in entries {
        entry.spoilered = spoilers.is_spoilered(&entry.meta.id);
    }
}

/// Applies the persisted spoiler state onto the empty-session view's recent sessions list.
pub fn apply_empty_session_spoilers(input: &mut EmptySessionInput, spoilers: &SessionSpoilers) {
    for item in &mut input.recent_sessions {
        item.spoilered = spoilers.is_spoilered(&item.id);
    }
}

/// Replaces titles of spoilered sessions inside the command palette item list.
pub fn mask_spoilered_palette_items(items: &mut [PaletteItem], spoilers: &SessionSpoilers) {
    for item in items {
        if let Some(raw_id) = item.id.strip_prefix("session:")
            && spoilers.is_spoilered(&SessionId::new(raw_id))
        {
            item.title = SharedString::from(t!("shell-spoiler-hidden-title"));
        }
    }
}

/// The brand icon of every provider the picker may list: a catalog route's
/// provider or a login entry, by id and, for custom entries, the host of their
/// configured `base_url`.
pub(super) fn provider_icons(app: &AppModel) -> std::collections::HashMap<String, &'static str> {
    let ids = app
        .core
        .models
        .iter()
        .map(|m| m.route.provider.as_str())
        .chain(app.core.auth_providers.iter().map(|p| p.id.as_str()));
    ids.filter_map(|id| {
        let base_url = app
            .core
            .config
            .providers
            .get(id)
            .map(|p| p.base_url.as_str());
        pled_harness_types::brand::icon_key(id, base_url).map(|key| (id.to_owned(), key))
    })
    .collect()
}

/// Builds the [`ModelPickerInput`] snapshot from `app`.
pub fn build_model_picker_input(app: &AppModel, initial_query: Option<String>) -> ModelPickerInput {
    build_model_picker_input_with_kind(app, initial_query, None)
}

/// Builds the [`ModelPickerInput`] snapshot from `app` with an optional pre-selected `ModelKind`.
pub fn build_model_picker_input_with_kind(
    app: &AppModel,
    initial_query: Option<String>,
    initial_kind: Option<pled_harness_types::ModelKind>,
) -> ModelPickerInput {
    ModelPickerInput {
        models: app.core.models.clone(),
        flags: app.core.model_flags.clone(),
        recent_models: app.core.recent_models.clone(),
        auth_providers: app.core.auth_providers.clone(),
        provider_icons: provider_icons(app),
        transport_rate_limits: app.core.transport_rate_limits.clone(),
        benchmarks: std::collections::HashMap::new(),
        current_model: app.core.picker_model(),
        current_fusion: app.core.fusion_pick().cloned(),
        current_effort: app.core.effort(),
        context_tokens: app.core.session.rail.usage.context_tokens,
        initial_query,
        initial_scope: None,
        initial_kind,
        view: if app.is_beginner_mode() {
            crate::overlays::models::ModelPickerView::Simple
        } else {
            app.picker_view
        },
        zdr_only: app.core.config.privacy.zdr_only || app.core.zdr_active(),
        strict_zdr: app.core.config.privacy.zdr_only,
        list_health: app.core.lists.models.clone(),
    }
}

/// The picker lists of settings whose values are only known at runtime (the languages,
/// STT models, and OS audio input devices).
fn dynamic_select_options(app: &AppModel) -> BTreeMap<String, Vec<crate::views::SelectOptionItem>> {
    let mut map: BTreeMap<String, Vec<crate::views::SelectOptionItem>> = ["ui.language"]
        .into_iter()
        .filter_map(|key| {
            let choices = pled_harness_app::settings_catalog::dynamic_choices(key)?;
            let items = choices
                .into_iter()
                .map(|choice| crate::views::SelectOptionItem {
                    value: choice.value.into(),
                    label: choice.label.into(),
                })
                .collect();
            Some((key.to_owned(), items))
        })
        .chain(
            crate::views::profile_select_options()
                .into_iter()
                .map(|(key, items)| (key.to_owned(), items)),
        )
        .collect();

    let mut non_stt: std::collections::BTreeSet<&str> = [
        "devin",
        "anthropic",
        "openai",
        "opencode",
        "opencode-go",
        "opencode-zen",
    ]
    .into_iter()
    .collect();
    for p in &app.core.auth_providers {
        if p.auth_kind == "external_cli" {
            non_stt.insert(p.id.as_str());
        }
    }

    let mut stt_models: Vec<_> = app
        .core
        .models
        .iter()
        .filter(|m| m.is_stt_capable() && !non_stt.contains(m.route.provider.as_str()))
        .collect();
    stt_models.sort_by_key(|m| m.kind != pled_harness_types::ModelKind::Stt);
    let mut voice_items = Vec::new();
    let mut seen_routes = std::collections::BTreeSet::new();
    for m in stt_models {
        let route = m.route.to_string();
        if seen_routes.insert(route.clone()) {
            voice_items.push(crate::views::SelectOptionItem {
                value: route.clone().into(),
                label: format!("{} ({route})", m.display_name).into(),
            });
        }
    }
    for (provider_id, pcfg) in &app.core.config.providers {
        if !pcfg.effective_dialect().supports_stt() || non_stt.contains(provider_id.as_str()) {
            continue;
        }
        for model in &pcfg.models {
            if model.kind == Some(pled_harness_types::ModelKind::Stt) || model.audio == Some(true) {
                let route = format!("{provider_id}/{}", model.id);
                if seen_routes.insert(route.clone()) {
                    voice_items.push(crate::views::SelectOptionItem {
                        value: route.clone().into(),
                        label: route.into(),
                    });
                }
            }
        }
    }
    if !voice_items.is_empty() {
        let mut items = Vec::with_capacity(voice_items.len() + 1);
        items.push(crate::views::SelectOptionItem {
            value: SharedString::new_static(""),
            label: t!("settings-voice-model-auto").into(),
        });
        items.extend(voice_items);
        map.insert("voice.model".to_owned(), items);
    }

    let devices = crate::voice::list_input_devices();
    if !devices.is_empty() {
        let mut items = Vec::with_capacity(devices.len() + 1);
        items.push(crate::views::SelectOptionItem {
            value: SharedString::new_static(""),
            label: t!("settings-voice-device-default").into(),
        });
        for d in devices {
            items.push(crate::views::SelectOptionItem {
                value: d.id.into(),
                label: d.name.into(),
            });
        }
        map.insert("voice.device".to_owned(), items);
    }

    map
}

/// Builds the [`SettingsInput`] snapshot from `app`.
pub fn build_settings_input(app: &AppModel, initial_tab: SettingsTab) -> SettingsInput {
    let connected = matches!(app.core.connection, Connection::Connected);
    let version = app
        .daemon_info
        .version
        .clone()
        .unwrap_or_else(|| t!("overlay-shell-daemon-not-connected"));
    let mem = app
        .daemon_info
        .runtime_stats
        .as_ref()
        .map(|s| {
            t!(
                "overlay-shell-daemon-memory-summary",
                count = s.core.sessions_resident,
                bytes = pled_harness_types::format_bytes(s.core.transcript_bytes as usize),
            )
        })
        .unwrap_or_else(|| "—".to_owned());

    // A page a remote window does not show (e.g. `/remote`, the update badge) opens the first one.
    let initial_tab =
        if crate::remote::gate::settings_tab_shown(initial_tab, app.remote().is_some()) {
            initial_tab
        } else {
            SettingsTab::Appearance
        };
    SettingsInput {
        config: app.core.config.clone(),
        config_path_display: SharedString::from(compact_home_path(&app.core.paths.config_file)),
        initial_tab,
        initial_query: None,
        locked: BTreeMap::new(),
        lock_env_overrides: true,
        select_options: dynamic_select_options(app),
        providers: app.core.auth_providers.clone(),
        models: app
            .core
            .models
            .iter()
            .map(|model| model.route.clone())
            .collect(),
        mcp_servers: app.core.mcp_servers.clone(),
        shortcuts: default_shortcuts(),
        daemon: Some(DaemonSectionInfo {
            version: SharedString::from(version),
            protocol_version: Some(pled_harness_types::PROTOCOL_VERSION),
            socket_path: SharedString::from(compact_home_path(&app.daemon_info.socket_path)),
            memory_summary: SharedString::from(mem),
            idle_shutdown: SharedString::from(t!(
                "overlay-shell-daemon-idle-shutdown",
                minutes = app.core.config.daemon.idle_timeout_secs / 60,
            )),
            log_path: SharedString::from(compact_home_path(&app.daemon_info.log_path)),
            connected,
        }),
        extra_rules: Vec::new(),
        permission_rules: app.permission_rules.clone(),
        mcp_auth_in_progress: app.mcp_auth_in_progress.clone(),
        paths: app.core.paths.clone(),
        network_status: app.core.network_status.clone(),
        remote_status: app.core.remote_status.clone(),
        remote_pairing: app.core.remote_pairing.clone(),
        update_status: app.core.update_status.clone(),
        telemetry_status: if app.remote().is_none() {
            app.core.telemetry_status.clone()
        } else {
            None
        },
        disk_usage: app.core.disk_usage.clone(),
        model_picker_view: app.picker_view,
        remote_host: app
            .remote()
            .map(|host| SharedString::from(host.name().to_owned())),
    }
}

/// The effective profile of the session's model under the client's config.
pub(crate) fn current_profile(app: &AppModel) -> pled_harness_types::ModelProfile {
    let tier = app
        .core
        .model()
        .map_or(pled_harness_types::ModelTier::Standard, |route| {
            crate::views::route_tier(&app.core.models, route)
        });
    app.core.config.model_profile(tier)
}

/// Builds a [`ContextSnapshot`]: real usage totals, plus the daemon's per-item breakdown when
/// it has answered. `kept` holds the item ids the user protected from pruning.
pub fn build_context_snapshot(
    app: &AppModel,
    kept: &std::collections::HashSet<String>,
) -> ContextSnapshot {
    let model_label = app
        .core
        .model()
        .map(|m| crate::format::format_composer_model_label(Some(m), &app.core.models))
        .unwrap_or_else(|| t!("overlay-shell-context-no-model"));
    let usage = super::usage_meters::meter_usage(app);
    let base = ContextSnapshot::from_usage(
        t!("overlay-shell-context-main-agent"),
        model_label,
        usage.clone(),
        usage.context_window,
        app.core.config.context.clone(),
        current_profile(app).compact_ceiling,
    );
    match &app.core.session.context_breakdown {
        Some(breakdown) => super::context_snapshot::apply_breakdown(base, breakdown, kept),
        None => base,
    }
}

/// Builds the [`EmptySessionInput`] snapshot from `app`.
pub fn build_empty_session_input(app: &AppModel) -> EmptySessionInput {
    let now = now_ms();
    let cwd = app.core.cwd();
    let current_id = app.core.session.meta.as_ref().map(|m| &m.id);
    let recent = RecentSessionItem::from_metas(&app.core.sessions, &cwd, current_id, now, 4);
    let mut input = match &app.core.session.meta {
        Some(meta) => EmptySessionInput::from_meta(meta, Vec::new(), recent),
        None => EmptySessionInput {
            cwd,
            recent_sessions: recent,
            ..Default::default()
        },
    };
    input.beginner_mode = app.is_beginner_mode();
    input
}

/// Builds the [`FirstRunInput`] snapshot from `app`.
pub fn build_first_run_input(app: &AppModel) -> FirstRunInput {
    build_first_run_input_with_free(app, false)
}

/// Builds the [`FirstRunInput`] snapshot from `app`, preserving one-click free-provider selection.
pub fn build_first_run_input_with_free(app: &AppModel, use_free_provider: bool) -> FirstRunInput {
    let cwd = app.core.cwd();
    let is_git = cwd.join(".git").exists();
    let mut folder = FirstRunFolderOption::new(cwd.clone(), is_git);
    if let Some(branch) = app
        .core
        .session
        .meta
        .as_ref()
        .and_then(|m| m.git_branch.as_deref())
    {
        folder = folder.branch(branch.to_owned());
    }
    let mut input =
        FirstRunInput::from_auth_providers(&app.core.auth_providers, vec![folder], Vec::new());
    if input.selected_provider.is_none() && use_free_provider {
        input.selected_provider = Some(FirstRunSelectedProvider {
            id: FREE_PROVIDER_ID.to_owned(),
            name: FREE_PROVIDER_NAME.into(),
            available_models: None,
        });
    }
    if let Some(selected) = input.selected_provider.as_mut() {
        let count = count_first_run_chat_models(&app.core.models, &selected.id);
        if count > 0 {
            selected.available_models = Some(count);
        }
    }
    input.selected_folder = Some(cwd);
    input.remote = app.remote().is_some();
    if !input.remote {
        input.config_notice =
            pled_harness_app::state::config_check_notice(&app.core.config_notice_shown);
        input.telemetry_status = app.core.telemetry_status.clone();
    }
    input.telemetry_enabled = input
        .telemetry_status
        .as_deref()
        .map_or(app.core.config.telemetry.enabled, |status| status.enabled);
    input.heartbeat_enabled = app.core.config.telemetry.heartbeat;
    input.beginner_mode = app.is_beginner_mode();
    input
}

/// Builds [`AgentPeekData`] for subagent `agent_id` using `app`'s rail + peek transcript cache.
pub fn build_agent_peek_data(app: &AppModel, agent_id: &AgentId) -> Option<AgentPeekData> {
    let info = app
        .core
        .session
        .rail
        .agents
        .iter()
        .find(|a| &a.id == agent_id)?
        .clone();
    let task = info
        .activity
        .clone()
        .or_else(|| info.summary.clone())
        .unwrap_or_else(|| info.name.clone());
    let items = if app.peek_cache.agent() == Some(agent_id) {
        app.peek_cache.items().to_vec()
    } else {
        Vec::new()
    };
    Some(
        AgentPeekData::new(info, task)
            .now_ms(now_ms())
            .transcript(items)
            .turn_active(app.core.session.turn_active),
    )
}

/// Renders the left slide-over sidebar drawer above a dismissible scrim.
pub fn render_drawer_layer(
    content: AnyElement,
    on_dismiss: super::UiCallback,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    deferred(
        div()
            .id("shell-drawer-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.scrim)
            .flex()
            .flex_row()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                on_dismiss(window, cx);
            })
            .child(
                div()
                    .h_full()
                    .occlude()
                    .shadow(vec![theme.shadow_modal.clone()])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(content),
            ),
    )
    .with_priority(2)
    .into_any_element()
}
