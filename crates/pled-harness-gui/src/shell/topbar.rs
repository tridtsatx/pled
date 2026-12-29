//! Top chrome bar (`40 px` tall) and anchored context-meter popover backed by real
//! `UsageTotals` from `pled-harness-app`.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, FontWeight, Pixels, canvas, div, px, transparent_black};
use pled_harness_types::{ModelInfo, RateWindowInfo, UsageTotals};

use crate::format::{MeterSummaryParts, format_composer_model_label, format_tokens_compact};
use crate::icons::{
    arrow_down_icon, git_branch_icon, layout_sidebar_left_icon, layout_sidebar_right_icon,
    settings_icon,
};
use crate::rate_limits::{
    bar_color_for_pct, format_compact_window, format_rate_utilization_pct,
    rate_utilization_fraction, tightest_window_for_model,
};
use crate::theme::ActiveTheme as _;
use crate::views::empty_session::derive_project_name;
use crate::widgets::{Chip, ChipTone, IconButton, Spoiler, spoiler_seed, spoiler_width_px};

use super::UiCallback;
pub use super::context_popover::render_context_popover;
use super::layout::DockLayout;

/// Callbacks wired from [`super::Shell`] into the topbar.
pub struct TopBarActions {
    pub on_toggle_sidebar: UiCallback,
    pub on_toggle_rail: UiCallback,
    pub on_toggle_context_popover: UiCallback,
    pub on_open_settings: UiCallback,
    /// Opens Settings › Updates (the update chip).
    pub on_open_updates: UiCallback,
}

/// Snapshot rendered inside the 40 px topbar.
pub struct TopBarModel<'a> {
    pub project: Option<String>,
    pub title: String,
    pub git_branch: Option<&'a str>,
    pub git_dirty: Option<bool>,
    pub usage: &'a UsageTotals,
    pub model_label: Option<String>,
    pub layout: DockLayout,
    pub show_rail_toggle: bool,
    pub context_popover_open: bool,
    pub meter_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Output speed (`"85 tok/s"`), see `usage_meters::topbar_tps`.
    pub tps: Option<String>,
    /// The active provider's subscription windows; the tightest one for `active_model_id` is shown.
    pub rate_limits: &'a [RateWindowInfo],
    /// Active session model ID used to pick the matching quota pool for `rate_limits`.
    pub active_model_id: Option<&'a str>,
    /// `Update 1.2.0`: a newer release exists (or one was just installed). `None` hides the chip.
    pub update_chip: Option<String>,
    /// Beginner Mode hides the git branch chip, context/speed meters, and rail toggle.
    pub beginner_mode: bool,
    /// When `true`, mask the session title with a static Telegram-style spoiler cloud.
    pub title_spoilered: bool,
    /// Deterministic seed for the topbar spoiler cloud.
    pub title_spoiler_seed: u64,
}

impl<'a> TopBarModel<'a> {
    /// Builds a topbar snapshot from `AppModel`'s core session metadata and usage.
    pub fn from_meta(
        meta: Option<&'a pled_harness_types::SessionMeta>,
        models: &[ModelInfo],
        usage: &'a UsageTotals,
        layout: DockLayout,
        context_popover_open: bool,
        meter_bounds: Rc<Cell<Bounds<Pixels>>>,
    ) -> Self {
        match meta {
            Some(meta) => Self {
                project: Some(derive_project_name(&meta.cwd)),
                title: meta.title(),
                git_branch: meta.git_branch.as_deref(),
                git_dirty: meta.git_dirty,
                usage,
                model_label: Some(format_composer_model_label(Some(&meta.model), models)),
                layout,
                show_rail_toggle: true,
                context_popover_open,
                meter_bounds,
                tps: None,
                rate_limits: &[],
                active_model_id: Some(meta.model.model.as_str()),
                update_chip: None,
                beginner_mode: false,
                title_spoilered: false,
                title_spoiler_seed: spoiler_seed(meta.id.as_str()),
            },
            None => Self {
                project: None,
                title: "pled".to_owned(),
                git_branch: None,
                git_dirty: None,
                usage,
                model_label: None,
                layout,
                show_rail_toggle: true,
                context_popover_open,
                meter_bounds,
                tps: None,
                rate_limits: &[],
                active_model_id: None,
                update_chip: None,
                beginner_mode: false,
                title_spoilered: false,
                title_spoiler_seed: 0,
            },
        }
    }
}

