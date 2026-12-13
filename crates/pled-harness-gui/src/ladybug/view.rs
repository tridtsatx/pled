//! The walking bug as a view of its own: re-rendering it each frame costs a canvas, not the
//! composer it walks on.

use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Hsla, Pixels, Point, ScaledPixels, TransformationMatrix, Window, canvas,
    hsla, point, px, radians, size,
};

use crate::theme::ActiveTheme as _;

use super::art::{Art, BUG_PX};
use super::outline::Outline;
use super::schedule::{self, Pose};

/// Black of the head, spots and centre line: a ladybug is black on any theme.
const INK: Hsla = hsla(0.0, 0.0, 0.07, 1.0);

/// One walk. Fills the box it is placed in (the composer's card) and draws only the bug, along
/// the box's border. It inserts no hitbox, so the pointer goes through to what is below.
pub struct LadybugView {
    started: Instant,
    art: Arc<Art>,
}

impl Default for LadybugView {
    fn default() -> Self {
        Self::new()
    }
}

impl LadybugView {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            art: Arc::new(Art::new()),
        }
    }

    /// Whether the walk is over and the view can be dropped.
    pub fn is_done(&self) -> bool {
        self.started.elapsed() >= schedule::WALK
    }
}

impl Render for LadybugView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (radius, border) = (
            f32::from(theme.components.composer.radius),
            f32::from(theme.components.composer.border_width),
        );
        let colors = Colors {
            dome: theme.red,
            legs: theme.fg_dim,
        };
        let (started, art) = (self.started, self.art.clone());
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                paint(bounds, started, &art, colors, radius, border, window, cx);
            },
        )
        .absolute()
        .size_full()
    }
}

#[derive(Clone, Copy)]
struct Colors {
    dome: Hsla,
    legs: Hsla,
}

/// Draws the bug of `started`'s walk inside the padding box `bounds` of a bordered, rounded
/// card, and asks for the next frame while the walk lasts (and only then).
#[allow(clippy::too_many_arguments)]
fn paint(
    bounds: Bounds<Pixels>,
    started: Instant,
    art: &Art,
    colors: Colors,
    radius: f32,
    border: f32,
    window: &mut Window,
    cx: &mut App,
) {
    // The border's centre line lies half a border width outside the padding box.
    let half = border / 2.0;
    let outline = Outline::new(
        f32::from(bounds.size.width) + border,
        f32::from(bounds.size.height) + border,
        radius - half,
    );
    let Some(pose) = schedule::pose(&outline, started.elapsed()) else {
        return;
    };
    let centre = point(
        bounds.origin.x - px(half) + px(pose.spot.x),
        bounds.origin.y - px(half) + px(pose.spot.y),
    );
    draw_bug(&pose, centre, art, colors, window, cx);
    window.request_animation_frame();
}

/// The three layers, back to front, turned about `centre` to the bug's heading.
fn draw_bug(
    pose: &Pose,
    centre: Point<Pixels>,
    art: &Art,
    colors: Colors,
    window: &mut Window,
    cx: &mut App,
) {
    let scale = window.scale_factor();
    let pivot = centre.scale(scale);
    let turn = TransformationMatrix::unit()
        .translate(pivot)
        .rotate(radians(pose.spot.heading))
        .translate(Point::new(
            ScaledPixels(-pivot.x.0),
            ScaledPixels(-pivot.y.0),
        ));
    let bounds = Bounds::centered_at(centre, size(px(BUG_PX), px(BUG_PX)));
    let (legs_key, legs) = if pose.second_gait {
        ("ladybug/legs-b", &art.legs[1])
    } else {
        ("ladybug/legs-a", &art.legs[0])
    };
    let layers = [
        (legs_key, legs, colors.legs),
        ("ladybug/dome", &art.dome, colors.dome),
        ("ladybug/details", &art.details, INK),
    ];
    for (key, doc, color) in layers {
        let color = color.opacity(pose.alpha);
        if let Err(error) =
            window.paint_svg(bounds, key.into(), Some(doc.as_bytes()), turn, color, cx)
        {
            log::debug!("ladybug layer {key} not drawn: {error}");
        }
    }
}
