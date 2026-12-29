//! Full-screen `SettingsView` with cross-tab ranked search, registry-driven controls,
//! `Popover` select lists, `InlineInput` validation, per-item reset, and custom sections.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Render,
    ScrollHandle, Subscription, Task, Window, div, point, px,
};
use pled_harness_config::registry::{self, SettingEntry, SettingKind, SettingsTab};
use pled_harness_config::toml;
use pled_harness_types::Config;

use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;

use super::provider_proxy::ProxyEditorState;
use super::settings_cli::CliPageState;
use super::settings_disk::DiskPageState;
use super::settings_logic::{
    SelectOptionItem, SettingsAction, SettingsEvent, SettingsInput, TextCommitResult,
    prepare_text_commit, resolve_setting_lock,
};
use super::settings_memory::MemorySettingsView;
use super::settings_network::NetworkPageState;
use super::settings_privacy::PrivacyPageState;
use super::settings_provider_auth::ProviderAuthInputs;
use super::settings_provider_overrides::ProviderOverridesState;
use super::settings_remote::RemotePageState;
use super::settings_render::{render_header, render_main_pane, render_nav};
use super::settings_row::render_select_popover;
use super::settings_search::{
    RankedSettingHit, RankedSettingsSearch, SettingsFocusTarget, rank_settings_search_with_input,
};
use super::settings_sections::RulesDraftState;
use super::settings_share_setup::ShareSetupState;
use super::settings_update::UpdatePageState;

/// Key context pushed on the root of [`SettingsView`].
pub const SETTINGS_VIEW_KEY_CONTEXT: &str = "SettingsView";

struct TextInputSlot {
    entity: Entity<InlineInput>,
    synced_raw: String,
    _blur_sub: Subscription,
}