/// Renders the 40 px top chrome bar.
pub fn render_topbar(model: TopBarModel<'_>, actions: TopBarActions, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let sidebar_active = model.layout.sidebar_docked || model.layout.sidebar_drawer;
    let rail_active = model.layout.rail_docked;
    let on_sidebar = actions.on_toggle_sidebar;
    let on_rail = actions.on_toggle_rail;
    let on_meter = actions.on_toggle_context_popover;
    let on_settings = actions.on_open_settings;
    let on_updates = actions.on_open_updates;
    let meter_bounds = model.meter_bounds.clone();

    let ctx_pct = model.usage.context_percent();
    let elapsed_ms = (model.usage.started_at_ms > 0
        && model.usage.last_activity_ms > model.usage.started_at_ms)
        .then(|| {
            model
                .usage
                .last_activity_ms
                .saturating_sub(model.usage.started_at_ms)
        });
    let meter_parts = (!model.beginner_mode)
        .then(|| MeterSummaryParts::from_usage(model.usage, elapsed_ms, model.layout.meter_compact))
        .flatten();
    let fill_color = match ctx_pct {
        Some(p) if p >= 85 => theme.red,
        Some(p) if p >= 65 => theme.yellow,
        _ => theme.fg_dim,
    };

    div()
        .id("shell-topbar")
        .w_full()
        .h(theme.layout.topbar_h)
        .flex_shrink_0()
        .overflow_hidden()
        .px(theme.spacing.s8)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.bg)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .font_family(theme.fonts.ui.clone())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_w_0()
                .flex_1()
                .child(
                    IconButton::new(
                        "topbar-sidebar-toggle",
                        layout_sidebar_left_icon(
                            if sidebar_active {
                                theme.fg_strong
                            } else {
                                theme.fg_dim
                            },
                            px(16.0),
                        ),
                    )
                    .active(sidebar_active)
                    .on_click(move |_, window, cx| on_sidebar(window, cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .when(model.layout.show_project_crumb, |this| {
                            this.when_some(model.project.clone(), |d, proj| {
                                d.child(
                                    div()
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_dim)
                                        .whitespace_nowrap()
                                        .child(proj),
                                )
                                .child(
                                    div()
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_faint)
                                        .child("/"),
                                )
                            })
                        })
                        .child({
                            let title_chars = model.title.chars().count();
                            let title_el = div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(theme.font_sizes.fs_13)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_strong)
                                .child(model.title);
                            if model.title_spoilered {
                                let desired_w =
                                    spoiler_width_px(title_chars, model.title_spoiler_seed);
                                Spoiler::new(
                                    ("topbar-spoiler", model.title_spoiler_seed),
                                    model.title_spoiler_seed,
                                    desired_w,
                                    px(15.0),
                                    theme.fg_strong,
                                    title_el,
                                )
                                .fill_width(true)
                                .into_any_element()
                            } else {
                                title_el.into_any_element()
                            }
                        }),
                )
                .when(
                    model.layout.show_branch_chip && !model.beginner_mode,
                    |this| {
                        this.when_some(model.git_branch, |d, branch| {
                            let dirty = model.git_dirty == Some(true);
                            let label = if dirty {
                                format!("{branch} *")
                            } else {
                                branch.to_owned()
                            };
                            d.child(
                                Chip::new(label)
                                    .tone(if dirty {
                                        ChipTone::Yellow
                                    } else {
                                        ChipTone::Neutral
                                    })
                                    .mono(true)
                                    .leading(git_branch_icon(
                                        if dirty { theme.yellow } else { theme.fg_dim },
                                        px(11.0),
                                    )),
                            )
                        })
                    },
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .flex_shrink_0()
                .when_some(meter_parts, |this, parts| {
                    let pct_w = ctx_pct.unwrap_or(0).min(100) as f32;
                    let sep = || div().w(px(1.0)).h(px(12.0)).bg(theme.line_strong);
                    this.child(
                        div()
                            .id("topbar-context-meter")
                            .relative()
                            .h(theme.layout.row_h)
                            .px(theme.spacing.s8)
                            .rounded(theme.radii.sm)
                            .bg(if model.context_popover_open {
                                theme.sel
                            } else {
                                transparent_black()
                            })
                            .hover(|s| s.bg(theme.hover))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .on_click(move |_, window, cx| on_meter(window, cx))
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(6.0))
                                    .rounded(theme.radii.xs)
                                    .bg(theme.line_strong)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(px((44.0 * pct_w / 100.0).max(2.0)))
                                            .bg(fill_color),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_12)
                                    .text_color(theme.fg)
                                    .whitespace_nowrap()
                                    .child(parts.context),
                            )
                            .when_some(parts.cache_percent, |d, cache| {
                                d.child(sep()).child(
                                    div()
                                        .font_family(theme.fonts.mono.clone())
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg)
                                        .whitespace_nowrap()
                                        .child(cache),
                                )
                            })
                            .when_some(parts.cost, |d, cost| {
                                d.child(sep()).child(
                                    div()
                                        .font_family(theme.fonts.mono.clone())
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg)
                                        .whitespace_nowrap()
                                        .child(cost),
                                )
                            })
                            .when_some(parts.elapsed, |d, elapsed| {
                                d.child(sep()).child(
                                    div()
                                        .font_family(theme.fonts.mono.clone())
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_dim)
                                        .whitespace_nowrap()
                                        .child(elapsed),
                                )
                            })
                            .when(!model.layout.meter_compact, |d| {
                                d.when_some(model.tps, |d, tps| {
                                    d.child(sep()).child(
                                        div()
                                            .id("topbar-tps")
                                            .font_family(theme.fonts.mono.clone())
                                            .text_size(theme.font_sizes.fs_12)
                                            .text_color(theme.fg_dim)
                                            .whitespace_nowrap()
                                            .child(tps),
                                    )
                                })
                                .when_some(
                                    tightest_window_for_model(
                                        model.rate_limits,
                                        model.active_model_id,
                                    ),
                                    |d, window| {
                                        d.child(sep()).child(render_limit_meter(window, theme))
                                    },
                                )
                            })
                            .child(
                                canvas(
                                    move |bounds, _window, _cx| {
                                        meter_bounds.set(bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            ),
                    )
                })
                .when_some(model.update_chip, |this, label| {
                    this.child(
                        div()
                            .id("topbar-update-chip")
                            .cursor_pointer()
                            .on_click(move |_, window, cx| on_updates(window, cx))
                            .child(
                                Chip::new(label)
                                    .tone(ChipTone::Accent)
                                    .leading(arrow_down_icon(theme.accent, px(11.0))),
                            ),
                    )
                })
                .child(
                    IconButton::new("topbar-settings-btn", settings_icon(theme.fg_dim, px(14.0)))
                        .on_click(move |_, window, cx| on_settings(window, cx)),
                )
                .when(model.show_rail_toggle && !model.beginner_mode, |this| {
                    this.child(
                        IconButton::new(
                            "topbar-rail-toggle",
                            layout_sidebar_right_icon(
                                if rail_active {
                                    theme.fg_strong
                                } else {
                                    theme.fg_dim
                                },
                                px(16.0),
                            ),
                        )
                        .active(rail_active)
                        .on_click(move |_, window, cx| on_rail(window, cx)),
                    )
                }),
        )
        .into_any_element()
}

