//! UI zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`): the type scale, spacing, radii and layout metrics of
//! the installed theme scaled by a percentage. Every widget reads sizes from the theme, so one
//! scaled copy re-sizes the whole UI; icons and a few fixed pixel sizes inside widgets keep their
//! size. The unscaled theme stays resident next to the scaled one, so zooming back is exact.

use gpui::{App, Global, Pixels, px};

use super::components::COMPONENT_TOKENS;
use super::val::Val;
use super::{FontSizes, LayoutMetrics, Radii, Spacing, Theme, ThemeGlobal};

pub const ZOOM_MIN: u32 = 70;
pub const ZOOM_MAX: u32 = 200;
pub const ZOOM_STEP: u32 = 10;
pub const ZOOM_DEFAULT: u32 = 100;

/// The current zoom in percent, a GPUI global.
#[derive(Clone, Copy)]
pub(super) struct ZoomLevel(pub u32);

impl Global for ZoomLevel {}

/// The installed theme before zoom (what [`Theme::set_zoom`] scales from).
pub(super) struct BaseTheme(pub std::sync::Arc<Theme>);

impl Global for BaseTheme {}

/// Keeps `percent` inside [`ZOOM_MIN`]..=[`ZOOM_MAX`].
pub fn clamp_zoom(percent: i64) -> u32 {
    percent.clamp(i64::from(ZOOM_MIN), i64::from(ZOOM_MAX)) as u32
}

/// One step in or out from `current`, kept inside the bounds.
pub fn step_zoom(current: u32, direction: i32) -> u32 {
    clamp_zoom(i64::from(current) + i64::from(direction) * i64::from(ZOOM_STEP))
}

/// Scales to the nearest half pixel, so text never lands on odd subpixel sizes.
fn scale(value: Pixels, factor: f32) -> Pixels {
    px((f32::from(value) * factor * 2.0).round() / 2.0)
}

impl Theme {
    /// This theme at `percent` zoom (a copy; 100 returns it unchanged).
    pub fn zoomed(&self, percent: u32) -> Theme {
        if percent == ZOOM_DEFAULT {
            return self.clone();
        }
        let f = percent as f32 / ZOOM_DEFAULT as f32;
        let mut t = self.clone();
        let s = self.spacing;
        t.spacing = Spacing {
            s2: scale(s.s2, f),
            s4: scale(s.s4, f),
            s6: scale(s.s6, f),
            s8: scale(s.s8, f),
            s12: scale(s.s12, f),
            s16: scale(s.s16, f),
            s20: scale(s.s20, f),
            s24: scale(s.s24, f),
            s32: scale(s.s32, f),
            s48: scale(s.s48, f),
        };
        let r = self.radii;
        t.radii = Radii {
            xs: scale(r.xs, f),
            sm: scale(r.sm, f),
            md: scale(r.md, f),
            lg: scale(r.lg, f),
        };
        let z = self.font_sizes;
        t.font_sizes = FontSizes {
            fs_11: scale(z.fs_11, f),
            fs_12: scale(z.fs_12, f),
            fs_13: scale(z.fs_13, f),
            fs_14: scale(z.fs_14, f),
            fs_16: scale(z.fs_16, f),
            fs_20: scale(z.fs_20, f),
            code: scale(z.code, f),
        };
        let l = self.layout;
        t.layout = LayoutMetrics {
            row_h: scale(l.row_h, f),
            topbar_h: scale(l.topbar_h, f),
            sidebar_w: scale(l.sidebar_w, f),
            rail_w: scale(l.rail_w, f),
            read_w: scale(l.read_w, f),
        };
        // Scale the baked values, not their defaults, so component overrides survive zoom.
        for token in COMPONENT_TOKENS {
            if let Val::Px(value) = (token.get)(self) {
                (token.set)(&mut t, Val::Px(scale(value, f)));
            }
        }
        t
    }

    /// The zoom in percent applied to the installed theme.
    pub fn zoom_percent(cx: &App) -> u32 {
        cx.try_global::<ZoomLevel>()
            .map_or(ZOOM_DEFAULT, |level| level.0)
    }

    /// Sets the zoom (clamped) and repaints; the installed theme is rescaled from its
    /// unscaled base. Returns the percent now in effect.
    pub fn set_zoom(percent: u32, cx: &mut App) -> u32 {
        let percent = clamp_zoom(i64::from(percent));
        cx.set_global(ZoomLevel(percent));
        let Some(base) = cx.try_global::<BaseTheme>().map(|b| b.0.clone()) else {
            return percent;
        };
        let scaled = base.zoomed(percent);
        if cx.has_global::<ThemeGlobal>() {
            cx.global_mut::<ThemeGlobal>().replace(scaled);
        }
        cx.refresh_windows();
        percent
    }
}

#[cfg(test)]
#[path = "zoom_tests.rs"]
mod zoom_tests;
