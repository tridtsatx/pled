//! Element builders for [`super::FolderPicker`].

use std::ops::Range;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Pixels, div, px, uniform_list};
use pled_harness_i18n::t;

use crate::icons::{enter_icon, file_text_icon, folder_icon};
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Kbd, Scrollbar};

use super::super::common::{highlighted_text, short_path};
use super::logic::{MAX_DIR_ENTRIES, host_path};
use super::{FolderPicker, Listing, ROW_HEIGHT};

pub(super) fn header(input: &Entity<InlineInput>, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(46.0))
        .px(theme.spacing.s12)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(div().flex_1().min_w_0().child(input.clone()))
        .into_any_element()
}

pub(super) fn body(
    picker: &FolderPicker,
    modal_max_h: Pixels,
    theme: &Theme,
    cx: &mut Context<FolderPicker>,
) -> AnyElement {
    let note = |text: String| {
        div()
            .p(theme.spacing.s16)
            .text_size(theme.font_sizes.fs_13)
            .text_color(theme.fg_dim)
            .child(text)
            .into_any_element()
    };
    let count = picker.row_count();
    if count == 0 {
        return note(t!(
            "overlay-folder-picker-no-such-dir",
            path = short_path(&picker.dir),
        ));
    }
    let max_list_h = (f32::from(modal_max_h) - 100.0).clamp(120.0, 384.0);
    let list_h = (count as f32 * ROW_HEIGHT).clamp(ROW_HEIGHT, max_list_h);
    let entity_id = cx.entity_id();
    let list = uniform_list(
        ("folder-picker-list", entity_id),
        count,
        cx.processor(|this, range: Range<usize>, _window, cx| {
            let theme = cx.theme().clone();
            range.map(|ix| row(this, ix, &theme, cx)).collect()
        }),
    )
    .track_scroll(&picker.scroll)
    .w_full()
    .h(px(list_h));
    let base_scroll = picker.scroll.0.borrow().base_handle.clone();
    let truncated = matches!(&picker.listing, Listing::Ready(l) if l.truncated);
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .w_full()
                .p(theme.spacing.s4)
                .child(list)
                .child(Scrollbar::vertical(
                    ("folder-picker-scrollbar", entity_id),
                    base_scroll,
                )),
        )
        .when(truncated, |this| {
            this.child(
                div()
                    .px(theme.spacing.s12)
                    .pb(theme.spacing.s6)
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(t!(
                        "overlay-folder-picker-truncated",
                        count = MAX_DIR_ENTRIES,
                    )),
            )
        })
        .into_any_element()
}

fn row(
    picker: &FolderPicker,
    ix: usize,
    theme: &Theme,
    cx: &mut Context<FolderPicker>,
) -> AnyElement {
    let selected = ix == picker.selected;
    let base = div()
        .id(("folder-picker-row", ix))
        .w_full()
        .h(px(ROW_HEIGHT))
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_13)
        .when(selected, |this| this.bg(theme.sel))
        .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
        .on_mouse_move(cx.listener(move |this, _, _window, cx| {
            if this.selected != ix {
                this.selected = ix;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.activate_row(ix, window, cx);
        }));

    let Some(m) = ix.checked_sub(1).and_then(|i| picker.matches.get(i)) else {
        let label = match &picker.host {
            None => t!("overlay-folder-picker-open-local"),
            Some(host) if host_path(&picker.text).is_some() => {
                t!("overlay-folder-picker-open-remote", host = host)
            }
            Some(host) => t!("overlay-folder-picker-type-remote", host = host),
        };
        return base
            .child(enter_icon(theme.fg_dim, px(14.0)))
            .child(div().text_color(theme.fg_strong).child(label))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(short_path(&picker.dir)),
            )
            .into_any_element();
    };
    let Some(entry) = picker.entries().get(m.index) else {
        return base.into_any_element();
    };
    let icon: AnyElement = if entry.is_dir {
        folder_icon(theme.accent_text, px(14.0)).into_any_element()
    } else {
        file_text_icon(theme.fg_faint, px(14.0)).into_any_element()
    };
    base.child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(if entry.is_dir {
                    theme.fg_strong
                } else {
                    theme.fg_dim
                })
                .child(highlighted_text(entry.name.clone(), &m.highlights, theme)),
        )
        .into_any_element()
}

pub(super) fn footer(host: bool, theme: &Theme) -> AnyElement {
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
        .child(hint("↑↓", t!("overlay-folder-picker-footer-select")))
        .child(hint("Tab", t!("overlay-folder-picker-footer-complete")))
        .child(hint(
            "Enter",
            if host {
                t!("overlay-folder-picker-footer-open")
            } else {
                t!("overlay-folder-picker-footer-open-or-enter")
            },
        ))
        .child(hint("Esc", t!("overlay-folder-picker-footer-close")))
        .into_any_element()
}
