//! Telegram-style animated particle cloud masking for spoilered session titles.
//!
//! Particles follow Telegram's birth → linear drift → fade-out lifecycle across a
//! deterministic grid, with soft edge fading near the cloud boundary. One shared
//! [`spoiler_frame_driver`] per active view drives all visible clouds at
//! [`SPOILER_FPS`] only while the window is active and `reduce_motion` is off.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, Bounds, ElementId, Hsla, Pixels, SpringAnimation,
    SpringConfig, Window, canvas, div, fill, point, px, size,
};

/// Re-render cap while spoiler clouds are shimmering.
pub const SPOILER_FPS: f32 = 24.0;
const SPOILER_PERIOD: Duration = Duration::from_millis(3200);
/// Hard cap on painted dots per spoiler cloud to keep paint cost bounded.
pub const MAX_SPOILER_PARTICLES: usize = 360;
const CELL_PX: f32 = 2.6;
const EDGE_FADE_PX: f32 = 1.5;

const MIN_SPOILER_WIDTH_PX: f32 = 52.0;
const MAX_SPOILER_WIDTH_PX: f32 = 184.0;
/// Critically damped hover spring (~180 ms settle, zero overshoot, zero idle ticks at rest).
const SPOILER_REVEAL_SPRING: SpringConfig = SpringConfig::new(620.0, 50.0, 1.0);
const SPOILER_DISSOLVE_SCATTER_PX: f32 = 3.0;

/// One particle inside a spoiler cloud, in coordinates relative to the cloud origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpoilerParticle {
    pub x: f32,
    pub y: f32,
    pub diameter: f32,
    pub alpha: f32,
}

