//! Caret-anchored `/` command/skill and `@` file completion popups built on
//! [`crate::widgets::Popover`] with colour-only fuzzy highlighting.

use std::collections::HashSet;
use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, FontWeight, HighlightStyle, Hsla, MouseButton, Pixels, SharedString,
    StyledText, WeakEntity, div, point, px, size,
};

use pled_harness_i18n::t;

use crate::icons::{file_text_icon, folder_icon, slash_icon, tool_icon};
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Chip, ChipTone, Popover, PopoverAlign, PopoverSide};

use super::Composer;
use super::logic::{RankedCommand, RankedFile};
use super::types::ComposerCommand;

const MENU_WIDTH: f32 = 460.0;
const MENU_MAX_HEIGHT: f32 = 320.0;
const POPOVER_CHROME_PX: f32 = 10.0;

/// Computes window-space anchor bounds for the composer footer's Effort button; `frame` is where
/// Pled Harness's UI sits in the window (the fallback is placed inside it).
pub(super) fn compute_effort_anchor_from_footer(
    footer: Option<Bounds<Pixels>>,
    frame: Bounds<Pixels>,
    label_len: usize,
) -> Bounds<Pixels> {
    if let Some(b) = footer
        && f32::from(b.size.width) > 0.0
        && f32::from(b.size.height) > 0.0
    {
        let effort_right = f32::from(b.right()) - 6.0 - 28.0 - 6.0;
        let btn_w = (16.0 + (label_len as f32) * 8.0).clamp(48.0, 96.0);
        let effort_top = f32::from(b.top()) + 5.0;
        return Bounds::new(
            point(px((effort_right - btn_w).max(8.0)), px(effort_top)),
            size(px(btn_w), px(26.0)),
        );
    }
    Bounds::new(
        point(
            frame.origin.x + (frame.size.width - px(320.0)).max(px(40.0)) * 0.5,
            frame.origin.y + frame.size.height - px(96.0),
        ),
        size(px(100.0), px(28.0)),
    )
}

/// Snapshot of the currently active completion menu rendered inside [`Popover`].
pub(super) enum ActiveMenuSnapshot {
    Slash {
        rows: Vec<SlashRowView>,
        selected: usize,
    },
    Mention {
        rows: Vec<MentionRowView>,
        selected: usize,
        /// The project index is still being walked: an empty list means "wait", not "no match".
        indexing: bool,
    },
}

pub(super) struct SlashRowView {
    pub(super) index: usize,
    pub(super) name: String,
    pub(super) usage_args: Option<String>,
    pub(super) help: String,
    pub(super) is_skill: bool,
    pub(super) name_highlights: Vec<Range<usize>>,
}

pub(super) struct MentionRowView {
    pub(super) index: usize,
    pub(super) base_name: String,
    pub(super) parent_dir: String,
    pub(super) is_dir: bool,
    pub(super) changed: bool,
    pub(super) base_highlights: Vec<Range<usize>>,
    pub(super) parent_highlights: Vec<Range<usize>>,
}

pub(super) fn build_slash_snapshot(
    commands: &[ComposerCommand],
    ranked: &[RankedCommand],
    selected: usize,
) -> ActiveMenuSnapshot {
    let rows = ranked
        .iter()
        .enumerate()
        .filter_map(|(row_ix, item)| {
            let cmd = commands.get(item.index)?;
            let name = &cmd.name;
            let prefix = format!("/{name}");
            let usage_args = cmd
                .usage
                .trim()
                .strip_prefix(&prefix)
                .map(str::trim)
                .filter(|rest| !rest.is_empty())
                .map(ToOwned::to_owned);
            Some(SlashRowView {
                index: row_ix,
                name: cmd.name.clone(),
                usage_args,
                help: cmd.help.clone(),
                is_skill: cmd.is_skill,
                name_highlights: item.name_highlights.clone(),
            })
        })
        .collect();
    ActiveMenuSnapshot::Slash { rows, selected }
}

