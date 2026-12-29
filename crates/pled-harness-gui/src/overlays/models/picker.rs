//! GPUI modal entity for the model picker overlay (`ModelPicker`).

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollHandle,
    ScrollStrategy, UniformListScrollHandle, Window,
};
use pled_harness_app::cache::ListHealth;
use pled_harness_app::model_catalog::Flags;
use pled_harness_app::state::FusionSelectors;
use pled_harness_types::{
    Effort, FusionPick, ModelInfo, ModelKind, ModelRoute, ProviderAuthInfo, RateWindowInfo,
};

use crate::prompts::InlineInput;

use super::format::clamp_effort_for_model;
use super::kind_sections::{ListItem, item_index_of_row, list_items};
use super::logic::{
    CatalogSnapshot, FilteredModelRow, build_catalog_snapshot, resolve_selection, scope_is_listed,
};
use super::simple_logic::{SimpleItem, SimpleKey, position_of};
use super::types::{
    ModelBenchmarks, ModelFilter, ModelPickerEvent, ModelPickerInput, ModelPickerView, ModelScope,
    ModelSort, ModelUseFor,
};

/// Key context assigned to [`ModelPicker`] for keymap scoping.
pub const MODEL_PICKER_KEY_CONTEXT: &str = "ModelPicker";

/// Modal model picker overlay. Simple view: search and one grouped list of chat models.
/// Advanced view: scopes, fuzzy search, filter pills, sorting, virtualized `uniform_list`,
/// Artificial Analysis benchmarks, effort slider, and target role selection.
pub struct ModelPicker {
    pub(super) input: ModelPickerInput,
    pub(super) focus_handle: FocusHandle,
    pub(super) search_input: Entity<InlineInput>,
    pub(super) query: String,
    pub(super) list_scroll: UniformListScrollHandle,
    pub(super) detail_scroll: ScrollHandle,
    pub(super) scopes_scroll: ScrollHandle,
    pub(super) chip_strip_scroll: ScrollHandle,
    pub(super) narrow_scopes_scroll: ScrollHandle,
    pub(super) simple_providers_scroll: ScrollHandle,
    pub(super) sort_bar_scroll: ScrollHandle,
    /// When the viewport is narrower than `SINGLE_PANE_BELOW_W_PX`, toggles list vs detail.
    pub(super) detail_open_narrow: bool,
    /// The route the detail pane was last drawn for: another model's pane starts at its top.
    pub(super) detail_for: Option<ModelRoute>,
    pub(super) scope: ModelScope,
    pub(super) filters: HashSet<ModelFilter>,
    pub(super) kind_filter: Option<ModelKind>,
    pub(super) sort: ModelSort,
    pub(super) selected_route: Option<ModelRoute>,
    pub(super) desired_effort: Effort,
    pub(super) use_for: ModelUseFor,
    pub(super) snapshot: CatalogSnapshot,
    pub(super) view: ModelPickerView,
    /// Advanced list lines (rows and kind section headers).
    pub(super) list_items: Vec<ListItem>,
    /// Simple list lines and the state they are laid out from.
    pub(super) simple_items: Vec<SimpleItem>,
    pub(super) simple_expanded: HashSet<String>,
    pub(super) simple_provider_filter: Option<String>,
    pub(super) simple_cursor: Option<SimpleKey>,
    /// The Fusion row's Lead and Sidekick selectors; only shown on that row.
    pub(super) fusion: FusionSelectors,
}

impl EventEmitter<ModelPickerEvent> for ModelPicker {}

