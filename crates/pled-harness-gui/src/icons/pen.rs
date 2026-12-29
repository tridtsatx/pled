//! The drawing surface every UI icon is written against, and the SVG it becomes.
//!
//! An icon is a few strokes or a fill given as coordinates in a square of side
//! `s`. Painting such a path directly (GPUI `paint_path`) triangulates it in
//! logical pixels and rasterises it with at most 4x multisampling: four coverage
//! levels on every edge, which is what made thin strokes look jagged beside the
//! brand icons. Those are SVG files, rasterised by the SVG renderer at the
//! device scale with exact coverage into the sprite atlas. So the icons are
//! recorded here as SVG path data and take that same route: one rasteriser, one
//! look, whatever the display's scale factor.

use gpui::{Pixels, Point};

/// Side of the square the recorded coordinates live in; the SVG's `viewBox`.
pub(super) const VIEW: f32 = 24.0;

/// Records path commands as SVG path data. The methods mirror GPUI's
/// `PathBuilder`, which the icon bodies were written against.
#[derive(Default)]
pub(crate) struct Pen {
    d: String,
}

impl Pen {
    pub(super) fn move_to(&mut self, to: Point<Pixels>) {
        self.cmd('M', &[to.x, to.y]);
    }

    pub(super) fn line_to(&mut self, to: Point<Pixels>) {
        self.cmd('L', &[to.x, to.y]);
    }

    /// A quadratic curve to `to` through control point `ctrl`.
    pub(super) fn curve_to(&mut self, to: Point<Pixels>, ctrl: Point<Pixels>) {
        self.cmd('Q', &[ctrl.x, ctrl.y, to.x, to.y]);
    }

    /// An elliptical arc to `to`; `x_rotation` in degrees.
    pub(super) fn arc_to(
        &mut self,
        radii: Point<Pixels>,
        x_rotation: Pixels,
        large_arc: bool,
        sweep: bool,
        to: Point<Pixels>,
    ) {
        use std::fmt::Write as _;
        let (rx, ry, rot) = (
            f32::from(radii.x),
            f32::from(radii.y),
            f32::from(x_rotation),
        );
        let (large, sweep) = (u8::from(large_arc), u8::from(sweep));
        let (x, y) = (f32::from(to.x), f32::from(to.y));
        let _ = write!(
            self.d,
            "A{rx:.3} {ry:.3} {rot:.3} {large} {sweep} {x:.3} {y:.3}"
        );
    }

    pub(super) fn close(&mut self) {
        self.d.push('Z');
    }

    fn cmd(&mut self, op: char, coords: &[Pixels]) {
        use std::fmt::Write as _;
        self.d.push(op);
        for (at, coord) in coords.iter().enumerate() {
            let sep = if at == 0 { "" } else { " " };
            let _ = write!(self.d, "{sep}{:.3}", f32::from(*coord));
        }
    }

    /// The finished SVG document. `size_px` is the side the icon is shown at,
    /// so a stroke of `stroke_px` keeps that many pixels at any size; `None`
    /// fills the shape instead. Strokes are butt-capped and mitred, even-odd
    /// fills: what the tessellator used.
    pub(super) fn into_svg(self, stroke_px: Option<f32>, size_px: f32) -> String {
        let paint = match stroke_px {
            Some(width) => {
                let units = width * VIEW / size_px.max(1.0);
                format!(
                    r##"fill="none" stroke="#000" stroke-width="{units:.4}" stroke-linecap="round" stroke-linejoin="round""##
                )
            }
            None => r##"fill="#000" fill-rule="evenodd""##.to_string(),
        };
        let d = self.d;
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {VIEW} {VIEW}"><path {paint} d="{d}"/></svg>"#
        )
    }
}

#[cfg(test)]
#[path = "pen_tests.rs"]
mod pen_tests;