/// Deterministic FNV-1a 64-bit seed derived from a session identifier.
pub fn spoiler_seed(id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in id.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Approximate visual width for a spoiler cloud based on character count and a per-id jitter.
pub fn spoiler_width_px(title_chars: usize, seed: u64) -> f32 {
    let chars = title_chars.clamp(7, 26) as f32;
    let jitter = (seed % 13) as f32 - 6.0;
    (chars * 6.8 + jitter).clamp(MIN_SPOILER_WIDTH_PX, MAX_SPOILER_WIDTH_PX)
}

/// Normalized animation phase (`0.0..1.0`) synchronized across every spoiler cloud.
pub fn spoiler_phase_at(now: Instant) -> f32 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let epoch = *EPOCH.get_or_init(|| now);
    let period_ns = SPOILER_PERIOD.as_nanos();
    let elapsed_ns = now.saturating_duration_since(epoch).as_nanos();
    ((elapsed_ns % period_ns) as f32) / (period_ns as f32)
}

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn unit_f32(state: &mut u64) -> f32 {
    ((splitmix64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

struct ParticleSpec {
    bx: f32,
    by: f32,
    diameter: f32,
    life: f32,
    vx: f32,
    vy: f32,
    dir_x: f32,
    dir_y: f32,
    peak_alpha: f32,
}

#[inline]
fn try_emit_particle(
    spec: ParticleSpec,
    width: f32,
    height: f32,
    scatter_px: f32,
    f: &mut impl FnMut(SpoilerParticle),
) -> bool {
    let r = spec.diameter * 0.5;
    let x = spec.bx + spec.vx * (spec.life - 0.5);
    let y = spec.by + spec.vy * (spec.life - 0.5);
    if x < r || x > width - r || y < r || y > height - r {
        return false;
    }
    let env = (PI * spec.life).sin();
    let edge =
        ((x - r).min(width - r - x).min(y - r).min(height - r - y) / EDGE_FADE_PX).clamp(0.0, 1.0);
    let alpha = spec.peak_alpha * env * edge;
    if alpha < 0.05 {
        return false;
    }
    f(SpoilerParticle {
        x: x + spec.dir_x * scatter_px,
        y: y + spec.dir_y * 0.45 * scatter_px,
        diameter: spec.diameter,
        alpha,
    });
    true
}

/// Emits the deterministic Telegram-style particle cloud for `(seed, width, height, phase)`
/// with zero heap allocations. `phase` wraps smoothly across `0.0..=1.0`.
pub fn for_each_particle(
    seed: u64,
    width: f32,
    height: f32,
    phase: f32,
    f: impl FnMut(SpoilerParticle),
) {
    for_each_particle_dissolving(seed, width, height, phase, 0.0, f);
}

fn for_each_particle_dissolving(
    seed: u64,
    width: f32,
    height: f32,
    phase: f32,
    scatter_px: f32,
    mut f: impl FnMut(SpoilerParticle),
) {
    if !width.is_finite() || !height.is_finite() || width < 4.0 || height < 4.0 {
        return;
    }
    let phase = if phase.is_finite() {
        phase.rem_euclid(1.0)
    } else {
        0.0
    };
    let cols = ((width / CELL_PX).floor() as usize).clamp(1, 76);
    let rows = ((height / CELL_PX).floor() as usize).clamp(1, 6);
    let cell_w = width / cols as f32;
    let cell_h = height / rows as f32;
    let mut emitted = 0usize;

    for row in 0..rows {
        for col in 0..cols {
            if emitted >= MAX_SPOILER_PARTICLES {
                return;
            }
            let cell_key = ((row as u64) << 16) ^ (col as u64);
            let mut rng = seed ^ cell_key.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            // Skip ~15% of cells for organic clusters and gaps.
            if unit_f32(&mut rng) < 0.15 {
                continue;
            }

            let d_u = unit_f32(&mut rng);
            let diameter = 1.0 + 0.9 * d_u * d_u;
            let bx = (col as f32 + unit_f32(&mut rng)) * cell_w;
            let by = (row as f32 + unit_f32(&mut rng)) * cell_h;
            let freq = if unit_f32(&mut rng) < 0.55 { 2.0 } else { 3.0 };
            let life_offset = unit_f32(&mut rng);
            let life = (phase * freq + life_offset).rem_euclid(1.0);
            let theta = unit_f32(&mut rng) * TAU;
            let (dir_y, dir_x) = theta.sin_cos();
            let dist = 5.0 + unit_f32(&mut rng) * 9.0;
            let vx = dist * dir_x;
            let vy = dist * 0.45 * dir_y;
            let peak = 0.32 + unit_f32(&mut rng) * 0.63;

            if try_emit_particle(
                ParticleSpec {
                    bx,
                    by,
                    diameter,
                    life,
                    vx,
                    vy,
                    dir_x,
                    dir_y,
                    peak_alpha: peak,
                },
                width,
                height,
                scatter_px,
                &mut f,
            ) {
                emitted += 1;
            }

            if emitted < MAX_SPOILER_PARTICLES && unit_f32(&mut rng) < 0.35 {
                let s_diameter = 0.85 + unit_f32(&mut rng) * 0.45;
                let s_bx = (col as f32 + unit_f32(&mut rng)) * cell_w;
                let s_by = (row as f32 + unit_f32(&mut rng)) * cell_h;
                let s_offset = unit_f32(&mut rng);
                let s_life = (phase * 3.0 + s_offset).rem_euclid(1.0);
                let s_theta = unit_f32(&mut rng) * TAU;
                let (s_dir_y, s_dir_x) = s_theta.sin_cos();
                let s_dist = 5.0 + unit_f32(&mut rng) * 9.0;
                let s_vx = s_dist * s_dir_x;
                let s_vy = s_dist * 0.45 * s_dir_y;
                let s_peak = 0.24 + unit_f32(&mut rng) * 0.44;

                if try_emit_particle(
                    ParticleSpec {
                        bx: s_bx,
                        by: s_by,
                        diameter: s_diameter,
                        life: s_life,
                        vx: s_vx,
                        vy: s_vy,
                        dir_x: s_dir_x,
                        dir_y: s_dir_y,
                        peak_alpha: s_peak,
                    },
                    width,
                    height,
                    scatter_px,
                    &mut f,
                ) {
                    emitted += 1;
                }
            }
        }
    }
}

/// Invisible zero-size animation driver mounted once per view while spoilers are visible
/// and the window is active. Respects `reduce_motion` automatically and stops on unmount.
pub fn spoiler_frame_driver(id: impl Into<ElementId>) -> AnyElement {
    div()
        .absolute()
        .size_0()
        .with_animation(
            id,
            Animation::new(SPOILER_PERIOD)
                .repeat_synced()
                .with_max_fps(SPOILER_FPS),
            |el, _| el,
        )
        .into_any_element()
}

/// Renders a Telegram-style speckled spoiler cloud filling its container width (clamped to
/// `desired_width_px`) and height `height`. When `animate` is `true`, the painted frame
/// advances with [`spoiler_phase_at`] while the window is active and `reduce_motion` is off.
pub fn spoiler_cloud(
    seed: u64,
    desired_width_px: f32,
    height: Pixels,
    color: Hsla,
    animate: bool,
) -> AnyElement {
    spoiler_cloud_masked(seed, desired_width_px, height, color, animate, 1.0, 0.0)
}

fn spoiler_cloud_masked(
    seed: u64,
    desired_width_px: f32,
    height: Pixels,
    color: Hsla,
    animate: bool,
    veil_opacity: f32,
    dissolve_progress: f32,
) -> AnyElement {
    let veil_opacity = veil_opacity.clamp(0.0, 1.0);
    let dissolve_progress = dissolve_progress.clamp(0.0, 1.0);
    div()
        .w_full()
        .h(height)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    if veil_opacity <= 0.005 {
                        return;
                    }
                    let reduce_motion = cx.reduce_motion();
                    let phase = if animate && !reduce_motion && window.is_window_active() {
                        spoiler_phase_at(cx.background_executor().now())
                    } else {
                        0.0
                    };
                    let scatter_px = if reduce_motion {
                        0.0
                    } else {
                        dissolve_progress * SPOILER_DISSOLVE_SCATTER_PX
                    };
                    let paint_w = f32::from(bounds.size.width).min(desired_width_px);
                    let h = f32::from(bounds.size.height);
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    for_each_particle_dissolving(seed, paint_w, h, phase, scatter_px, |p| {
                        let alpha = p.alpha * veil_opacity;
                        if alpha < 0.01 {
                            return;
                        }
                        let r = p.diameter * 0.5;
                        let origin = point(px(ox + p.x - r), px(oy + p.y - r));
                        let dot = Bounds::new(origin, size(px(p.diameter), px(p.diameter)));
                        window.paint_quad(fill(dot, color.opacity(alpha)).corner_radii(px(r)));
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Hover-to-reveal spoiler wrapper around a session title.
///
/// The revealed element stays in flow at all times (with `opacity(progress)`) so hovering
/// never shifts surrounding layout or clips descenders. A critically damped spring animates
/// the cross-dissolve on hover enter/leave, retargets cleanly mid-transition, snaps instantly
/// under `reduce_motion`, and schedules zero idle frames when settled.
#[derive(IntoElement)]
pub struct Spoiler {
    id: ElementId,
    seed: u64,
    desired_width_px: f32,
    cloud_height: Pixels,
    color: Hsla,
    animate: bool,
    fill_width: bool,
    external_reveal: bool,
    revealed: AnyElement,
    #[cfg(test)]
    progress_probe: Option<std::rc::Rc<std::cell::Cell<f32>>>,
}

impl Spoiler {
    pub fn new(
        id: impl Into<ElementId>,
        seed: u64,
        desired_width_px: f32,
        cloud_height: Pixels,
        color: Hsla,
        revealed: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            seed,
            desired_width_px,
            cloud_height,
            color,
            animate: true,
            fill_width: true,
            external_reveal: false,
            revealed: revealed.into_any_element(),
            #[cfg(test)]
            progress_probe: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn probe_progress(mut self, probe: std::rc::Rc<std::cell::Cell<f32>>) -> Self {
        self.progress_probe = Some(probe);
        self
    }

    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }

    pub fn fill_width(mut self, fill: bool) -> Self {
        self.fill_width = fill;
        self
    }

    pub fn revealed(mut self, revealed: bool) -> Self {
        self.external_reveal = revealed;
        self
    }
}

impl RenderOnce for Spoiler {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let hover_state =
            window.use_keyed_state((self.id.clone(), "spoiler-hover"), cx, |_, _| false);
        let hovered = *hover_state.read(cx) || self.external_reveal;
        let target = if hovered { 1.0_f32 } else { 0.0_f32 };
        let animation = SpringAnimation::new(SPOILER_REVEAL_SPRING).to(target);

        let id = self.id;
        let seed = self.seed;
        let desired_width_px = self.desired_width_px;
        let cloud_height = self.cloud_height;
        let color = self.color;
        let animate = self.animate;
        let revealed = self.revealed;
        #[cfg(test)]
        let progress_probe = self.progress_probe;

        let container = div()
            .id(id.clone())
            .relative()
            .flex()
            .items_center()
            .when(self.fill_width, |this| this.flex_1().min_w_0())
            .when(!self.fill_width, |this| {
                this.min_w(px(desired_width_px.min(64.0)))
                    .max_w_full()
                    .flex_shrink(1.0)
            })
            .on_hover(move |&is_hovered, _window, cx| {
                if *hover_state.read(cx) != is_hovered {
                    hover_state.update(cx, |s, cx| {
                        *s = is_hovered;
                        cx.notify();
                    });
                }
            });

        container.with_spring((id, "spoiler-reveal"), animation, move |this, progress| {
            let p = progress.clamp(0.0, 1.0);
            #[cfg(test)]
            if let Some(probe) = &progress_probe {
                probe.set(p);
            }
            this.child(div().w_full().min_w_0().opacity(p).child(revealed))
                .when(p < 0.99, |this| {
                    this.child(div().absolute().inset_0().flex().items_center().child(
                        spoiler_cloud_masked(
                            seed,
                            desired_width_px,
                            cloud_height,
                            color,
                            animate,
                            1.0 - p,
                            p,
                        ),
                    ))
                })
        })
    }
}

#[cfg(test)]
#[path = "spoiler_tests.rs"]
mod spoiler_tests;
