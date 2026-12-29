//! Rendering of the Simple view: search, one grouped list, a short key legend.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, div, px, transparent_black,
    uniform_list,
};
use pled_harness_app::cache::{ListPane, list_pane};
use pled_harness_app::model_catalog::strip_efforts;
use pled_harness_i18n::t;
use pled_harness_types::{ModelTier, is_fusion_route};

use crate::icons::{
    arrow_left_icon, arrow_right_icon, chevron_icon, clock_icon, search_icon, star_icon, x_icon,
};
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Chip, ChipTone, IconButton, Scrollbar};

use super::format::{clamp_effort_for_model, localized_effort_name, row_window_label};
use super::logic::{FilteredModelRow, ProviderEntry};
use super::picker::ModelPicker;
use super::picker_layout::{is_compact, modal_height};
use super::render_chrome::{render_keyboard_footer, render_view_toggle};
use super::render_row::{render_highlighted_text, row_promo_badge};
use super::render_scopes::provider_icon;
use super::simple_logic::{SimpleGroup, SimpleItem, item_key};
use super::types::ModelPickerView;

/// Height of every Simple line: headings and models share it (the list is uniform).
const SIMPLE_LINE_HEIGHT: f32 = 40.0;

impl ModelPicker {
    pub(super) fn render_simple(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modal_w = (viewport_w - 32.0).clamp(320.0, 660.0);
        let modal_h = modal_height(viewport_h, 620.0);
        let narrow = modal_w < 480.0;
        let top_bar = self.render_simple_top_bar(theme, cx);
        let provider_bar = self.render_simple_provider_bar(theme, cx);
        let list = self.render_simple_list(narrow, theme, cx);
        let fusion_panel = self.render_fusion_panel(theme, cx).map(|panel| {
            div()
                .flex_shrink_0()
                .mt(theme.spacing.s8)
                .pt(theme.spacing.s8)
                .border_t(theme.borders.thin)
                .border_color(theme.line)
                .child(panel)
        });
        let footer = (!is_compact(modal_h)).then(|| {
            render_keyboard_footer(ModelPickerView::Simple, self.fusion_row_selected(), theme)
        });
        let modal = self
            .modal_frame(modal_w, modal_h, viewport_h, theme, cx)
            .child(top_bar)
            .children(provider_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s8)
                    .child(list)
                    .children(fusion_panel),
            )
            .children(footer);
        Self::scrim(modal, viewport_h, theme, cx)
    }

    fn render_simple_provider_bar(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let listed: Vec<&ProviderEntry> = self
            .snapshot
            .providers
            .iter()
            .filter(|p| p.is_listed())
            .collect();
        if listed.len() <= 1 {
            return None;
        }
        let chip_base = |id: (&'static str, usize), active: bool| {
            div()
                .id(id)
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .h(px(26.0))
                .px(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(if active {
                    theme.accent_line
                } else {
                    theme.line_strong
                })
                .bg(if active {
                    theme.accent_soft
                } else {
                    transparent_black()
                })
                .text_size(theme.font_sizes.fs_12)
                .text_color(if active {
                    theme.accent_text
                } else {
                    theme.fg_dim
                })
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!active, |d| {
                    d.hover(|s| s.bg(theme.hover).text_color(theme.fg))
                })
        };
        let all_active = self.simple_provider_filter.is_none();
        let all_chip = chip_base(("msx-prov-chip", 0), all_active)
            .on_click(cx.listener(|this, _, _window, cx| {
                this.set_simple_provider_filter(None, cx);
            }))
            .child(t!("overlay-models-scope-all-short"))
            .child(
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(if all_active {
                        theme.accent_text
                    } else {
                        theme.fg_faint
                    })
                    .child(self.snapshot.rows.len().to_string()),
            );
        let provider_chips: Vec<AnyElement> = listed
            .into_iter()
            .enumerate()
            .map(|(ix, p)| {
                let active = self.simple_provider_filter.as_deref() == Some(p.id.as_str());
                let pid = p.id.clone();
                let count = self
                    .snapshot
                    .rows
                    .iter()
                    .filter(|r| r.model.route.provider == p.id)
                    .count();
                let icon_color = if active {
                    theme.accent_text
                } else {
                    theme.fg_dim
                };
                chip_base(("msx-prov-chip", ix + 1), active)
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.set_simple_provider_filter(Some(pid.clone()), cx);
                    }))
                    .child(provider_icon(p, icon_color, px(13.0)))
                    .child(p.display_name.clone())
                    .child(
                        div()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(if active {
                                theme.accent_text
                            } else {
                                theme.fg_faint
                            })
                            .child(count.to_string()),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .flex_shrink_0()
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .border_b(theme.borders.thin)
                .border_color(theme.line)
                .child(
                    super::render_chrome::chip_strip(
                        "mpx-simple-providers",
                        true,
                        &self.simple_providers_scroll,
                    )
                    .w_full()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .child(all_chip)
                    .children(provider_chips),
                )
                .into_any_element(),
        )
    }

    fn render_simple_top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s12)
            .py(theme.spacing.s12)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w(px(96.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(search_icon(theme.fg_faint, px(16.0)))
                    .child(div().flex_1().min_w_0().child(self.search_input.clone())),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s4)
                    .child(render_view_toggle(self.view, cx))
                    .child(
                        IconButton::new("msx-close-btn", x_icon(theme.fg_dim, px(13.0)))
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_simple_list(
        &self,
        narrow: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane = list_pane(
            self.input.models.len(),
            self.snapshot.rows.len(),
            &self.input.list_health,
        );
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
                    "msx-uniform-list",
                    self.simple_items.len(),
                    cx.processor(move |this, range: Range<usize>, _window, cx| {
                        let theme = cx.theme().clone();
                        range
                            .filter_map(|line| this.render_simple_line(line, narrow, &theme, cx))
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.list_scroll),
            )
            .child(Scrollbar::vertical("msx-list-scrollbar", base_scroll))
            .into_any_element()
    }

    fn render_simple_line(
        &self,
        line: usize,
        narrow: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = self.simple_items.get(line)?;
        let rows = &self.snapshot.rows;
        let selected = self.simple_cursor.is_some() && self.simple_cursor == item_key(item, rows);
        match item {
            SimpleItem::Heading {
                group,
                count,
                expanded,
            } => Some(match group {
                SimpleGroup::Provider(id) => {
                    let provider = self.snapshot.providers.iter().find(|p| &p.id == id);
                    render_provider_heading(
                        line, id, provider, *count, *expanded, selected, theme, cx,
                    )
                }
                SimpleGroup::Recent | SimpleGroup::Favourites => {
                    render_section_label(line, group, theme)
                }
            }),
            SimpleItem::Model { group, row } => {
                let model_row = rows.get(*row)?;
                let provider = self
                    .snapshot
                    .providers
                    .iter()
                    .find(|p| p.id == model_row.model.route.provider);
                let indented = matches!(group, SimpleGroup::Provider(_))
                    && self.simple_provider_filter.is_none();
                Some(self.render_simple_model(
                    line, group, model_row, provider, indented, narrow, selected, theme, cx,
                ))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_simple_model(
        &self,
        line: usize,
        group: &SimpleGroup,
        row: &FilteredModelRow,
        provider: Option<&ProviderEntry>,
        indented: bool,
        narrow: bool,
        selected: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let route = row.model.route.clone();
        let click_group = group.clone();
        let fav_route = row.model.route.clone();
        let next_fav = !row.is_favorite;
        let name_color = if row.fits_context {
            theme.fg_strong
        } else {
            theme.fg_dim
        };
        let is_fusion = is_fusion_route(&route);
        let fusion_tag = is_fusion.then(|| Chip::new("Fusion").tone(ChipTone::Accent));
        let tier = (!is_fusion)
            .then(|| {
                row.profile.map(|tier| {
                    let tone = match tier {
                        ModelTier::Frontier => ChipTone::Accent,
                        ModelTier::Standard | ModelTier::Flash | ModelTier::Nano => {
                            ChipTone::Neutral
                        }
                    };
                    Chip::new(super::format::profile_summary(Some(tier)).localized_name())
                        .tone(tone)
                })
            })
            .flatten();
        let ctx_color = if row.fits_context {
            theme.fg_dim
        } else {
            theme.red
        };
        let effort = (selected && !is_fusion)
            .then(|| self.render_effort_stepper(line, row, theme, cx))
            .flatten();

        div()
            .id(("msx-row", line))
            .cursor_pointer()
            .w_full()
            .h(px(SIMPLE_LINE_HEIGHT))
            .px(theme.spacing.s12)
            .when(indented, |this| this.pl(theme.spacing.s24))
            .rounded(theme.radii.md)
            .border(theme.borders.thin)
            .border_color(if selected {
                theme.accent_line
            } else {
                transparent_black()
            })
            .bg(if selected {
                theme.sel
            } else {
                transparent_black()
            })
            .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_simple_model(click_group.clone(), route.clone(), cx);
                if event.click_count() >= 2 {
                    this.apply_selected(window, cx);
                }
            }))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .child(match provider {
                Some(provider) => provider_icon(provider, theme.fg_dim, px(16.0)),
                None => div().size(px(16.0)).flex_shrink_0().into_any_element(),
            })
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_family(theme.fonts.ui.clone())
                    .text_size(theme.font_sizes.fs_14)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(name_color)
                    .child(render_highlighted_text(
                        row.pretty_name.clone(),
                        &row.name_highlights,
                        theme.accent_text,
                        name_color,
                    )),
            )
            .children(tier)
            .children(fusion_tag)
            .when(row.is_current, |this| {
                this.child(Chip::new(t!("overlay-models-chip-current")).tone(ChipTone::Green))
            })
            .child(div().flex_1().min_w_0())
            .children(row_promo_badge(("msx-row-promo", line), &row.model, cx))
            .when(!is_fusion && !narrow, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .w(px(52.0))
                        .flex()
                        .justify_end()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(ctx_color)
                        .child(row_window_label(&row.model)),
                )
            })
            .children(effort)
            .child(
                div()
                    .id(("msx-row-fav", line))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .p(theme.spacing.s2)
                    .rounded(theme.radii.xs)
                    .when(!row.is_favorite, |this| this.opacity(0.35))
                    .hover(|s| s.opacity(1.0).bg(theme.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        cx.stop_propagation();
                        this.toggle_favourite_route(&fav_route, next_fav, cx);
                    }))
                    .child(star_icon(
                        row.is_favorite,
                        if row.is_favorite {
                            theme.yellow
                        } else {
                            theme.fg_faint
                        },
                        px(12.0),
                    )),
            )
            .into_any_element()
    }

    /// `‹ High ›` for the highlighted model; `None` when it has no effort control.
    fn render_effort_stepper(
        &self,
        line: usize,
        row: &FilteredModelRow,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let supported = strip_efforts(&row.model);
        let active = clamp_effort_for_model(&row.model, self.desired_effort)?;
        let steppable = supported.len() > 1;
        let arrow = |id: &'static str, left: bool, cx: &mut Context<Self>| -> AnyElement {
            let color = theme.fg_dim;
            div()
                .id((id, line))
                .cursor_pointer()
                .flex_shrink_0()
                .p(theme.spacing.s2)
                .rounded(theme.radii.xs)
                .hover(|s| s.bg(theme.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _window, cx| {
                    cx.stop_propagation();
                    this.step_effort(!left, cx);
                }))
                .child(if left {
                    arrow_left_icon(color, px(12.0)).into_any_element()
                } else {
                    arrow_right_icon(color, px(12.0)).into_any_element()
                })
                .into_any_element()
        };
        Some(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s2)
                .when(steppable, |this| {
                    this.child(arrow("msx-eff-prev", true, cx))
                })
                .child(
                    div()
                        .min_w(px(48.0))
                        .flex()
                        .justify_center()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.accent_text)
                        .child(localized_effort_name(active)),
                )
                .when(steppable, |this| {
                    this.child(arrow("msx-eff-next", false, cx))
                })
                .into_any_element(),
        )
    }
}

