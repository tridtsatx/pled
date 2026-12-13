//! How a model's promo window reads in the picker row and the composer chip.
//!
//! The provider states the window in its own zone; the reader sees it in theirs.
//! Everything here is a function of the instant it is given, so a view built
//! now stays right until [`PromoView::boundary`], when the caller builds the
//! next one (a one-shot wake, never a tick).

use chrono::{TimeZone, Timelike};
use gpui::prelude::*;
use gpui::{AnyElement, App, Hsla, SharedString, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{Promo, PromoPhase};

use crate::icons::flame_icon;
use crate::theme::{ActiveTheme as _, Theme, mix};
use crate::widgets::tooltip::text_tooltip;

#[cfg(test)]
#[path = "promo_tests.rs"]
mod promo_tests;

/// A promo window as shown at one instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromoView {
    /// The window is running now.
    pub active: bool,
    /// `−60% 22–08`, the window in the viewer's time (the picker row).
    pub row_text: String,
    /// `−60% until 08:00` while active (the composer chip); `None` otherwise.
    pub chip_text: Option<String>,
    /// The full statement, for the hover tooltip.
    pub tooltip: String,
    /// Unix seconds at which the view stops being right.
    pub boundary: i64,
}

/// `promo` as it reads at `now` (Unix seconds) in the zone `tz`.
pub fn view<Tz: TimeZone>(promo: &Promo, now: i64, tz: &Tz) -> PromoView {
    let phase = promo.phase(now);
    let (from, until) = match phase {
        PromoPhase::Active { from, until } | PromoPhase::Upcoming { from, until } => (from, until),
    };
    let (from_h, until_h) = (clock(tz, from, true), clock(tz, until, true));
    let percent = promo.percent;
    let range = format!("{from_h}\u{2013}{until_h}");
    let (from_full, until_full) = (clock(tz, from, false), clock(tz, until, false));
    let stated = t!(
        "shell-promo-tooltip",
        percent = percent,
        from_local = &from_full,
        until_local = &until_full,
        from_provider = hhmm(promo.from_min),
        to_provider = hhmm(promo.to_min),
        utc = utc_label(promo.utc_offset_min),
    );
    let tooltip = if promo.note.is_empty() {
        stated
    } else {
        format!("{}\n{stated}", promo.note)
    };
    PromoView {
        active: phase.is_active(),
        row_text: format!("\u{2212}{percent}% {range}"),
        chip_text: phase.is_active().then(|| {
            t!(
                "shell-promo-chip-until",
                percent = percent,
                until = &until_full
            )
        }),
        tooltip,
        boundary: phase.next_boundary(),
    }
}

/// `22` for a full hour, `22:30` otherwise (`short`), or always `HH:MM`.
fn clock<Tz: TimeZone>(tz: &Tz, at: i64, short: bool) -> String {
    let Some(time) = tz.timestamp_opt(at, 0).single() else {
        return "--".to_string();
    };
    let (h, m) = (time.hour(), time.minute());
    if short && m == 0 {
        format!("{h:02}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

fn hhmm(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// `UTC+8`, `UTC-5`, `UTC+5:30`.
fn utc_label(offset_min: i16) -> String {
    let sign = if offset_min < 0 { '-' } else { '+' };
    let abs = offset_min.unsigned_abs();
    match abs % 60 {
        0 => format!("UTC{sign}{}", abs / 60),
        m => format!("UTC{sign}{}:{m:02}", abs / 60),
    }
}

/// The flame's colour: orange while the window runs, grey before it.
pub fn flame_color(active: bool, theme: &Theme) -> Hsla {
    if active {
        mix(theme.yellow, theme.red, 0.45)
    } else {
        theme.fg_faint
    }
}

/// Flame and `text` in one row, with the full statement on hover. `id` must be
/// unique among the elements on screen.
pub fn badge(
    id: impl Into<gpui::ElementId>,
    view: &PromoView,
    text: String,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let color = flame_color(view.active, theme);
    let tooltip = SharedString::from(view.tooltip.clone());
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s4)
        .flex_shrink_0()
        .text_size(theme.font_sizes.fs_11)
        .text_color(if view.active { color } else { theme.fg_faint })
        .tooltip(text_tooltip(tooltip))
        .child(flame_icon(color, px(12.0)))
        .child(text)
        .into_any_element()
}
