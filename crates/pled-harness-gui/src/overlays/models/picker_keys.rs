//! Keyboard handling of [`ModelPicker`], for both views.

use gpui::{Context, Focusable, KeyDownEvent, Window};

use super::format::step_effort_for_model;
use super::logic::{step_scope, step_selection};
use super::picker::ModelPicker;
use super::types::ModelPickerView;

impl ModelPicker {
    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        match self.view {
            ModelPickerView::Advanced => {
                if let Some(next) =
                    step_selection(self.selected_route.as_ref(), &self.snapshot.rows, delta)
                {
                    self.selected_route = Some(next);
                    self.sync_use_for_selected();
                    self.scroll_to_selected();
                    cx.notify();
                }
            }
            ModelPickerView::Simple => self.move_simple_cursor(delta, cx),
        }
    }

    /// Left / right: the highlighted model's effort, or in the Simple view a provider
    /// heading's collapse / expand.
    fn step_horizontal(&mut self, forward: bool, cx: &mut Context<Self>) {
        // The Fusion row has no effort: the keys pick the focused selector's model.
        if self.fusion_row_selected() {
            self.step_fusion(forward, cx);
            return;
        }
        if self.view == ModelPickerView::Simple && self.simple_cursor_on_heading() {
            self.set_cursor_group_open(forward, cx);
            return;
        }
        self.step_effort(forward, cx);
    }

    /// Steps the highlighted model's effort to its next (`forward`) or previous level.
    pub(super) fn step_effort(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row()
            && let Some(next) = step_effort_for_model(&row.model, self.desired_effort, forward)
        {
            self.desired_effort = next;
            cx.notify();
        }
    }

    pub(super) fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;
        let no_ctrl_cmd = !mods.control && !mods.platform;

        if key == "up" && no_ctrl_cmd && !mods.alt {
            self.move_selection(-1, cx);
            cx.stop_propagation();
        } else if key == "down" && no_ctrl_cmd && !mods.alt {
            self.move_selection(1, cx);
            cx.stop_propagation();
        } else if key == "tab" && no_ctrl_cmd && !mods.alt {
            // On the Fusion row Tab moves between its selectors; otherwise it steps the
            // Advanced scopes (the Simple list has none).
            if self.fusion_row_selected() {
                self.toggle_fusion_focus(cx);
            } else if self.view == ModelPickerView::Advanced {
                let next = step_scope(
                    &self.scope,
                    &self.snapshot.providers,
                    if mods.shift { -1 } else { 1 },
                );
                self.set_scope(next, cx);
            }
            cx.stop_propagation();
        } else if (key == "left" || key == "right") && no_ctrl_cmd && !mods.alt {
            let search_focused = self
                .search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let search_empty = self.query.is_empty();
            if !search_focused || search_empty {
                self.step_horizontal(key == "right", cx);
                cx.stop_propagation();
            }
        } else if mods.alt && no_ctrl_cmd && key.eq_ignore_ascii_case("f") {
            if let Some(row) = self.selected_row() {
                let route = row.model.route.clone();
                let next = !row.is_favorite;
                self.toggle_favourite_route(&route, next, cx);
            }
            cx.stop_propagation();
        } else if key == "escape" && !mods.modified() {
            if self.detail_open_narrow {
                self.detail_open_narrow = false;
                cx.notify();
            } else {
                self.close(window, cx);
            }
            cx.stop_propagation();
        } else if key == "enter" && !mods.modified() {
            self.activate(window, cx);
            cx.stop_propagation();
        }
    }
}