/// The tightest subscription window as a small bar and `"5h 18%"`; gray
/// until 65%, yellow from 65%, red from 85%.
fn render_limit_meter(window: &RateWindowInfo, theme: &crate::theme::Theme) -> AnyElement {
    let pct = format_rate_utilization_pct(window.utilization);
    let color = bar_color_for_pct(pct, theme);
    let frac = rate_utilization_fraction(window.utilization);
    div()
        .id("topbar-rate-limit")
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s4)
        .child(
            div()
                .w(px(24.0))
                .h(px(4.0))
                .rounded(theme.radii.xs)
                .bg(theme.line_strong)
                .overflow_hidden()
                .child(div().h_full().w(px((24.0 * frac).max(2.0))).bg(color)),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(if pct >= 65 { color } else { theme.fg_dim })
                .whitespace_nowrap()
                .child(format_compact_window(window)),
        )
        .into_any_element()
}

/// Formats the topbar meter summary text (returns `None` when no usage/window is known yet).
pub fn format_meter_summary(usage: &UsageTotals, compact: bool) -> Option<String> {
    let elapsed_ms = (usage.started_at_ms > 0 && usage.last_activity_ms > usage.started_at_ms)
        .then(|| usage.last_activity_ms.saturating_sub(usage.started_at_ms));
    crate::format::format_meter_summary(usage, elapsed_ms, compact)
}

/// Compact token formatter (`34`, `9.4K`, `182K`, `1M`).
pub fn format_tokens(tokens: u64) -> String {
    format_tokens_compact(tokens)
}
