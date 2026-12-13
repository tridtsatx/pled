//! Settings › Disk: what Pled Harness occupies, by part — a stacked bar, its legend, a list
//! sorted by size, the free space, and the two clean-ups (each behind a second press).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, div, px, relative};
use pled_harness_i18n::t;
use pled_harness_types::{DiskCategory, DiskUsage};

use crate::theme::{Theme, mix};
use crate::widgets::{Button, SegmentedControl, SegmentedOption};

use super::settings::SettingsView;
use super::settings_disk_logic::{
    DiskAction, DiskSort, bar_fractions, category_label, color_index, files_text, free_line,
    partial_hint, reclaimable, scanned_line, shorten_path, size_text, sorted, total_line,
};
use super::settings_logic::SettingsAction;
use super::settings_network::card;
use super::settings_remote_logic::not_loaded;
use super::settings_sections::section_heading;
use super::settings_update::{hint, line};

/// Narrowest bar width the slices are computed for, before the real one is measured.
const BAR_FALLBACK_PX: f32 = 240.0;

/// Disk page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct DiskPageState {
    /// `Request::DiskUsage` was sent by this view (once per view).
    requested: bool,
    /// A scan or action is out and its answer has not arrived.
    loading: bool,
    sort: DiskSort,
    /// A clean-up was pressed once: the next press confirms it.
    armed: Option<DiskAction>,
    /// Bar width in pixels, measured while painting.
    bar_width_px: Rc<Cell<f32>>,
}

impl DiskPageState {
    /// A new report replaces the old one: the wait is over and a pending confirm is stale.
    pub(super) fn on_input(&mut self, before: Option<&DiskUsage>, after: Option<&DiskUsage>) {
        if before != after {
            self.loading = false;
            self.armed = None;
        }
    }
}

impl SettingsView {
    /// Asks the daemon to measure, once per view: the numbers move, so an old report is
    /// shown only until the fresh one lands.
    pub(super) fn request_disk_once(&mut self, cx: &mut Context<Self>) {
        if self.disk.requested {
            return;
        }
        self.disk.requested = true;
        self.disk.loading = true;
        self.emit_action(SettingsAction::DiskRefresh, cx);
    }
}

/// A category's colour: its wire position picks the tint, so it stays put as sizes move.
fn disk_color(index: usize, theme: &Theme) -> Hsla {
    let (tint, strength) = match index {
        0 => (theme.fg_dim, 0.55),
        1 => (theme.accent, 0.85),
        2 => (theme.violet, 0.70),
        3 => (theme.cyan, 0.65),
        4 => (theme.yellow, 0.70),
        5 => (theme.green, 0.65),
        6 => (theme.green, 0.35),
        7 => (theme.yellow, 0.35),
        8 => (theme.cyan, 0.35),
        9 => (theme.violet, 0.40),
        10 => (theme.accent, 0.40),
        11 => (theme.fg_dim, 0.35),
        _ => (theme.fg_dim, 0.20),
    };
    mix(theme.bg, tint, strength)
}

fn swatch(color: Hsla, theme: &Theme) -> gpui::Div {
    div()
        .size(px(10.0))
        .flex_shrink_0()
        .rounded(theme.radii.xs)
        .bg(color)
}

fn render_bar(view: &SettingsView, shown: &[&DiskCategory], theme: &Theme) -> AnyElement {
    let cell = view.disk.bar_width_px.clone();
    let width = match cell.get() {
        w if w > 1.0 => w,
        _ => BAR_FALLBACK_PX,
    };
    let fractions = bar_fractions(shown, width);
    let last = fractions.len().saturating_sub(1);
    let segments = shown
        .iter()
        .zip(&fractions)
        .enumerate()
        .map(|(ix, (c, frac))| {
            div()
                .h_full()
                .w(relative(*frac))
                .bg(disk_color(color_index(&c.id), theme))
                .when(ix == 0, |this| {
                    this.rounded_tl(theme.radii.sm).rounded_bl(theme.radii.sm)
                })
                .when(ix == last, |this| {
                    this.rounded_tr(theme.radii.sm).rounded_br(theme.radii.sm)
                })
                .when(ix != last, |this| {
                    this.border_r(theme.borders.thin).border_color(theme.bg)
                })
        });
    div()
        .on_children_prepainted(move |children, window, _cx| {
            if let Some(bounds) = children.first() {
                let w = f32::from(bounds.size.width);
                if w > 1.0 && (cell.get() - w).abs() > 2.0 {
                    cell.set(w);
                    window.on_next_frame(|window, _cx| window.refresh());
                }
            }
        })
        .child(
            div()
                .w_full()
                .h(px(28.0))
                .rounded(theme.radii.sm)
                .bg(theme.surface)
                .overflow_hidden()
                .flex()
                .flex_row()
                .children(segments),
        )
        .into_any_element()
}

/// One swatch and a name; the legend wraps, so at a small width it grows taller instead
/// of overlapping.
fn render_legend(shown: &[&DiskCategory], theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(theme.spacing.s16)
        .gap_y(theme.spacing.s4)
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .children(shown.iter().map(|c| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .whitespace_nowrap()
                .child(swatch(disk_color(color_index(&c.id), theme), theme))
                .child(category_label(c))
        }))
        .into_any_element()
}