impl Focusable for ModelPicker {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModelPicker {
    /// Creates a model picker entity from `input` and focuses the search input.
    pub fn new(input: ModelPickerInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let initial_query = input.initial_query.clone().unwrap_or_default();
        let search_input = Self::build_search_input(input.initial_query.as_deref(), window, cx);

        let scope = input.initial_scope.clone().unwrap_or_default();
        // Chat is the starting tab: image, speech and embedding models do not mix in.
        let kind_filter = input.initial_kind.or(Some(ModelKind::Chat));
        let view = input.view;
        let sort = if input.benchmarks.values().any(|b| b.coding_index.is_some()) {
            ModelSort::Coding
        } else {
            ModelSort::Provider
        };
        let desired_effort = input.current_effort;
        let fusion = FusionSelectors::new(&input.models, input.current_fusion.as_ref());
        let selected_route = input.current_model.clone();

        search_input.focus_handle(cx).focus(window, cx);

        let mut picker = Self {
            input,
            focus_handle,
            search_input,
            query: initial_query,
            list_scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            scopes_scroll: ScrollHandle::new(),
            chip_strip_scroll: ScrollHandle::new(),
            narrow_scopes_scroll: ScrollHandle::new(),
            simple_providers_scroll: ScrollHandle::new(),
            sort_bar_scroll: ScrollHandle::new(),
            detail_open_narrow: false,
            detail_for: None,
            scope,
            filters: HashSet::new(),
            kind_filter,
            sort,
            selected_route,
            desired_effort,
            use_for: ModelUseFor::Session,
            snapshot: CatalogSnapshot::default(),
            view,
            list_items: Vec::new(),
            simple_items: Vec::new(),
            simple_expanded: HashSet::new(),
            simple_provider_filter: None,
            simple_cursor: None,
            fusion,
        };
        picker.rebuild_snapshot();
        picker.reveal_session_model();
        picker.scroll_to_selected();
        picker
    }

