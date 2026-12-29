//! Setting row, control widgets (`Switch`, `SegmentedControl`, `Popover` select,
//! `InlineInput`, locked display, action button), and match-highlight helper for [`super::SettingsView`].

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, ElementId, HighlightStyle, MouseButton, ScrollHandle,
    SharedString, StyledText, UnderlineStyle, Window, div, px, transparent_black,
};
use pled_harness_app::settings_catalog::{self, Row};
use pled_harness_config::registry::{self, ApplyMode, SettingEntry};
use pled_harness_config::toml;
use pled_harness_i18n::t;

use crate::icons::{check_icon, chevron_icon, lock_icon};
use crate::theme::Theme;
use crate::widgets::{
    Button, Chip, ChipTone, ErrorText, Popover, PopoverAlign, PopoverSide, Scrollbar,
    SegmentedControl, SegmentedOption, Switch,
};

use super::settings::SettingsView;
use super::settings_dynamic::{SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::{
    ResetSlot, SelectOptionItem, SettingControlKind, classify_control, format_display_value,
    is_setting_modified, reset_slot, resolve_setting_lock,
};
use super::settings_search::RankedSettingHit;

pub(super) struct SettingRowOpts<'a> {
    pub(super) show_tab: bool,
    pub(super) hide_key: bool,
    pub(super) hit: Option<&'a RankedSettingHit>,
}

/// Renders text containing `` `code` `` spans using monospace styling and
/// subtle surface highlight without literal markdown backticks.
pub(super) fn render_inline_code_text(text: &str, theme: &Theme) -> gpui::AnyElement {
    if !text.contains('`') {
        return text.to_owned().into_any_element();
    }
    let mut rendered = String::with_capacity(text.len());
    let mut highlights: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = Vec::new();
    let code_style = gpui::HighlightStyle {
        color: Some(theme.fg),
        background_color: Some(theme.surface_2),
        ..Default::default()
    };
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        rendered.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('`') {
            let start = rendered.len();
            rendered.push_str(&after_open[..close]);
            let end = rendered.len();
            if end > start {
                highlights.push((start..end, code_style));
            }
            rest = &after_open[close + 1..];
        } else {
            rendered.push('`');
            rest = after_open;
        }
    }
    rendered.push_str(rest);
    gpui::StyledText::new(rendered)
        .with_highlights(highlights)
        .into_any_element()
}

pub(super) fn render_setting_row(
    view: &mut SettingsView,
    row: Row,
    opts: SettingRowOpts<'_>,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let SettingRowOpts {
        show_tab,
        hide_key,
        hit,
    } = opts;
    let entry = row.entry;
    let key = entry.dotted_key;
    let raw = registry::read_value(&view.config, key).unwrap_or_default();
    let lock_reason = resolve_setting_lock(
        entry,
        &view.config,
        &view.input.locked,
        view.input.lock_env_overrides,
    );
    let is_locked = lock_reason.is_some();
    let modified = is_setting_modified(&view.config, entry);
    let select_overrides = view.input.select_options.get(key).map(Vec::as_slice);
    let control_kind = classify_control(entry, lock_reason, select_overrides);
    let row_error = view.row_errors.get(key).cloned();

    let label = settings_catalog::entry_label(entry);
    let label_el = match hit {
        Some(h) if !h.label_highlights.is_empty() => {
            highlighted_text(&label, &h.label_highlights, theme)
        }
        _ => div().min_w_0().truncate().child(label).into_any_element(),
    };

    let key_el = match hit {
        Some(h) if !h.key_highlights.is_empty() => highlighted_text(key, &h.key_highlights, theme),
        _ => div().min_w_0().truncate().child(key).into_any_element(),
    };

    let apply_badge = match entry.apply {
        ApplyMode::Immediate => None,
        ApplyMode::NextTurn | ApplyMode::Restart => {
            Some(settings_catalog::apply_label(entry.apply))
        }
    };

    let slot = reset_slot(&control_kind, modified);
    let control_el = render_control(view, entry, &raw, control_kind, window, theme, cx);

    let reset_el = (slot != ResetSlot::Absent).then(|| {
        let button = Button::new((ElementId::from("settings-reset"), key), t!("common-reset"))
            .ghost()
            .small()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.reset_setting(key, window, cx);
            }));
        // A hidden element still lays out (keeps its width) but paints and hit-tests nothing.
        div()
            .when(slot == ResetSlot::Reserved, |d| d.invisible())
            .child(button)
    });

    let jump_tab = row.tab;
    let prefix = show_tab.then(|| {
        div()
            .id((ElementId::from("settings-hit-jump"), key))
            .cursor_pointer()
            .hover(|s| s.text_color(theme.accent_text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.jump_to_target(jump_tab, SettingsFocusTarget::Static(key), window, cx);
            }))
            .child(format!(
                "{} · {} · ",
                settings_catalog::tab_label(row.tab),
                settings_catalog::group_name(row.group)
            ))
    });
    let suffix = modified.then(|| {
        format!(
            " · {}",
            t!(
                "settings-row-default",
                value = format_display_value(entry, entry.default_value)
            )
        )
    });

    let row_style = &theme.components.settings_row;
    let content = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .py(row_style.pad_y)
        .border_b(row_style.border_width)
        .border_color(row_style.border_color)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(row_style.gap)
                .gap_y(theme.spacing.s8)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(220.0))
                        .gap(theme.spacing.s2)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s6)
                                .text_size(theme.font_sizes.fs_13)
                                .text_color(theme.fg_strong)
                                .child(label_el)
                                .when(modified && !is_locked, |this| {
                                    this.child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .bg(theme.yellow)
                                            .flex_shrink_0(),
                                    )
                                })
                                .when_some(apply_badge, |this, badge| {
                                    this.child(Chip::new(badge).tone(ChipTone::Neutral))
                                }),
                        )
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_dim)
                                .child(render_inline_code_text(
                                    &settings_catalog::entry_summary(entry),
                                    theme,
                                )),
                        )
                        .when_some(settings_catalog::entry_detail(entry), |this, detail| {
                            this.child(
                                div()
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(render_inline_code_text(&detail, theme)),
                            )
                        })
                        .when(!hide_key || show_tab, |this| {
                            this.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .flex_wrap()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .children(prefix)
                                    .when(!hide_key, |d| d.child(key_el))
                                    .children(suffix),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_shrink_0()
                        .gap(theme.spacing.s6)
                        .child(control_el)
                        .children(reset_el),
                ),
        )
        .when_some(row_error, |this, err| {
            this.child(
                ErrorText::new((ElementId::from("settings-row-err"), key), &err)
                    .color(theme.red)
                    .text_size(theme.font_sizes.fs_12),
            )
        })
        .into_any_element();

    if show_tab {
        content
    } else {
        decorate_focus_target(content, SettingsFocusTarget::Static(key), view, theme, cx)
    }
}

