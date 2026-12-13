//! "Agent is working" indicators, modelled on Zed's agent thread.
//!
//! Every indicator is a GPUI `with_animation` element capped by
//! `with_max_fps`, so it requests frames only while it is in the element tree.
//! Callers render one only while the work it shows is live (an active turn, a
//! running tool, a streaming thought); once the element leaves the tree no
//! frame, timer or task remains, which keeps the app at zero idle CPU.
//! `reduce_motion` is honoured by GPUI itself (static first frame).

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationElement, AnimationExt, AnyElement, ElementId, Hsla, Pixels, Styled, canvas,
    div, ease_in_out, fill, point, pulsating_between, px, size,
};
use pled_harness_i18n::t;

/// Re-render cap for the dot spinner (its frames change 10 times a second).
pub const SPINNER_FPS: f32 = 20.0;
/// Re-render cap for opacity pulses and skeleton waves.
pub const PULSE_FPS: f32 = 30.0;

/// Zed's `SpinnerVariant::Dots` frames (`⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`) as braille dot masks.
/// Bit `n` is braille dot `n + 1`: dots 1-3 run down the left column, 4-6 down
/// the right one. Drawn as circles because the bundled fonts lack braille.
pub const DOT_FRAMES: [u8; 10] = [0x0B, 0x19, 0x39, 0x38, 0x3C, 0x34, 0x26, 0x27, 0x07, 0x0F];
const SPINNER_PERIOD: Duration = Duration::from_millis(1000);
const PULSE_PERIOD: Duration = Duration::from_millis(2000);

/// Frame index of the dot spinner at animation phase `delta` (0..1).
pub fn dot_frame_at(delta: f32) -> usize {
    let len = DOT_FRAMES.len();
    // `delta` is 0..=1; the clamp keeps 1.0 on the last frame.
    ((delta.clamp(0.0, 1.0) * len as f32) as usize).min(len - 1)
}

/// Grid cells (column, row) lit in braille `mask`, in dot order.
pub fn lit_dots(mask: u8) -> impl Iterator<Item = (u8, u8)> {
    (0u8..6)
        .filter(move |bit| mask & (1 << bit) != 0)
        .map(|bit| (bit / 3, bit % 3))
}

/// Animated braille "dots" spinner, `size` square, drawn in `color`.
pub fn spinner(id: impl Into<ElementId>, color: Hsla, size_px: Pixels) -> impl IntoElement {
    div().size(size_px).flex_shrink_0().with_animation(
        id,
        Animation::new(SPINNER_PERIOD)
            .repeat_synced()
            .with_max_fps(SPINNER_FPS),
        move |el, delta| el.child(dots(DOT_FRAMES[dot_frame_at(delta)], color)),
    )
}

/// The spinner when `live`, else its first frame drawn still: a status that
/// still reads "running" after its turn ended must not request frames.
pub fn spinner_if(
    id: impl Into<ElementId>,
    live: bool,
    color: Hsla,
    size_px: Pixels,
) -> AnyElement {
    if live {
        spinner(id, color, size_px).into_any_element()
    } else {
        div()
            .size(size_px)
            .flex_shrink_0()
            .child(dots(DOT_FRAMES[0], color))
            .into_any_element()
    }
}

/// Static braille glyph `mask` filling its parent (used by [`spinner`]).
fn dots(mask: u8, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            // A braille cell is 2 dots wide and 3 tall (the 6-dot form Zed's
            // frames use); keep its aspect and center it.
            let pitch = (w / 2.0).min(h / 3.0);
            let d = pitch * 0.62;
            let ox = f32::from(bounds.origin.x) + (w - pitch * 2.0) * 0.5 + (pitch - d) * 0.5;
            let oy = f32::from(bounds.origin.y) + (h - pitch * 3.0) * 0.5 + (pitch - d) * 0.5;
            for (col, row) in lit_dots(mask) {
                let origin = point(
                    px(ox + f32::from(col) * pitch),
                    px(oy + f32::from(row) * pitch),
                );
                let dot = gpui::Bounds::new(origin, size(px(d), px(d)));
                window.paint_quad(fill(dot, color).corner_radii(px(d * 0.5)));
            }
        },
    )
    .size_full()
}