pub(super) fn build_mention_snapshot(
    ranked: &[RankedFile],
    changed_files: &HashSet<String>,
    selected: usize,
    indexing: bool,
) -> ActiveMenuSnapshot {
    let rows = ranked
        .iter()
        .enumerate()
        .map(|(row_ix, item)| MentionRowView {
            index: row_ix,
            base_name: item.base_name.clone(),
            parent_dir: item.parent_dir.clone(),
            is_dir: item.candidate.is_dir,
            changed: changed_files.contains(&item.candidate.path),
            base_highlights: item.base_highlights.clone(),
            parent_highlights: item.parent_highlights.clone(),
        })
        .collect();
    ActiveMenuSnapshot::Mention {
        rows,
        selected,
        indexing,
    }
}

/// Renders the completion [`Popover`] anchored above the composer card border
/// (`left: 0; right: 0; bottom: calc(100% + 6px)` per mockup, keeping focus in the input).
pub(super) fn render_completion_popover(
    entity_id: gpui::EntityId,
    card_anchor: Option<Bounds<Pixels>>,
    card_width: Option<Pixels>,
    snapshot: Option<ActiveMenuSnapshot>,
    weak: WeakEntity<Composer>,
) -> Popover {
    let is_open = snapshot.is_some() && card_anchor.is_some();
    let anchor = card_anchor.unwrap_or_default();
    let body_width = card_width
        .map(|w| px((f32::from(w) - POPOVER_CHROME_PX).max(200.0)))
        .unwrap_or_else(|| px(MENU_WIDTH));
    let weak_close = weak.clone();

    Popover::new(
        ("composer-menu-popover", entity_id),
        anchor,
        move |_window, cx| {
            let theme = cx.theme().clone();
            let Some(menu) = snapshot else {
                return div().into_any_element();
            };
            match menu {
                ActiveMenuSnapshot::Slash { rows, selected } => {
                    render_slash_menu(&rows, selected, body_width, &theme, &weak)
                }
                ActiveMenuSnapshot::Mention {
                    rows,
                    selected,
                    indexing,
                } => render_mention_menu(&rows, selected, indexing, body_width, &theme, &weak),
            }
        },
    )
    .open(is_open)
    .preferred_side(PopoverSide::Top)
    .preferred_align(PopoverAlign::Start)
    .offset(px(6.0))
    .focus_on_open(false)
    .on_close(move |_window, cx| {
        if let Some(entity) = weak_close.upgrade() {
            entity.update(cx, |composer, cx| {
                composer.dismiss_active_menu(cx);
            });
        }
    })
}

fn render_menu_shell(
    title: String,
    hint: String,
    empty_text: String,
    body_width: Pixels,
    rows: Vec<AnyElement>,
    theme: &Theme,
) -> AnyElement {
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .h(px(26.0))
        .px(theme.spacing.s8)
        .text_size(theme.font_sizes.fs_11)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(title),
        )
        .child(div().flex_1())
        .child(div().text_color(theme.fg_faint).child(hint));

    let body: AnyElement = if rows.is_empty() {
        div()
            .p(theme.spacing.s8)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .child(empty_text)
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .children(rows)
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .w(body_width)
        .max_h(px(MENU_MAX_HEIGHT))
        .overflow_hidden()
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_slash_menu(
    rows: &[SlashRowView],
    selected: usize,
    body_width: Pixels,
    theme: &Theme,
    weak: &WeakEntity<Composer>,
) -> AnyElement {
    let elements: Vec<AnyElement> = rows
        .iter()
        .map(|row| {
            let ix = row.index;
            let active = ix == selected;
            let weak_pick = weak.clone();
            let weak_hover = weak.clone();

            let icon: AnyElement = if row.is_skill {
                tool_icon(theme.fg_dim, px(15.0)).into_any_element()
            } else {
                slash_icon(theme.fg_dim, px(15.0)).into_any_element()
            };

            let name = &row.name;
            let slash_text = format!("/{name}");
            let shifted_ranges: Vec<Range<usize>> = row
                .name_highlights
                .iter()
                .map(|r| (r.start + 1)..(r.end + 1))
                .collect();

            div()
                .id(("composer-slash-row", ix))
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_h(theme.components.menu.height_lg)
                .px(theme.components.menu.pad_x)
                .rounded(theme.components.menu.radius)
                .cursor_pointer()
                .when(active, |this| this.bg(theme.sel))
                .when(!active, |this| this.hover(|s| s.bg(theme.hover)))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(entity) = weak_pick.upgrade() {
                        entity.update(cx, |composer, cx| {
                            composer.accept_menu_item(ix, false, window, cx);
                        });
                    }
                })
                .on_mouse_move(move |_, _window, cx| {
                    if let Some(entity) = weak_hover.upgrade() {
                        entity.update(cx, |composer, cx| {
                            composer.set_menu_selection(ix, cx);
                        });
                    }
                })
                .child(icon)
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_strong)
                        .child(color_only_highlighted(
                            slash_text,
                            &shifted_ranges,
                            theme.accent_text,
                        )),
                )
                .when_some(row.usage_args.as_ref(), |this, args| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(args.clone()),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(row.help.clone()),
                )
                .when(row.is_skill, |this| {
                    this.child(Chip::new(t!("composer-menu-chip-skill")).tone(ChipTone::Neutral))
                })
                .into_any_element()
        })
        .collect();

    render_menu_shell(
        t!("composer-menu-commands-title"),
        t!("composer-menu-commands-hint"),
        t!("composer-menu-commands-empty"),
        body_width,
        elements,
        theme,
    )
}

