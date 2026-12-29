//! Simple-view state of [`ModelPicker`]: the grouped list, its cursor, and the
//! Simple / Advanced switch.

use gpui::{Context, Window};
use pled_harness_types::ModelRoute;

use super::picker::ModelPicker;
use super::simple_logic::{
    SimpleGroup, SimpleKey, build_simple_items_filtered, provider_to_reveal, resolve_cursor,
    step_cursor,
};
use super::types::{ModelPickerEvent, ModelPickerView};

impl ModelPicker {
    /// The query narrows the list: groups open on their matches and the cursor follows.
    pub(super) fn simple_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Lays the Simple list out again from the snapshot and keeps the cursor on a stop.
    pub(super) fn rebuild_simple_items(&mut self) {
        let searching = self.simple_searching();
        if let Some(pid) = self.simple_provider_filter.as_deref()
            && !self
                .snapshot
                .providers
                .iter()
                .any(|p| p.id == pid && p.is_listed())
        {
            self.simple_provider_filter = None;
        }
        self.simple_items = build_simple_items_filtered(
            &self.snapshot.rows,
            &self.snapshot.providers,
            &self.input.recent_models,
            &self.simple_expanded,
            searching,
            self.simple_provider_filter.as_deref(),
        );
        let preferred = self
            .selected_route
            .clone()
            .or_else(|| self.input.current_model.clone());
        self.simple_cursor = resolve_cursor(
            &self.simple_items,
            &self.snapshot.rows,
            self.simple_cursor.as_ref(),
            preferred.as_ref(),
            searching,
        );
        self.selected_route = self.simple_cursor.as_ref().and_then(|k| k.route().cloned());
    }

    /// Opens the session model's provider group when the model is in no open group
    /// (neither recent nor a favourite), so the cursor can start on it.
    pub(super) fn reveal_session_model(&mut self) {
        if self.view != ModelPickerView::Simple || self.simple_searching() {
            return;
        }
        let Some(route) = self.input.current_model.clone() else {
            return;
        };
        if let Some(provider) = provider_to_reveal(&self.simple_items, &self.snapshot.rows, &route)
        {
            self.simple_expanded.insert(provider);
            self.simple_cursor = None;
            self.rebuild_simple_items();
        }
    }

    pub(super) fn move_simple_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(next) = step_cursor(
            &self.simple_items,
            &self.snapshot.rows,
            self.simple_cursor.as_ref(),
            delta,
        ) {
            self.set_simple_cursor(next, cx);
        }
    }

    pub(super) fn set_simple_cursor(&mut self, key: SimpleKey, cx: &mut Context<Self>) {
        if self.simple_cursor.as_ref() != Some(&key) {
            self.selected_route = key.route().cloned();
            self.simple_cursor = Some(key);
            self.scroll_to_selected();
            cx.notify();
        }
    }

    pub(super) fn simple_cursor_on_heading(&self) -> bool {
        matches!(self.simple_cursor, Some(SimpleKey::Provider(_)))
    }

    /// Opens or closes the provider group under the cursor (a search keeps all open).
    pub(super) fn set_cursor_group_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(SimpleKey::Provider(id)) = self.simple_cursor.clone() else {
            return;
        };
        self.set_group_open(&id, open, cx);
    }

    fn set_group_open(&mut self, provider: &str, open: bool, cx: &mut Context<Self>) {
        if self.simple_searching() {
            return;
        }
        let changed = if open {
            self.simple_expanded.insert(provider.to_owned())
        } else {
            self.simple_expanded.remove(provider)
        };
        if changed {
            self.rebuild_simple_items();
            cx.notify();
        }
    }

    /// A click on a provider heading: the cursor goes there and the group flips.
    pub(super) fn click_provider_heading(&mut self, provider: &str, cx: &mut Context<Self>) {
        self.set_simple_cursor(SimpleKey::Provider(provider.to_owned()), cx);
        let open = !self.simple_expanded.contains(provider);
        self.set_group_open(provider, open, cx);
    }

    pub(super) fn set_simple_provider_filter(
        &mut self,
        provider: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.simple_provider_filter == provider {
            return;
        }
        self.simple_provider_filter = provider;
        self.simple_cursor = None;
        self.rebuild_simple_items();
        self.scroll_to_selected();
        cx.notify();
    }

    /// A click on a model line.
    pub(super) fn click_simple_model(
        &mut self,
        group: SimpleGroup,
        route: ModelRoute,
        cx: &mut Context<Self>,
    ) {
        self.set_simple_cursor(SimpleKey::Model { group, route }, cx);
    }

    /// Enter / double-click: apply the highlighted model, or flip a highlighted heading.
    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ModelPickerView::Advanced => self.apply_selected(window, cx),
            ModelPickerView::Simple => match self.simple_cursor.clone() {
                Some(SimpleKey::Provider(id)) => {
                    let open = !self.simple_expanded.contains(&id);
                    self.set_group_open(&id, open, cx);
                }
                Some(SimpleKey::Model { .. }) => self.apply_selected(window, cx),
                None => {}
            },
        }
    }

    /// Switches between the Simple and Advanced presentations; the host remembers it.
    pub(super) fn set_view(
        &mut self,
        view: ModelPickerView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view == view {
            return;
        }
        self.view = view;
        match view {
            // Land on what the Advanced view highlighted.
            ModelPickerView::Simple => self.simple_cursor = None,
            ModelPickerView::Advanced => {
                if self.selected_route.is_none() {
                    self.selected_route = self.input.current_model.clone();
                }
            }
        }
        self.rebuild_snapshot();
        self.scroll_to_selected();
        self.focus_search(window, cx);
        cx.emit(ModelPickerEvent::ViewChanged(view));
        cx.notify();
    }
}