fn render_control(
    view: &mut SettingsView,
    entry: &'static SettingEntry,
    raw: &str,
    control: SettingControlKind,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let key = entry.dotted_key;
    match control {
        SettingControlKind::Bool => {
            let checked = raw == "true";
            let weak = cx.weak_entity();
            Switch::new((ElementId::from("settings-switch"), key), checked)
                .on_change(move |next, _window, cx| {
                    if let Some(view) = weak.upgrade() {
                        view.update(cx, |this, cx| {
                            this.commit_value(key, toml::Value::Boolean(next), cx);
                        });
                    }
                })
                .into_any_element()
        }
        SettingControlKind::Segmented { options } => {
            let seg_options: Vec<SegmentedOption<String>> = options
                .into_iter()
                .map(|o| SegmentedOption::new(o.value.to_string(), o.label))
                .collect();
            SegmentedControl::new(
                (ElementId::from("settings-seg"), key),
                seg_options,
                raw.to_owned(),
            )
            .on_change(cx.listener(move |this, next: &String, _window, cx| {
                this.commit_value(key, toml::Value::String(next.clone()), cx);
            }))
            .into_any_element()
        }
        SettingControlKind::Select { options } => {
            let is_open = view.open_select_key == Some(key);
            let active_label = options
                .iter()
                .find(|o| o.value.as_ref() == raw)
                .map(|o| o.label.clone())
                .unwrap_or_else(|| SharedString::from(format_display_value(entry, raw)));
            let bounds_map = view.select_bounds.clone();
            let focus_shadow = theme.focus_ring_shadow();

            div()
                .on_children_prepainted(move |children_bounds, _window, _cx| {
                    if let Some(bounds) = children_bounds.first().copied() {
                        bounds_map.borrow_mut().insert(key, bounds);
                    }
                })
                .child(
                    div()
                        .id((ElementId::from("settings-select"), key))
                        .focusable()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(theme.spacing.s8)
                        .min_w(px(184.0))
                        .h(theme.components.input.height)
                        .px(theme.components.input.pad_x)
                        .rounded(theme.components.input.radius)
                        .border(theme.components.input.border_width)
                        .border_color(if is_open {
                            theme.focus
                        } else {
                            theme.line_strong
                        })
                        .bg(theme.components.input.bg)
                        .text_size(theme.components.input.font_size)
                        .text_color(theme.fg)
                        .hover(|s| s.bg(theme.hover))
                        .focus_visible(|s| s.shadow(vec![focus_shadow]))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.toggle_select_popover(key, cx);
                        }))
                        .child(div().min_w_0().truncate().child(active_label))
                        .child(chevron_icon(is_open, theme.fg_dim, px(12.0))),
                )
                .into_any_element()
        }
        SettingControlKind::SelectOrText { .. } => {
            let input = view.ensure_text_input(entry, raw, window, cx);
            let dirty = input.read(cx).text() != raw;
            let is_open = view.open_select_key == Some(key);
            let bounds_map = view.select_bounds.clone();
            let focus_shadow = theme.focus_ring_shadow();
            let trigger = div()
                .on_children_prepainted(move |children_bounds, _window, _cx| {
                    if let Some(bounds) = children_bounds.first().copied() {
                        bounds_map.borrow_mut().insert(key, bounds);
                    }
                })
                .child(
                    div()
                        .id((ElementId::from("settings-select"), key))
                        .focusable()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.components.input.height)
                        .rounded(theme.components.input.radius)
                        .border(theme.components.input.border_width)
                        .border_color(if is_open {
                            theme.focus
                        } else {
                            theme.line_strong
                        })
                        .bg(theme.components.input.bg)
                        .hover(|s| s.bg(theme.hover))
                        .focus_visible(|s| s.shadow(vec![focus_shadow]))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.toggle_select_popover(key, cx);
                        }))
                        .child(chevron_icon(is_open, theme.fg_dim, px(12.0))),
                );
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .child(div().w(px(200.0)).child(input))
                .child(trigger)
                .when(dirty, |this| {
                    this.child(
                        Button::new((ElementId::from("settings-apply"), key), t!("common-apply"))
                            .primary()
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.commit_text_input(key, window, cx);
                            })),
                    )
                })
                .into_any_element()
        }
        SettingControlKind::Text => {
            let input = view.ensure_text_input(entry, raw, window, cx);
            let dirty = input.read(cx).text() != raw;
            let width = match entry.kind {
                pled_harness_config::registry::SettingKind::Integer { .. }
                | pled_harness_config::registry::SettingKind::Float { .. } => px(108.0),
                pled_harness_config::registry::SettingKind::String
                | pled_harness_config::registry::SettingKind::Bool
                | pled_harness_config::registry::SettingKind::Enum { .. } => px(210.0),
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .child(div().w(width).child(input))
                .when(dirty, |this| {
                    this.child(
                        Button::new((ElementId::from("settings-apply"), key), t!("common-apply"))
                            .primary()
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.commit_text_input(key, window, cx);
                            })),
                    )
                })
                .into_any_element()
        }
        SettingControlKind::Locked { reason } => {
            let display = format_display_value(entry, raw);
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(lock_icon(theme.fg_dim, px(13.0)))
                        .child(display),
                )
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(reason),
                )
                .into_any_element()
        }
    }
}