fn render_mention_menu(
    rows: &[MentionRowView],
    selected: usize,
    indexing: bool,
    body_width: Pixels,
    theme: &Theme,
    weak: &WeakEntity<Composer>,
) -> AnyElement {
    let elements: Vec<AnyElement> = rows
        .iter()
        .map(|row| {
            let ix = row.index;
            let active = ix == selected;
            let weak_pick = weak.clone();
            let weak_hover = weak.clone();

            let icon: AnyElement = if row.is_dir {
                folder_icon(theme.fg_dim, px(15.0)).into_any_element()
            } else {
                file_text_icon(theme.fg_dim, px(15.0)).into_any_element()
            };

            div()
                .id(("composer-mention-row", ix))
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_h(theme.components.menu.height_lg)
                .px(theme.components.menu.pad_x)
                .rounded(theme.components.menu.radius)
                .cursor_pointer()
                .when(active, |this| this.bg(theme.sel))
                .when(!active, |this| this.hover(|s| s.bg(theme.hover)))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(entity) = weak_pick.upgrade() {
                        entity.update(cx, |composer, cx| {
                            composer.accept_menu_item(ix, false, window, cx);
                        });
                    }
                })
                .on_mouse_move(move |_, _window, cx| {
                    if let Some(entity) = weak_hover.upgrade() {
                        entity.update(cx, |composer, cx| {
                            composer.set_menu_selection(ix, cx);
                        });
                    }
                })
                .child(icon)
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_strong)
                        .child(color_only_highlighted(
                            row.base_name.clone(),
                            &row.base_highlights,
                            theme.accent_text,
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_faint)
                        .child(color_only_highlighted(
                            row.parent_dir.clone(),
                            &row.parent_highlights,
                            theme.accent_text,
                        )),
                )
                .when(row.changed, |this| {
                    this.child(Chip::new(t!("composer-menu-chip-changed")).tone(ChipTone::Yellow))
                })
                .into_any_element()
        })
        .collect();

    render_menu_shell(
        t!("composer-menu-files-title"),
        t!("composer-menu-files-hint"),
        if indexing {
            t!("composer-menu-files-indexing")
        } else {
            t!("composer-menu-files-empty")
        },
        body_width,
        elements,
        theme,
    )
}

/// Colour-only fuzzy match highlight (no bold, no underline, no width or metric changes).
fn color_only_highlighted(
    text: impl Into<SharedString>,
    ranges: &[Range<usize>],
    accent_color: Hsla,
) -> AnyElement {
    let text = text.into();
    let clean = crate::overlays::common::sanitize_highlight_ranges(text.as_ref(), ranges);
    if clean.is_empty() {
        return div().min_w_0().truncate().child(text).into_any_element();
    }
    let highlight = HighlightStyle {
        color: Some(accent_color),
        ..HighlightStyle::default()
    };
    let styled = StyledText::new(text).with_highlights(clean.into_iter().map(|r| (r, highlight)));
    div().min_w_0().truncate().child(styled).into_any_element()
}