fn render_row(
    category: &DiskCategory,
    home: Option<&str>,
    top_border: bool,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(40.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .when(top_border, |this| {
            this.border_t(theme.borders.thin).border_color(theme.line)
        })
        .child(swatch(disk_color(color_index(&category.id), theme), theme))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(1.0))
                .child(
                    div()
                        .truncate()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(category_label(category)),
                )
                .when(!category.path.is_empty(), |this| {
                    this.child(
                        div()
                            .truncate()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(shorten_path(&category.path, home)),
                    )
                }),
        )
        .child(
            div()
                .w(px(88.0))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(size_text(category.bytes, category.partial)),
        )
        .child(
            div()
                .w(px(96.0))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(files_text(category.files, category.partial)),
        )
        .into_any_element()
}

fn render_list(
    view: &SettingsView,
    shown: &[&DiskCategory],
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    // This computer's home says nothing about the host's paths: shown in full there.
    let home = match view.input.remote_host {
        Some(_) => None,
        None => std::env::var("HOME").ok(),
    };
    let options: Vec<SegmentedOption<DiskSort>> = DiskSort::ALL
        .into_iter()
        .map(|sort| SegmentedOption::new(sort, sort.label()))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-disk-parts-heading", count = shown.len())),
                )
                .child(
                    SegmentedControl::new(("disk-sort", entity_id), options, view.disk.sort)
                        .on_change(cx.listener(|this, next, _window, cx| {
                            this.disk.sort = *next;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .border(theme.borders.thin)
                .border_color(theme.line)
                .rounded(theme.radii.md)
                .overflow_hidden()
                .children(
                    shown
                        .iter()
                        .enumerate()
                        .map(|(ix, category)| render_row(category, home.as_deref(), ix > 0, theme)),
                ),
        )
        .into_any_element()
}

fn action_button(
    id: &'static str,
    action: DiskAction,
    usage: &DiskUsage,
    view: &SettingsView,
    cx: &mut Context<SettingsView>,
) -> Button {
    let armed = view.disk.armed == Some(action);
    let freeable = reclaimable(usage, action);
    // The host's daemon refuses clean-ups from a paired device.
    let refused = view.input.remote_host.is_some();
    let button = Button::new(
        id,
        if armed {
            action.confirm_label()
        } else {
            action.label(freeable)
        },
    )
    .small()
    .disabled(refused || (freeable == 0 && !armed))
    .on_click(cx.listener(move |this, _, _window, cx| {
        if this.disk.armed == Some(action) {
            this.disk.armed = None;
            this.disk.loading = true;
            this.emit_action(
                match action {
                    DiskAction::ClearCache => SettingsAction::DiskClearCache,
                    DiskAction::DeleteOldLogs => SettingsAction::DiskDeleteOldLogs,
                },
                cx,
            );
        } else {
            this.disk.armed = Some(action);
        }
        cx.notify();
    }));
    if armed { button.danger() } else { button }
}

fn render_actions(
    view: &SettingsView,
    usage: &DiskUsage,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let armed = view.disk.armed;
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(theme.spacing.s6)
                .child(
                    Button::new("settings-disk-refresh", t!("settings-disk-button-refresh"))
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.disk.armed = None;
                            this.disk.loading = true;
                            this.emit_action(SettingsAction::DiskRefresh, cx);
                            cx.notify();
                        })),
                )
                .child(action_button(
                    "settings-disk-clear-cache",
                    DiskAction::ClearCache,
                    usage,
                    view,
                    cx,
                ))
                .child(action_button(
                    "settings-disk-delete-logs",
                    DiskAction::DeleteOldLogs,
                    usage,
                    view,
                    cx,
                ))
                .when(armed.is_some(), |row| {
                    row.child(
                        Button::new("settings-disk-cancel", t!("settings-disk-button-cancel"))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.disk.armed = None;
                                cx.notify();
                            })),
                    )
                }),
        )
        .when_some(armed, |this, action| {
            this.child(hint(action.warning(), theme))
        })
        .when_some(usage.message.clone(), |this, message| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_strong)
                    .child(message),
            )
        })
        .into_any_element()
}

/// The disk card.
pub(super) fn render_disk_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let Some(usage) = view.input.disk_usage.as_deref() else {
        return card(theme)
            .child(section_heading(&t!("settings-disk-heading"), theme))
            .child(hint(
                if view.disk.loading {
                    t!("settings-disk-scanning")
                } else {
                    not_loaded()
                },
                theme,
            ))
            .into_any_element();
    };
    let shown = sorted(usage, view.disk.sort);
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    let scanned = if view.disk.loading {
        t!("settings-disk-scanning")
    } else {
        scanned_line(usage, now_ms)
    };
    card(theme)
        .child(section_heading(&t!("settings-disk-heading"), theme))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s6)
                .child(line(
                    &t!("settings-disk-label-total"),
                    total_line(usage),
                    theme,
                ))
                .when_some(free_line(usage), |this, free| {
                    this.child(line(&t!("settings-disk-label-free"), free, theme))
                })
                .child(hint(scanned, theme)),
        )
        .when(shown.is_empty(), |this| {
            this.child(hint(t!("settings-disk-empty"), theme))
        })
        .when(!shown.is_empty(), |this| {
            this.child(render_bar(view, &shown, theme))
                .child(render_legend(&shown, theme))
                .child(render_list(view, &shown, theme, cx))
        })
        .when_some(partial_hint(usage), |this, text| {
            this.child(hint(text, theme))
        })
        .child(render_actions(view, usage, theme, cx))
        .into_any_element()
}