    fn build_search_input(
        initial_query: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let weak_change = cx.weak_entity();
        let weak_submit = cx.weak_entity();
        let weak_cancel = cx.weak_entity();

        cx.new(|cx| {
            let mut field = InlineInput::localized(
                pled_harness_i18n::key!("overlay-models-search-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| this.on_query_changed(text, cx));
                }
            })
            .on_submit(move |_text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| this.activate(window, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.close(window, cx));
                }
            });
            if let Some(initial) = initial_query
                && !initial.is_empty()
            {
                field.set_text(initial, window, cx);
            }
            field
        })
    }

    /// Focuses the picker's search field.
    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        self.search_input.focus_handle(cx).focus(window, cx);
    }

    /// Returns the currently highlighted model row, if any.
    pub fn selected_row(&self) -> Option<&FilteredModelRow> {
        let route = self.selected_route.as_ref()?;
        self.snapshot.rows.iter().find(|r| &r.model.route == route)
    }

    /// Returns the selected effort clamped to the highlighted model's supported levels.
    pub fn selected_effort(&self) -> Option<Effort> {
        clamp_effort_for_model(&self.selected_row()?.model, self.desired_effort)
    }

    /// Returns the currently chosen target slot (`Session`, `Subagents`, `Compaction`, `Voice`,
    /// `Image`, or `Video`).
    pub fn use_for(&self) -> ModelUseFor {
        self.use_for
    }

    /// Returns the current search query string.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Replaces the model list and refreshes filtered rows while preserving selection.
    pub fn set_models(&mut self, models: Vec<ModelInfo>, cx: &mut Context<Self>) {
        self.input.models = models;
        self.refresh_fusion();
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Refreshes live privacy restrictions without resetting the user's filters.
    pub fn set_zdr_policy(&mut self, zdr_only: bool, strict: bool, cx: &mut Context<Self>) {
        if self.input.zdr_only != zdr_only || self.input.strict_zdr != strict {
            self.input.zdr_only = zdr_only;
            self.input.strict_zdr = strict;
            self.rebuild_snapshot();
            cx.notify();
        }
    }

    /// Replaces the catalog request's health: loading, failed or answered.
    pub fn set_list_health(&mut self, health: ListHealth, cx: &mut Context<Self>) {
        if self.input.list_health != health {
            self.input.list_health = health;
            cx.notify();
        }
    }

    /// Replaces model flags (`favorite`, `zdr_capable`) and refreshes the list.
    pub fn set_flags(&mut self, flags: Flags, cx: &mut Context<Self>) {
        self.input.flags = flags;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Replaces provider auth status records and refreshes the sidebar and list.
    pub fn set_auth_providers(
        &mut self,
        auth_providers: Vec<ProviderAuthInfo>,
        cx: &mut Context<Self>,
    ) {
        self.input.auth_providers = auth_providers;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Replaces the brand icon of every provider the picker may list.
    pub fn set_provider_icons(
        &mut self,
        provider_icons: HashMap<String, &'static str>,
        cx: &mut Context<Self>,
    ) {
        if self.input.provider_icons != provider_icons {
            self.input.provider_icons = provider_icons;
            self.rebuild_snapshot();
            cx.notify();
        }
    }

    /// Replaces cached loop-transport rate-limit windows per provider.
    pub fn set_transport_rate_limits(
        &mut self,
        transport_rate_limits: BTreeMap<String, Vec<RateWindowInfo>>,
        cx: &mut Context<Self>,
    ) {
        self.input.transport_rate_limits = transport_rate_limits;
        cx.notify();
    }

    /// Replaces optional benchmark metrics keyed by model id.
    pub fn set_benchmarks(
        &mut self,
        benchmarks: HashMap<String, ModelBenchmarks>,
        cx: &mut Context<Self>,
    ) {
        self.input.benchmarks = benchmarks;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Replaces the recent routes list.
    pub fn set_recent_models(&mut self, recent_models: Vec<String>, cx: &mut Context<Self>) {
        self.input.recent_models = recent_models;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Updates the session's active route and effort.
    pub fn set_current_model(
        &mut self,
        route: Option<ModelRoute>,
        effort: Effort,
        cx: &mut Context<Self>,
    ) {
        self.input.current_model = route;
        self.input.current_effort = effort;
        self.desired_effort = effort;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Updates the session's Fusion pair and puts the selectors on it.
    pub fn set_current_fusion(&mut self, fusion: Option<FusionPick>, cx: &mut Context<Self>) {
        if self.input.current_fusion != fusion {
            self.input.current_fusion = fusion;
            self.fusion
                .reseed(&self.input.models, self.input.current_fusion.as_ref());
            cx.notify();
        }
    }

    /// Updates the current session token count used by "Fits context" and window bars.
    pub fn set_context_tokens(&mut self, context_tokens: u32, cx: &mut Context<Self>) {
        self.input.context_tokens = context_tokens;
        self.rebuild_snapshot();
        cx.notify();
    }

    /// Programmatically updates the search query.
    pub fn set_query(&mut self, query: impl Into<String>, window: &Window, cx: &mut Context<Self>) {
        let next = query.into();
        self.search_input
            .update(cx, |input, cx| input.set_text(next.clone(), window, cx));
        self.on_query_changed(&next, cx);
    }

    pub(super) fn set_scope(&mut self, scope: ModelScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            self.rebuild_snapshot();
            self.scroll_to_selected();
            cx.notify();
        }
    }

    pub(super) fn toggle_filter(&mut self, filter: ModelFilter, cx: &mut Context<Self>) {
        if !self.filters.remove(&filter) {
            // A model has one tier: the tier pills choose one among them.
            if filter.tier().is_some() {
                self.filters.retain(|other| other.tier().is_none());
            }
            self.filters.insert(filter);
        }
        self.rebuild_snapshot();
        self.scroll_to_selected();
        cx.notify();
    }

    pub(super) fn set_kind(&mut self, kind: Option<ModelKind>, cx: &mut Context<Self>) {
        if self.kind_filter != kind {
            self.kind_filter = kind;
            self.rebuild_snapshot();
            self.scroll_to_selected();
            cx.notify();
        }
    }

    pub(super) fn set_sort(&mut self, sort: ModelSort, cx: &mut Context<Self>) {
        if self.sort != sort {
            self.sort = sort;
            self.rebuild_snapshot();
            self.scroll_to_selected();
            cx.notify();
        }
    }

    pub(super) fn select_route(
        &mut self,
        route: &ModelRoute,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_route.as_ref() != Some(route) {
            self.selected_route = Some(route.clone());
            self.sync_use_for_selected();
            self.scroll_to_selected();
            cx.notify();
        }
    }

    pub(super) fn set_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        self.desired_effort = effort;
        cx.notify();
    }

    pub(super) fn set_use_for(&mut self, use_for: ModelUseFor, cx: &mut Context<Self>) {
        if self.use_for != use_for {
            self.use_for = use_for;
            cx.notify();
        }
    }

    pub(super) fn toggle_favourite_route(
        &mut self,
        route: &ModelRoute,
        favorite: bool,
        cx: &mut Context<Self>,
    ) {
        self.input
            .flags
            .entry(route.to_string())
            .or_default()
            .favorite = favorite;
        self.rebuild_snapshot();
        cx.emit(ModelPickerEvent::ToggleFavourite {
            route: route.clone(),
            favorite,
        });
        cx.notify();
    }

    pub(super) fn sync_use_for_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let allowed = ModelUseFor::for_model(&row.model);
        if !allowed.contains(&self.use_for) {
            self.use_for = allowed[0];
        }
    }

    pub(super) fn apply_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The Fusion entry applies its two selectors, never `SetModel`.
        if self.apply_fusion(window, cx) {
            return;
        }
        let Some(row) = self.selected_row() else {
            return;
        };
        let route = row.model.route.clone();
        let (use_for, effort) = match row.model.kind {
            ModelKind::Stt => (ModelUseFor::Voice, None),
            ModelKind::Image => (ModelUseFor::Image, None),
            ModelKind::Video => (ModelUseFor::Video, None),
            ModelKind::Chat
            | ModelKind::Tts
            | ModelKind::Embedding
            | ModelKind::Rerank
            | ModelKind::Other => (
                self.use_for,
                clamp_effort_for_model(&row.model, self.desired_effort),
            ),
        };
        cx.emit(ModelPickerEvent::Apply {
            route,
            effort,
            use_for,
        });
    }

    pub(super) fn emit_retry(&mut self, cx: &mut Context<Self>) {
        cx.emit(ModelPickerEvent::Retry);
    }

    pub(super) fn emit_refresh(&mut self, cx: &mut Context<Self>) {
        cx.emit(ModelPickerEvent::Refresh);
    }

    pub(super) fn emit_open_provider_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(ModelPickerEvent::OpenProviderSettings);
    }

    pub(super) fn emit_edit_profiles(&mut self, cx: &mut Context<Self>) {
        cx.emit(ModelPickerEvent::EditProfiles);
    }

    pub(super) fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(ModelPickerEvent::Close);
    }

    fn on_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query.clear();
            self.query.push_str(query);
            // A new query puts the cursor on its best match (or back on the session's model).
            self.simple_cursor = None;
        }
        self.rebuild_snapshot();
        self.scroll_to_selected();
        cx.notify();
    }

    pub(super) fn rebuild_snapshot(&mut self) {
        self.snapshot = self.build_snapshot();
        match self.view {
            ModelPickerView::Advanced => {
                // A provider scope whose provider left the list (signed out, CLI probe
                // failed) falls back to `All` instead of showing an unlisted provider.
                if !scope_is_listed(&self.scope, &self.snapshot.providers) {
                    self.scope = ModelScope::All;
                    self.snapshot = self.build_snapshot();
                }
                self.selected_route =
                    resolve_selection(self.selected_route.as_ref(), &self.snapshot.rows)
                        .and_then(|ix| self.snapshot.rows.get(ix))
                        .map(|row| row.model.route.clone());
                self.list_items = list_items(&self.snapshot.rows, self.kind_filter);
            }
            ModelPickerView::Simple => self.rebuild_simple_items(),
        }
        self.sync_use_for_selected();
    }

    /// The Simple view lists chat models of every signed-in provider, nothing else:
    /// the same snapshot pipeline with the Advanced controls pinned.
    fn build_snapshot(&self) -> CatalogSnapshot {
        match self.view {
            ModelPickerView::Advanced => build_catalog_snapshot(
                &self.input,
                &self.query,
                &self.scope,
                &self.filters,
                self.kind_filter,
                self.sort,
            ),
            ModelPickerView::Simple => build_catalog_snapshot(
                &self.input,
                &self.query,
                &ModelScope::All,
                &HashSet::new(),
                Some(ModelKind::Chat),
                ModelSort::Provider,
            ),
        }
    }

    pub(super) fn scroll_to_selected(&self) {
        let line = match self.view {
            ModelPickerView::Advanced => {
                resolve_selection(self.selected_route.as_ref(), &self.snapshot.rows)
                    .and_then(|row| item_index_of_row(&self.list_items, row))
            }
            ModelPickerView::Simple => self
                .simple_cursor
                .as_ref()
                .and_then(|key| position_of(&self.simple_items, &self.snapshot.rows, key)),
        };
        if let Some(ix) = line {
            self.list_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }
}