/// "Recent" / "Favourites": a caption over its rows, not a stop for the cursor.
fn render_section_label(line: usize, group: &SimpleGroup, theme: &Theme) -> AnyElement {
    let (title, icon) = match group {
        SimpleGroup::Recent => (
            t!("overlay-models-scope-recent"),
            clock_icon(theme.fg_faint, px(13.0)).into_any_element(),
        ),
        SimpleGroup::Favourites => (
            t!("overlay-models-scope-favourites"),
            star_icon(false, theme.fg_faint, px(13.0)).into_any_element(),
        ),
        SimpleGroup::Provider(_) => return div().into_any_element(),
    };
    div()
        .id(("msx-section", line))
        .w_full()
        .h(px(SIMPLE_LINE_HEIGHT))
        .px(theme.spacing.s12)
        .flex()
        .flex_row()
        .items_end()
        .pb(theme.spacing.s6)
        .gap(theme.spacing.s6)
        .text_size(theme.font_sizes.fs_12)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_dim)
        .child(icon)
        .child(title)
        .into_any_element()
}

/// A provider group's heading: chevron, brand icon, name, model count; click folds it.
#[allow(clippy::too_many_arguments)]
fn render_provider_heading(
    line: usize,
    provider_id: &str,
    provider: Option<&ProviderEntry>,
    count: usize,
    expanded: bool,
    selected: bool,
    theme: &Theme,
    cx: &mut Context<ModelPicker>,
) -> AnyElement {
    let id = provider_id.to_owned();
    let name = provider.map_or_else(|| provider_id.to_owned(), |p| p.display_name.clone());
    div()
        .id(("msx-head", line))
        .cursor_pointer()
        .w_full()
        .h(px(SIMPLE_LINE_HEIGHT))
        .px(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(if selected {
            theme.accent_line
        } else {
            transparent_black()
        })
        .bg(if selected {
            theme.sel
        } else {
            transparent_black()
        })
        .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
        .on_click(cx.listener(move |this, _, _window, cx| {
            this.click_provider_heading(&id, cx);
        }))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .child(chevron_icon(expanded, theme.fg_dim, px(14.0)))
        .children(provider.map(|p| provider_icon(p, theme.fg_dim, px(16.0))))
        .child(
            div()
                .font_family(theme.fonts.ui.clone())
                .text_size(theme.font_sizes.fs_14)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(name),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(count.to_string()),
        )
        .into_any_element()
}
