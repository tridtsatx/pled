//! Top-level GPUI `Render` implementation and virtualized list pane for [`ModelPicker`].

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, MouseButton, Render, Stateful, Window, div, px, relative,
    uniform_list,
};

use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Button, ButtonSize, ButtonVariant, Scrollbar};
use pled_harness_app::cache::{ListPane, list_pane};
use pled_harness_i18n::t;

use super::kind_sections::ListItem;
use super::picker::{MODEL_PICKER_KEY_CONTEXT, ModelPicker};
use super::picker_layout::{MODAL_MAX_H_FRAC, is_compact, modal_height};
use super::render_chrome::{render_keyboard_footer, render_sort_bar, render_top_bar};
use super::render_detail::render_detail_pane;
use super::render_row::render_model_row;
use super::render_scopes::{
    detail_pane_width, render_narrow_scope_row, render_scopes_sidebar, scopes_sidebar_fits,
};
use super::render_sections::render_kind_section;
use super::types::{ModelPickerView, ModelScope};

impl ModelPicker {
    /// What the list says in place of rows: still loading, failed (with the
    /// reason and a retry), nothing configured, or a filter that hides all.
    pub(super) fn render_empty_pane(
        &self,
        pane: &ListPane,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (message, detail) = match pane {
            ListPane::Rows | ListPane::NoMatch => (t!("overlay-models-empty-no-match"), None),
            ListPane::Loading => (t!("overlay-models-empty-loading"), None),
            ListPane::Empty => (t!("overlay-models-empty-no-models"), None),
            ListPane::Failed { reason } => {
                (t!("overlay-models-empty-failed"), Some(reason.clone()))
            }
        };
        let retry = matches!(pane, ListPane::Failed { .. });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme.spacing.s8)
            .p(theme.spacing.s16)
            .text_size(theme.font_sizes.fs_13)
            .text_color(theme.fg_dim)
            .child(message)
            .when_some(detail, |d, reason| {
                d.child(
                    div()
                        .max_w(px(420.0))
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(reason),
                )
            })
            .when(retry, |d| {
                d.child(
                    Button::new("mpx-retry-btn", t!("overlay-models-retry"))
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _window, cx| this.emit_retry(cx))),
                )
            })
            .into_any_element()
    }

    fn render_list_pane(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let row_count = self.snapshot.rows.len();
        let line_count = self.list_items.len();
        let pane = list_pane(self.input.models.len(), row_count, &self.input.list_health);
        if pane != ListPane::Rows {
            return self.render_empty_pane(&pane, theme, cx);
        }

        let base_scroll = self.list_scroll.0.borrow().base_handle.clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                uniform_list(
                    "mpx-uniform-list",
                    line_count,
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        let theme = cx.theme().clone();
                        let show_provider_prefix = matches!(
                            this.scope,
                            ModelScope::Recent | ModelScope::Favourites | ModelScope::All
                        ) || !this.query().trim().is_empty();
                        let selected_route = this.selected_route.clone();
                        let sort = this.sort;
                        let context_tokens = this.input.context_tokens;

                        range
                            .filter_map(|line| match *this.list_items.get(line)? {
                                ListItem::Section { kind, count } => Some(
                                    render_kind_section(kind, count, &theme).into_any_element(),
                                ),
                                ListItem::Row(ix) => {
                                    let row = this.snapshot.rows.get(ix)?;
                                    let selected = selected_route
                                        .as_ref()
                                        .is_some_and(|r| r == &row.model.route);
                                    Some(
                                        render_model_row(
                                            ix,
                                            row,
                                            selected,
                                            show_provider_prefix,
                                            sort,
                                            context_tokens,
                                            &theme,
                                            cx,
                                        )
                                        .into_any_element(),
                                    )
                                }
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.list_scroll),
            )
            .child(Scrollbar::vertical("mpx-list-scrollbar", base_scroll))
            .into_any_element()
    }
}

impl ModelPicker {
    /// The modal card both views sit in: key context, focus, capture keys, chrome.
    pub(super) fn modal_frame(
        &self,
        max_width: f32,
        height: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("model-picker", cx.entity_id()))
            .key_context(MODEL_PICKER_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(max_width))
            .h(px(height))
            .max_h(relative(MODAL_MAX_H_FRAC))
            .min_h_0()
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
    }

    /// Dims the window behind `modal`; a click outside closes the picker.
    pub(super) fn scrim(modal: Stateful<Div>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("model-picker-scrim")
            .occlude()
            .size_full()
            .flex()
            .flex_row()
            .justify_center()
            .items_start()
            .px(theme.spacing.s16)
            .pt(relative(0.08))
            .pb(theme.spacing.s16)
            .bg(theme.scrim)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                }),
            )
            .child(modal)
            .into_any_element()
    }
}

impl Render for ModelPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let viewport = crate::frame::size(window, cx);
        if self.view == ModelPickerView::Simple {
            return self
                .render_simple(f32::from(viewport.height), &theme, cx)
                .into_any_element();
        }
        let viewport_w = f32::from(viewport.width);
        let modal_h = modal_height(f32::from(viewport.height), 700.0);
        let compact = is_compact(modal_h);
        let narrow = !scopes_sidebar_fits(viewport_w);
        let detail_width = px(detail_pane_width(viewport_w));

        let top_bar = render_top_bar(
            self.search_input.clone(),
            self.view,
            self.snapshot.rows.len(),
            &self.filters,
            self.kind_filter,
            &self.snapshot.available_kinds,
            self.input.context_tokens,
            compact,
            &theme,
            cx,
        );
        let sidebar =
            (!narrow).then(|| render_scopes_sidebar(&self.scope, &self.snapshot, &theme, cx));
        let narrow_scopes = narrow
            .then(|| render_narrow_scope_row(&self.scope, &self.snapshot, compact, &theme, cx));
        let sort_bar = render_sort_bar(self.sort, &theme, cx);
        let list_content = self.render_list_pane(&theme, cx);

        // The previous model's scroll offset would show this one's pane cut off at the top
        // (or past its shorter end); each model's pane starts at its top.
        if self.detail_for != self.selected_route {
            self.detail_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            self.detail_for = self.selected_route.clone();
        }

        let selected_row = self.selected_row();
        let selected_provider = selected_row.and_then(|row| {
            self.snapshot
                .providers
                .iter()
                .find(|p| p.id == row.model.route.provider)
        });
        let rate_windows = selected_row.and_then(|row| {
            self.input
                .transport_rate_limits
                .get(&row.model.route.provider)
                .map(Vec::as_slice)
        });
        let fusion_panel = self.render_fusion_panel(&theme, cx);
        let detail_pane = render_detail_pane(
            selected_row,
            fusion_panel,
            selected_provider,
            rate_windows,
            self.desired_effort,
            self.use_for,
            self.input.context_tokens,
            &self.detail_scroll,
            detail_width,
            &theme,
            cx,
        );
        let footer = (!compact).then(|| {
            render_keyboard_footer(
                ModelPickerView::Advanced,
                self.fusion_row_selected(),
                &theme,
            )
        });

        let modal = self
            .modal_frame(1080.0, modal_h, &theme, cx)
            .child(top_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .children(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .px(theme.spacing.s12)
                            .pt(theme.spacing.s8)
                            .pb(theme.spacing.s12)
                            .children(narrow_scopes)
                            .child(sort_bar)
                            .child(list_content),
                    )
                    .child(detail_pane),
            )
            .children(footer);

        Self::scrim(modal, &theme, cx)
    }
}