pub(super) fn render_select_popover(
    key: &'static str,
    anchor: Bounds<gpui::Pixels>,
    options: Vec<SelectOptionItem>,
    current_raw: String,
    scroll: ScrollHandle,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let items: Vec<AnyElement> = options
        .into_iter()
        .enumerate()
        .map(|(ix, opt)| {
            let active = opt.value.as_ref() == current_raw;
            let next_val = opt.value.to_string();
            div()
                .id(("settings-pop-opt", ix))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .min_h(theme.components.menu.height)
                .px(theme.components.menu.pad_x)
                .rounded(theme.components.menu.radius)
                .bg(if active {
                    theme.sel
                } else {
                    transparent_black()
                })
                .text_size(theme.font_sizes.fs_12)
                .text_color(if active { theme.fg_strong } else { theme.fg })
                .when(!active, |this| this.hover(|s| s.bg(theme.hover)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.commit_select_option(key, next_val.clone(), window, cx);
                }))
                .child(div().min_w_0().truncate().child(opt.label))
                .when(active, |this| {
                    this.child(check_icon(theme.accent_text, px(13.0)))
                })
                .into_any_element()
        })
        .collect();

    let body = div()
        .relative()
        .w(px(210.0))
        .max_h(px(260.0))
        .child(
            div()
                .id((ElementId::from("settings-pop-scroll"), key))
                .w_full()
                .max_h(px(260.0))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(items),
        )
        .child(Scrollbar::vertical(
            (ElementId::from("settings-pop-sb"), key),
            scroll,
        ));

    let weak = cx.weak_entity();
    Popover::new(
        (ElementId::from("settings-select-pop"), key),
        anchor,
        move |_, _| body,
    )
    .open(true)
    .preferred_side(PopoverSide::Bottom)
    .preferred_align(PopoverAlign::End)
    .offset(px(4.0))
    .padding(theme.spacing.s4)
    .priority(12)
    .ignore_anchor_mouse_down_out(true)
    .on_close(move |_window, cx| {
        if let Some(view) = weak.upgrade() {
            view.update(cx, |this, cx| this.close_select_popover(cx));
        }
    })
    .into_any_element()
}

pub(super) fn highlighted_text(text: &str, ranges: &[Range<usize>], theme: &Theme) -> AnyElement {
    let clean = crate::overlays::common::sanitize_highlight_ranges(text, ranges);
    if clean.is_empty() {
        return div()
            .min_w_0()
            .truncate()
            .child(text.to_owned())
            .into_any_element();
    }
    let highlight = HighlightStyle {
        color: Some(theme.accent_text),
        underline: Some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(theme.accent_text),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let styled =
        StyledText::new(text.to_owned()).with_highlights(clean.into_iter().map(|r| (r, highlight)));
    div().min_w_0().truncate().child(styled).into_any_element()
}
