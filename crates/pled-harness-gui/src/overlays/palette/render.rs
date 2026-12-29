//! Element builders for [`super::CommandPalette`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px};
use pled_harness_i18n::t;

use crate::theme::Theme;
use crate::widgets::{Kbd, KbdGroup};

use super::super::common::highlighted_text;
use super::logic::{PaletteCategory, RankedPaletteItem};
use super::{CommandPalette, PALETTE_ROW_HEIGHT};

pub(super) fn render_category_tabs(
    palette: &CommandPalette,
    theme: &Theme,
    cx: &mut Context<CommandPalette>,
) -> AnyElement {
    let all_count: usize = palette.category_counts.iter().map(|(_, n)| *n).sum();
    let all_active = palette.active_category.is_none();

    let all_tab = category_tab_button(
        ("pal-cat-all", 0usize),
        t!("overlay-palette-category-all"),
        all_count,
        all_active,
        theme,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        this.set_category(None, cx);
        this.focus(window, cx);
    }));

    let cat_tabs = palette.category_counts.iter().map(|&(cat, count)| {
        let active = palette.active_category == Some(cat);
        category_tab_button(("pal-cat", cat as usize), cat.label(), count, active, theme).on_click(
            cx.listener(move |this, _, window, cx| {
                this.set_category(Some(cat), cx);
                this.focus(window, cx);
            }),
        )
    });

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s2)
        .px(theme.spacing.s8)
        .py(theme.spacing.s6)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(all_tab)
        .children(cat_tabs)
        .into_any_element()
}

fn category_tab_button(
    id: (&'static str, usize),
    label: String,
    count: usize,
    active: bool,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s4)
        .h(px(24.0))
        .px(theme.spacing.s8)
        .rounded(theme.radii.xs)
        .text_size(theme.font_sizes.fs_12)
        .whitespace_nowrap()
        .when(active, |this| {
            this.bg(theme.accent)
                .text_color(theme.on_accent)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!active, |this| {
            this.text_color(theme.fg_dim)
                .hover(|s| s.bg(theme.hover).text_color(theme.fg))
        })
        .child(label)
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(if active {
                    theme.on_accent.opacity(0.75)
                } else {
                    theme.fg_faint
                })
                .child(format!("{count}")),
        )
}

pub(super) fn render_palette_row(
    palette: &CommandPalette,
    ix: usize,
    ranked: &RankedPaletteItem,
    modal_w: f32,
    theme: &Theme,
    cx: &mut Context<CommandPalette>,
) -> AnyElement {
    let title_max_w = if modal_w < 560.0 {
        (modal_w * 0.48).max(160.0)
    } else {
        330.0
    };
    let Some(item) = palette.items.get(ranked.index) else {
        return div().h(px(PALETTE_ROW_HEIGHT)).into_any_element();
    };
    let selected = ix == palette.selected_index;
    let title_el = highlighted_text(item.title.clone(), &ranked.title_highlights, theme);

    let trailing: AnyElement = if !item.keys.is_empty() {
        KbdGroup::new(item.keys.iter().cloned()).into_any_element()
    } else {
        div()
            .flex_shrink_0()
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .child(item.category.badge())
            .into_any_element()
    };

    div()
        .id(("pal-row", ix))
        .w_full()
        .h(px(PALETTE_ROW_HEIGHT))
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .cursor_default()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .when(selected, |this| this.bg(theme.sel))
        .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
        .on_mouse_move(cx.listener(move |this, _, _window, cx| {
            if this.selected_index != ix {
                this.selected_index = ix;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.activate_index(ix, window, cx);
        }))
        .child(item.category.icon(theme))
        .child(
            div()
                .max_w(px(title_max_w))
                .min_w_0()
                .flex_shrink(1.0)
                .text_color(theme.fg_strong)
                .when(item.category.is_mono_title(), |this| {
                    this.font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                })
                .when(!item.category.is_mono_title(), |this| {
                    this.text_size(theme.font_sizes.fs_13)
                })
                .child(title_el),
        )
        .when(!item.description.is_empty(), |this| {
            this.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .truncate()
                    .child(item.description.clone()),
            )
        })
        .when(item.description.is_empty(), |this| {
            this.child(div().flex_1())
        })
        .child(trailing)
        .into_any_element()
}

pub(super) fn render_palette_footer(theme: &Theme) -> AnyElement {
    let hint = |keys: &'static str, label: String| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(Kbd::new(keys))
            .child(label)
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s16)
        .min_h(px(36.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .child(hint("↑↓", t!("overlay-palette-footer-move")))
        .child(hint("Enter", t!("overlay-palette-footer-run")))
        .child(hint("Tab", t!("overlay-palette-footer-category")))
        .child(hint("Esc", t!("overlay-palette-footer-close")))
        .into_any_element()
}

#[allow(dead_code)]
fn _assert_palette_cat_exhausted(_: PaletteCategory) {}