/// Full-screen settings view built from the `pled-harness-config` registry and layout.
pub struct SettingsView {
    pub(super) input: SettingsInput,
    pub(super) config: Config,
    pub(super) active_tab: SettingsTab,
    pub(super) query: String,
    pub(super) search_results: RankedSettingsSearch,
    pub(super) search_input: Entity<InlineInput>,
    search_generation: u64,
    inputs: HashMap<&'static str, TextInputSlot>,
    pub(super) row_errors: HashMap<&'static str, String>,
    pub(super) provider_auth: ProviderAuthInputs,
    pub(super) provider_overrides: ProviderOverridesState,
    pub(super) share_setup: ShareSetupState,
    pub(super) network: NetworkPageState,
    pub(super) remote: RemotePageState,
    pub(super) update: UpdatePageState,
    pub(super) privacy: PrivacyPageState,
    pub(super) disk: DiskPageState,
    pub(super) cli: CliPageState,
    pub(super) rules_draft: RulesDraftState,
    pub(super) memory_view: Entity<MemorySettingsView>,
    pub(super) memory_nav_active: bool,
    /// Themes listed in the Appearance picker; empty while another tab is showing.
    pub(super) themes: Vec<crate::theme::ThemeListing>,
    /// The armed one-shot timer of a theme row's hover preview; dropping it cancels it.
    pub(super) theme_dwell: Option<Task<()>>,
    pub(super) proxy_editor: ProxyEditorState,
    /// Vendor groups in Settings › Providers whose open/closed state the user flipped.
    pub(super) provider_groups_toggled: HashSet<String>,
    pub(super) copied_cli_provider: Option<String>,
    pub(super) open_select_key: Option<&'static str>,
    /// The tier whose profile editor is open under the Model tab's cards.
    pub(super) editing_profile: Option<pled_harness_types::ModelTier>,
    pub(super) highlighted_target: Option<SettingsFocusTarget>,
    pub(super) pending_scroll_target: Option<SettingsFocusTarget>,
    pub(super) select_bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    pub(super) nav_scroll: ScrollHandle,
    pub(super) main_scroll: ScrollHandle,
    pub(super) theme_scroll: ScrollHandle,
    select_pop_scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SettingsView {
    /// Creates a new [`SettingsView`] from `input` and focuses the search bar.
    pub fn new(input: SettingsInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let initial_tab = input.initial_tab;
        let initial_query = input.initial_query.clone().unwrap_or_default();
        let config = input.config.clone();
        let themes = if initial_tab == SettingsTab::Appearance {
            crate::theme::ThemeDir::for_paths(&input.paths).list()
        } else {
            Vec::new()
        };

        let weak_change = cx.weak_entity();
        let weak_cancel = weak_change.clone();
        let search_input = cx.new(|cx| {
            let mut field =
                InlineInput::localized(pled_harness_i18n::key!("settings-search-placeholder"), cx)
                    .on_change(move |text, _window, cx| {
                        if let Some(view) = weak_change.upgrade() {
                            view.update(cx, |this, cx| this.apply_query(text, cx));
                        }
                    })
                    .on_cancel(move |window, cx| {
                        if let Some(view) = weak_cancel.upgrade() {
                            view.update(cx, |this, cx| {
                                let _ = this.handle_escape(window, cx);
                            });
                        }
                    });
            if !initial_query.is_empty() {
                field.set_text(&initial_query, window, cx);
            }
            field
        });

        search_input.focus_handle(cx).focus(window, cx);

        let search_results = rank_settings_search_with_input(&input, &initial_query);
        let default_memory_scope = config.memory.default_scope;
        let memory_view = cx.new(|cx| MemorySettingsView::new(default_memory_scope, window, cx));
        let mut remote = RemotePageState::default();
        remote.sync(input.remote_pairing.as_deref());
        Self {
            input,
            config,
            active_tab: initial_tab,
            query: initial_query,
            search_results,
            search_input,
            search_generation: pled_harness_i18n::generation(),
            inputs: HashMap::new(),
            row_errors: HashMap::new(),
            provider_auth: ProviderAuthInputs::default(),
            provider_overrides: ProviderOverridesState::default(),
            share_setup: ShareSetupState::default(),
            network: NetworkPageState::default(),
            remote,
            update: UpdatePageState::default(),
            privacy: PrivacyPageState::default(),
            disk: DiskPageState::default(),
            cli: CliPageState::default(),
            rules_draft: RulesDraftState::default(),
            memory_view,
            memory_nav_active: false,
            themes,
            theme_dwell: None,
            proxy_editor: ProxyEditorState::default(),
            provider_groups_toggled: HashSet::new(),
            copied_cli_provider: None,
            open_select_key: None,
            editing_profile: None,
            highlighted_target: None,
            pending_scroll_target: None,
            select_bounds: Rc::new(RefCell::new(HashMap::new())),
            nav_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            theme_scroll: ScrollHandle::new(),
            select_pop_scroll: ScrollHandle::new(),
            focus_handle,
        }
    }

    /// Replaces the entire input snapshot (config, providers, MCP, daemon, locks, rules).
    pub fn set_input(&mut self, input: SettingsInput, window: &Window, cx: &mut Context<Self>) {
        self.config = input.config.clone();
        self.remote.sync(input.remote_pairing.as_deref());
        self.disk.on_input(
            self.input.disk_usage.as_deref(),
            input.disk_usage.as_deref(),
        );
        self.input = input;
        let default_scope = self.config.memory.default_scope;
        self.memory_view
            .update(cx, |m, cx| m.set_default_scope(default_scope, cx));
        if self.config.ui.beginner_mode
            && !super::beginner_gate::settings_tab_shown(self.active_tab, true)
        {
            self.active_tab = SettingsTab::Appearance;
        }
        self.advance_pairing(cx);
        if self.is_searching() {
            self.search_results = rank_settings_search_with_input(&self.input, &self.query);
        }
        self.sync_cached_inputs(window, cx);
        cx.notify();
    }

    /// Updates the displayed `Config` after external persistence or hot reload.
    pub fn set_config(&mut self, config: Config, window: &Window, cx: &mut Context<Self>) {
        self.config = config.clone();
        self.input.config = config;
        let default_scope = self.config.memory.default_scope;
        self.memory_view
            .update(cx, |m, cx| m.set_default_scope(default_scope, cx));
        if self.is_searching() {
            self.search_results = rank_settings_search_with_input(&self.input, &self.query);
        }
        self.sync_cached_inputs(window, cx);
        cx.notify();
    }

    /// Returns the embedded [`MemorySettingsView`] entity hosted under the Memory nav section.
    pub fn memory_view(&self) -> &Entity<MemorySettingsView> {
        &self.memory_view
    }

    /// Activates the Memory nav section, clears any search query, and refreshes memories.
    pub fn open_memory_section(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.memory_nav_active = true;
        self.open_select_key = None;
        self.close_provider_auth_form(window, cx);
        self.close_proxy_editor(cx);
        if self.share_setup.open {
            self.close_share_setup(window, cx);
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search_results = RankedSettingsSearch::default();
            self.search_input
                .update(cx, |input, cx| input.clear(window, cx));
        }
        self.main_scroll.set_offset(point(px(0.0), px(0.0)));
        self.memory_view.update(cx, |m, cx| m.emit_refresh(cx));
        cx.notify();
    }

    /// Currently active settings tab when not searching.
    pub fn active_tab(&self) -> SettingsTab {
        self.active_tab
    }

    /// Current search query string.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns `true` when cross-tab search results are displayed.
    pub fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Returns the ranked cross-tab matches for the active query.
    pub fn search_hits(&self) -> &[RankedSettingHit] {
        &self.search_results.hits
    }

    /// Restores keyboard focus to the Settings view root after closing a sub-form.
    pub(super) fn restore_focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Unified Escape handling shared by `SettingsView::handle_key_down` and `search_input.on_cancel`.
    /// Closes the innermost open sub-form/popover before clearing search or closing Settings.
    pub(super) fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.share_setup.open {
            self.close_share_setup(window, cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.provider_auth.state.is_open() {
            self.close_provider_auth_form(window, cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.proxy_editor.open.is_some() {
            self.close_proxy_editor(cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.provider_overrides.open.is_some() {
            if !self.provider_overrides.is_submitting() {
                self.provider_overrides.close();
                self.restore_focus(window, cx);
                cx.notify();
            }
            return true;
        }
        if self.close_custom_dns_form(cx) {
            self.restore_focus(window, cx);
            return true;
        }
        if self.remote.rename.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
            return true;
        }
        if self.rules_draft.open {
            self.rules_draft.close_form(window, cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.editing_profile.is_some() {
            self.close_profile_editor(cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.open_select_key.is_some() {
            self.close_select_popover(cx);
            self.restore_focus(window, cx);
            return true;
        }
        if self.is_searching() {
            self.clear_search(window, cx);
            return true;
        }
        self.emit_action(SettingsAction::Close, cx);
        true
    }

    /// Focuses the header search field.
    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        self.search_input.focus_handle(cx).focus(window, cx);
    }

    /// Switches to `tab`, clearing any active search query and scrolling to top.
    pub fn select_tab(&mut self, tab: SettingsTab, window: &Window, cx: &mut Context<Self>) {
        let changed_tab = self.active_tab != tab || self.memory_nav_active;
        let had_query = !self.query.is_empty();
        let previous_tab = self.active_tab;
        self.active_tab = tab;
        self.memory_nav_active = false;
        self.track_theme_page(previous_tab, cx);
        self.open_select_key = None;
        self.close_provider_auth_form(window, cx);
        self.close_proxy_editor(cx);
        if self.share_setup.open {
            self.close_share_setup(window, cx);
        }
        if !self.provider_overrides.is_submitting() {
            self.provider_overrides.close();
        }
        if tab == SettingsTab::Network {
            self.request_network_status_once(cx);
        }
        if tab == SettingsTab::Remote {
            self.request_remote_status_once(cx);
        }
        if tab == SettingsTab::Updates {
            self.request_update_status_once(cx);
        }
        if tab == SettingsTab::Privacy {
            self.request_telemetry_status_once(cx);
        }
        if tab == SettingsTab::Disk {
            self.request_disk_once(cx);
        }
        if tab == SettingsTab::Shell {
            self.request_cli_status_once(cx);
        }
        self.highlighted_target = None;
        self.pending_scroll_target = None;
        if had_query {
            self.query.clear();
            self.search_results = RankedSettingsSearch::default();
            self.search_input
                .update(cx, |input, cx| input.clear(window, cx));
        }
        if changed_tab || had_query {
            self.main_scroll.set_offset(point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    /// Updates the cross-tab search query programmatically.
    pub fn set_query(&mut self, query: impl Into<String>, window: &Window, cx: &mut Context<Self>) {
        let query = query.into();
        self.search_input
            .update(cx, |input, cx| input.set_text(&query, window, cx));
        self.apply_query(&query, cx);
    }

    /// Highlights and schedules scrolling to a specific dotted registry key on the active tab.
    pub fn jump_to_key(&mut self, dotted_key: &'static str, cx: &mut Context<Self>) {
        let target = SettingsFocusTarget::Static(dotted_key);
        self.highlighted_target = Some(target.clone());
        self.pending_scroll_target = Some(target);
        cx.notify();
    }

    /// Clears the active search query and returns to the active tab.
    pub fn clear_search(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.set_query("", window, cx);
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.open_select_key = None;
            self.highlighted_target = None;
            self.pending_scroll_target = None;
            self.search_results = rank_settings_search_with_input(&self.input, &self.query);
            self.main_scroll.set_offset(point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    fn sync_cached_inputs(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (&key, slot) in &mut self.inputs {
            let next_raw = registry::read_value(&self.config, key).unwrap_or_default();
            sync_slot_text(slot, &next_raw, window, cx);
        }
    }

    pub(super) fn ensure_text_input(
        &mut self,
        entry: &'static SettingEntry,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let key = entry.dotted_key;
        if let Some(slot) = self.inputs.get_mut(key) {
            sync_slot_text(slot, raw, window, cx);
            return slot.entity.clone();
        }

        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();

        let entity = cx.new(|cx| {
            let input = if entry.default_value.is_empty() {
                InlineInput::localized(pled_harness_i18n::key!("settings-unset"), cx)
            } else {
                InlineInput::new(entry.default_value, cx)
            };
            let mut input = input
                .on_change(move |_text, _window, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            this.row_errors.remove(key);
                            cx.notify();
                        });
                    }
                })
                .on_submit(move |_text, window, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.commit_text_input(key, window, cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| this.cancel_text_input(key, window, cx));
                    }
                });
            input.set_text(raw, window, cx);
            input
        });

        let input_focus = entity.read(cx).focus_handle(cx);
        let blur_sub = cx.on_blur(&input_focus, window, move |this, window, cx| {
            this.commit_text_input(key, window, cx);
        });

        self.inputs.insert(
            key,
            TextInputSlot {
                entity: entity.clone(),
                synced_raw: raw.to_owned(),
                _blur_sub: blur_sub,
            },
        );
        entity
    }

    pub(super) fn commit_text_input(
        &mut self,
        key: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = registry::find_entry(key) else {
            return;
        };
        let lock = resolve_setting_lock(
            entry,
            &self.config,
            &self.input.locked,
            self.input.lock_env_overrides,
        );
        if lock.is_some() {
            return;
        }
        let Some((candidate, synced)) = self
            .inputs
            .get(key)
            .map(|s| (s.entity.read(cx).text().to_owned(), s.synced_raw.clone()))
        else {
            return;
        };

        if candidate == synced {
            self.row_errors.remove(key);
            return;
        }

        match prepare_text_commit(entry, &candidate) {
            Ok(TextCommitResult::Reset) => {
                self.reset_setting(key, window, cx);
            }
            Ok(TextCommitResult::Value(value)) => {
                self.row_errors.remove(key);
                self.commit_value(key, value, cx);
                let next_raw = registry::read_value(&self.config, key).unwrap_or_default();
                if let Some(slot) = self.inputs.get_mut(key) {
                    sync_slot_text(slot, &next_raw, window, cx);
                }
            }
            Err(err) => {
                self.row_errors.insert(key, err);
                cx.notify();
            }
        }
    }

    fn cancel_text_input(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.row_errors.remove(key);
        if let Some(slot) = self.inputs.get(key) {
            let raw = slot.synced_raw.clone();
            slot.entity
                .update(cx, |input, cx| input.set_text(&raw, window, cx));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn commit_value(
        &mut self,
        key: &'static str,
        value: toml::Value,
        cx: &mut Context<Self>,
    ) {
        self.row_errors.remove(key);
        registry::apply_to_config(&mut self.config, key, &value);
        if self.config.ui.beginner_mode
            && !super::beginner_gate::settings_tab_shown(self.active_tab, true)
        {
            self.active_tab = SettingsTab::Appearance;
        }
        cx.emit(SettingsEvent::Changed { key, value });
        cx.notify();
    }

    pub(super) fn reset_setting(
        &mut self,
        key: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.row_errors.remove(key);
        self.open_select_key = None;
        registry::reset_in_config(&mut self.config, key);
        // A table key (`profiles.flash`) resets every row under it.
        let prefix = format!("{key}.");
        for (&slot_key, slot) in &mut self.inputs {
            if slot_key == key || slot_key.starts_with(&prefix) {
                let next_raw = registry::read_value(&self.config, slot_key).unwrap_or_default();
                sync_slot_text(slot, &next_raw, window, cx);
            }
        }
        self.row_errors.retain(|row, _| !row.starts_with(&prefix));
        cx.emit(SettingsEvent::Reset { key });
        cx.notify();
    }

    pub(super) fn toggle_select_popover(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if self.open_select_key == Some(key) {
            self.open_select_key = None;
        } else {
            self.open_select_key = Some(key);
            self.select_pop_scroll.set_offset(point(px(0.0), px(0.0)));
        }
        cx.notify();
    }

    pub(super) fn close_select_popover(&mut self, cx: &mut Context<Self>) {
        if self.open_select_key.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn commit_select_option(
        &mut self,
        key: &'static str,
        value: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_select_key = None;
        if let Some(slot) = self.inputs.get_mut(key) {
            sync_slot_text(slot, &value, window, cx);
        }
        self.commit_value(key, toml::Value::String(value), cx);
    }

    pub(super) fn emit_action(&mut self, action: SettingsAction, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Action(action));
    }

    fn select_options_for(&self, key: &'static str) -> Option<Vec<SelectOptionItem>> {
        if let Some(opts) = self.input.select_options.get(key)
            && !opts.is_empty()
        {
            return Some(opts.clone());
        }
        let entry = registry::find_entry(key)?;
        match entry.kind {
            SettingKind::Enum { options } => Some(
                options
                    .iter()
                    .map(|o| SelectOptionItem::from_raw(o))
                    .collect(),
            ),
            SettingKind::Bool
            | SettingKind::Integer { .. }
            | SettingKind::Float { .. }
            | SettingKind::String => None,
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let generation = pled_harness_i18n::generation();
        if self.search_generation != generation {
            self.search_generation = generation;
            self.search_results = rank_settings_search_with_input(&self.input, &self.query);
        }
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let viewport_w = f32::from(crate::frame::size(window, cx).width);
        let narrow = viewport_w < 680.0;
        let nav_width = if viewport_w < 920.0 {
            px(188.0)
        } else {
            px(220.0)
        };
        let grid_cols = if viewport_w >= 960.0 { 2 } else { 1 };

        let header = render_header(self, narrow, &theme, cx);
        let nav = render_nav(self, nav_width, narrow, &theme, cx);
        let main_pane = render_main_pane(self, grid_cols, narrow, window, &theme, cx);

        let select_popover = self.open_select_key.and_then(|key| {
            let anchor = self.select_bounds.borrow().get(key).copied()?;
            let options = self.select_options_for(key)?;
            let raw = registry::read_value(&self.config, key).unwrap_or_default();
            let scroll = self.select_pop_scroll.clone();
            Some(render_select_popover(
                key, anchor, options, raw, scroll, &theme, cx,
            ))
        });

        let body = div()
            .flex()
            .when(narrow, |d| d.flex_col())
            .when(!narrow, |d| d.flex_row())
            .flex_1()
            .min_w_0()
            .min_h(px(0.0))
            .child(nav)
            .child(main_pane);

        div()
            .id(("settings-view", entity_id))
            .key_context(SETTINGS_VIEW_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(header)
            .child(body)
            .children(select_popover)
    }
}

fn sync_slot_text(slot: &mut TextInputSlot, next_raw: &str, window: &Window, cx: &mut App) {
    if slot.synced_raw != next_raw {
        slot.synced_raw = next_raw.to_owned();
        slot.entity
            .update(cx, |input, cx| input.set_text(next_raw, window, cx));
    }
}