/// Breathes `el`'s opacity between 0.4 and 0.9 (Zed's "working" label pulse).
pub fn pulse<E>(el: E, id: impl Into<ElementId>) -> AnimationElement<E>
where
    E: Styled + IntoElement + 'static,
{
    el.with_animation(
        id,
        Animation::new(PULSE_PERIOD)
            .repeat_synced()
            .with_easing(pulsating_between(0.4, 0.9))
            .with_max_fps(PULSE_FPS),
        |el, opacity| el.opacity(opacity),
    )
}

/// Trailing dots for a waiting label: "", ".", "..", "..." once a second.
pub fn loading_dots(id: impl Into<ElementId>) -> impl IntoElement {
    div().min_w(px(14.0)).with_animation(
        id,
        Animation::new(Duration::from_millis(1000))
            .repeat_synced()
            .with_max_fps(8.0),
        |el, delta| el.child(".".repeat(((delta.clamp(0.0, 1.0) * 4.0) as usize).min(3))),
    )
}

/// Ticking elapsed-time label ("12s", "1m 05s") for work started at `started`.
/// It re-renders at 2 fps while rendered, so callers show it only for live work.
pub fn elapsed_label(id: impl Into<ElementId>, started: Instant) -> impl IntoElement {
    elapsed_label_after(id, started, Duration::ZERO)
}

/// [`elapsed_label`] that stays empty until `after` has passed (Zed shows the
/// turn timer only once a turn runs past 30 s).
pub fn elapsed_label_after(
    id: impl Into<ElementId>,
    started: Instant,
    after: Duration,
) -> impl IntoElement {
    div().with_animation(
        id,
        Animation::new(Duration::from_secs(1))
            .repeat()
            .with_max_fps(2.0),
        move |el, _| el.children(elapsed_text(started.elapsed(), after)),
    )
}

/// The label [`elapsed_label_after`] shows `elapsed` into the work, if any.
pub fn elapsed_text(elapsed: Duration, after: Duration) -> Option<String> {
    (elapsed >= after).then(|| format_elapsed(elapsed))
}

/// Compact elapsed time: "8s", "1m 05s", "1h 02m".
pub fn format_elapsed(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        0..=59 => t!("transcript-duration-s", secs = secs),
        60..=3599 => t!(
            "transcript-duration-m-s",
            mins = secs / 60,
            secs = format!("{:02}", secs % 60)
        ),
        _ => t!(
            "transcript-duration-h-m",
            hours = secs / 3600,
            mins = format!("{:02}", (secs % 3600) / 60)
        ),
    }
}

/// Zed's "content is coming" skeleton: `lines` bars whose opacity waves
/// top to bottom (0.1 → 1.0, ease-in-out, 2 s period, 0.15 phase step).
pub fn skeleton(id: impl Into<ElementId>, lines: usize, color: Hsla) -> impl IntoElement {
    let id: ElementId = id.into();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .children((0..lines).map(move |i| {
            let width = if i + 1 == lines { 0.6 } else { 1.0 };
            div()
                .h(px(4.0))
                .w(gpui::relative(width))
                .rounded_full()
                .bg(color)
                .with_animation(
                    ElementId::NamedInteger(format!("{id}-skeleton").into(), i as u64),
                    Animation::new(PULSE_PERIOD)
                        .repeat_synced()
                        .with_max_fps(PULSE_FPS),
                    move |el, delta| el.opacity(skeleton_opacity(delta, i)),
                )
        }))
}

/// Opacity of skeleton bar `index` at phase `delta`.
pub fn skeleton_opacity(delta: f32, index: usize) -> f32 {
    let phase = (delta + index as f32 * 0.15).fract();
    // Up and back down within one period.
    let tri = if phase < 0.5 {
        phase * 2.0
    } else {
        (1.0 - phase) * 2.0
    };
    0.1 + 0.9 * ease_in_out(tri)
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod activity_tests;
