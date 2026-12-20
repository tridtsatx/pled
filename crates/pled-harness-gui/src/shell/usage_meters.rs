//! The topbar's output-speed figure and the on-demand refresh of the active
//! provider's subscription windows (rendering of the windows themselves is
//! `crate::rate_limits`).

use std::time::Instant;

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_types::throughput::format_tps;
use pled_harness_types::{ModelInfo, UsageTotals};

use crate::app::AppModel;

use super::root::Shell;

/// `"85 tok/s"` for the topbar: live while the main agent streams, the
/// session average otherwise, and the model's measured mean before the session
/// has a figure of its own.
pub(super) fn topbar_tps(app: &AppModel, now: Instant) -> Option<String> {
    let core = &app.core;
    let session = core.session.meta.as_ref().map(|m| &m.id);
    core.throughput
        .display_tps(session, core.session.turn_active, now)
        .or_else(|| {
            let route = core.model()?;
            measured_tps_of(&core.models, route)
        })
        .map(format_tps)
}

fn measured_tps_of(models: &[ModelInfo], route: &pled_harness_types::ModelRoute) -> Option<f32> {
    models
        .iter()
        .find(|m| m.route == *route)?
        .measured_tps
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// The usage every context meter draws (topbar, Activity card, popover, context view).
///
/// The daemon's `UsageTotals::context_window` is the window compaction measures
/// against, so it is the single source of truth and is never overridden. Only when
/// the daemon has none (a re-attached session: the store keeps no window; or no
/// step reported yet) does the meter fall back to the current model's catalog
/// window, then to `[context].default_context_window`. An untouched session keeps
/// no meter at all.
pub(crate) fn meter_usage(app: &AppModel) -> UsageTotals {
    let core = &app.core;
    let catalog = core.model().and_then(|route| {
        core.models
            .iter()
            .find(|m| m.route == *route)
            .and_then(|m| m.context_window)
    });
    with_window_fallback(
        &core.session.rail.usage,
        catalog,
        core.config.context.default_context_window,
        core.session.turn_active,
    )
}

fn with_window_fallback(
    usage: &UsageTotals,
    catalog_window: Option<u32>,
    default_window: u32,
    turn_active: bool,
) -> UsageTotals {
    let mut usage = usage.clone();
    let engaged = turn_active || usage.turns > 0 || usage.context_tokens > 0;
    if usage.context_window.is_none() && engaged {
        usage.context_window = catalog_window
            .filter(|w| *w > 0)
            .or((default_window > 0).then_some(default_window));
    }
    usage
}

impl Shell {
    /// The windows are about to be shown (Context card, context popover):
    /// ask the daemon for a fresh copy when the one held is stale. One request,
    /// no timer; see `pled_harness_app::state::rate_limit_clock`.
    pub(super) fn refresh_rate_limits_if_stale(&self, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| {
            if let Some(request) = app.core.rate_limit_refresh(Instant::now()) {
                app.dispatch_ui_action(Action::Send(request), cx);
            }
            if let Some(request) = app.core.reset_credits_refresh(Instant::now()) {
                app.dispatch_ui_action(Action::Send(request), cx);
            }
        });
    }
}

#[cfg(test)]
#[path = "usage_meters_tests.rs"]
mod usage_meters_tests;
