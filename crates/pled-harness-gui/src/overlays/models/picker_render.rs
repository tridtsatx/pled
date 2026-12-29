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
use super::picker_layout::{
    SHORT_VIEWPORT_H_PX, is_compact, is_single_pane, modal_height, modal_max_h_frac,
};
use super::render_chrome::{render_keyboard_footer, render_sort_bar, render_top_bar};
use super::render_detail::render_detail_pane;
use super::render_row::{RowDensity, render_model_row};
use super::render_scopes::{
    SCOPES_SIDEBAR_W_PX, detail_pane_width, render_narrow_scope_row, render_scopes_sidebar,
    scopes_sidebar_fits,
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

    fn render_list_pane(
        &self,
        density: RowDensity,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                    cx.processor(move |this, range: Range<usize>, _window, cx| {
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
                                    let provider = this
                                        .snapshot
                                        .providers
                                        .iter()
                                        .find(|p| p.id == row.model.route.provider);
                                    let selected = selected_route
                                        .as_ref()
                                        .is_some_and(|r| r == &row.model.route);
                                    Some(
                                        render_model_row(
                                            ix,
                                            row,
                                            provider,
                                            selected,
                                            show_provider_prefix,
                                            sort,
                                            context_tokens,
                                            density,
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
        viewport_h: f32,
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
            .max_h(relative(modal_max_h_frac(viewport_h)))
            .min_h_0()
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
    }

    /// Dims the window behind `modal`; a click outside closes the picker.
    pub(super) fn scrim(
        modal: Stateful<Div>,
        viewport_h: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let short_vh = viewport_h < SHORT_VIEWPORT_H_PX;
        div()
            .id("model-picker-scrim")
            .occlude()
            .size_full()
            .flex()
            .flex_row()
            .justify_center()
            .items_start()
            .px(theme.spacing.s16)
            .when(short_vh, |d| d.pt(px(16.0)))
            .when(!short_vh, |d| d.pt(relative(0.08)))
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
        let viewport_w = f32::from(viewport.width);
        let viewport_h = f32::from(viewport.height);
        if self.view == ModelPickerView::Simple {
            return self
                .render_simple(viewport_w, viewport_h, &theme, cx)
                .into_any_element();
        }
        let modal_h = modal_height(viewport_h, 700.0);
        let compact = is_compact(modal_h);
        let single_pane = is_single_pane(viewport_w);
        let narrow = !scopes_sidebar_fits(viewport_w);
        let detail_w_px = detail_pane_width(viewport_w);
        let detail_width = px(detail_w_px);
        let modal_w = (viewport_w - 32.0).clamp(0.0, 1080.0);
        let list_w = modal_w
            - if narrow { 0.0 } else { SCOPES_SIDEBAR_W_PX }
            - if single_pane { 0.0 } else { detail_w_px };
        let density = RowDensity {
            compact,
            show_id: list_w >= 560.0,
            show_metric: list_w >= 400.0,
        };

        let top_bar = render_top_bar(
            self.search_input.clone(),
            self.view,
            self.snapshot.rows.len(),
            &self.filters,
            self.kind_filter,
            &self.snapshot.available_kinds,
            self.input.context_tokens,
            &self.chip_strip_scroll,
            &theme,
            cx,
        );
        let sidebar = (!narrow && !single_pane).then(|| {
            render_scopes_sidebar(&self.scope, &self.snapshot, &self.scopes_scroll, &theme, cx)
        });
        let narrow_scopes = (narrow || single_pane).then(|| {
            render_narrow_scope_row(
                &self.scope,
                &self.snapshot,
                &self.narrow_scopes_scroll,
                &theme,
                cx,
            )
        });
        let sort_bar = render_sort_bar(self.sort, &self.sort_bar_scroll, &theme, cx);
        let list_content = self.render_list_pane(density, &theme, cx);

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
        let show_detail_only = single_pane && self.detail_open_narrow;
        let detail_pane = (!single_pane || self.detail_open_narrow).then(|| {
            render_detail_pane(
                selected_row,
                fusion_panel,
                selected_provider,
                rate_windows,
                self.desired_effort,
                self.use_for,
                self.input.context_tokens,
                &self.detail_scroll,
                detail_width,
                show_detail_only,
                &theme,
                cx,
            )
        });
        let narrow_cta = (single_pane && !self.detail_open_narrow).then(|| {
            let has_selection = selected_row.is_some();
            let use_label = selected_row
                .map(|r| t!("overlay-models-detail-use-model", model = &r.pretty_name))
                .unwrap_or_else(|| t!("overlay-models-detail-empty"));
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .border_t(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
                .child(
                    div().flex_1().min_w_0().child(
                        Button::new("mpx-narrow-use-btn", use_label)
                            .primary()
                            .full_width(true)
                            .disabled(!has_selection)
                            .kbd("Enter")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_selected(window, cx);
                            })),
                    ),
                )
                .child(
                    Button::new("mpx-narrow-details-btn", t!("overlay-models-details-btn"))
                        .variant(ButtonVariant::Secondary)
                        .disabled(!has_selection)
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.detail_open_narrow = true;
                            cx.notify();
                        })),
                )
        });
        let footer = (!compact && !single_pane).then(|| {
            render_keyboard_footer(
                ModelPickerView::Advanced,
                self.fusion_row_selected(),
                &theme,
            )
        });

        let list_column = div()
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
            .child(list_content);

        let modal = self
            .modal_frame(1080.0, modal_h, viewport_h, &theme, cx)
            .child(top_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(!show_detail_only, |this| {
                        this.children(sidebar).child(list_column)
                    })
                    .children(detail_pane),
            )
            .children(narrow_cta)
            .children(footer);

        Self::scrim(modal, viewport_h, &theme, cx)
    }
}
