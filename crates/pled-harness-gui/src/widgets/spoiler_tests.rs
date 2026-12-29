use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext, Window, div, hsla,
    point, px,
};

use super::{
    MAX_SPOILER_PARTICLES, Spoiler, SpoilerParticle, for_each_particle, spoiler_phase_at,
    spoiler_seed, spoiler_width_px,
};

fn collect(seed: u64, width: f32, height: f32, phase: f32) -> Vec<SpoilerParticle> {
    let mut out = Vec::new();
    for_each_particle(seed, width, height, phase, |p| out.push(p));
    out
}

#[test]
fn particles_are_deterministic_and_vary_by_seed() {
    let seed_a = spoiler_seed("ses_alpha");
    let seed_b = spoiler_seed("ses_beta");
    let first = collect(seed_a, 120.0, 14.0, 0.25);
    let second = collect(seed_a, 120.0, 14.0, 0.25);
    let other = collect(seed_b, 120.0, 14.0, 0.25);

    assert!(!first.is_empty());
    assert_eq!(first, second);
    assert_ne!(first, other);
}

#[test]
fn particles_stay_in_bounds_and_respect_cap() {
    let seed = spoiler_seed("ses_wide");
    let width = 400.0;
    let height = 24.0;
    let particles = collect(seed, width, height, 0.4);
    assert!(!particles.is_empty());
    assert!(particles.len() <= MAX_SPOILER_PARTICLES);
    for p in particles {
        let r = p.diameter * 0.5;
        assert!(p.diameter >= 0.8 && p.diameter <= 2.0);
        assert!(p.alpha >= 0.05 && p.alpha <= 0.95);
        assert!(p.x >= r - 1e-4 && p.x <= width - r + 1e-4);
        assert!(p.y >= r - 1e-4 && p.y <= height - r + 1e-4);
    }
}

#[test]
fn animation_loop_matches_at_phase_zero_and_one_and_drifts_in_between() {
    let seed = spoiler_seed("ses_loop");
    let p0 = collect(seed, 140.0, 14.0, 0.0);
    let p_mid = collect(seed, 140.0, 14.0, 0.25);
    let p1 = collect(seed, 140.0, 14.0, 1.0);
    assert_eq!(p0, p1);
    assert_ne!(p0, p_mid);
}

#[test]
fn phase_wraps_cleanly_in_unit_interval() {
    let base = Instant::now();
    let p0 = spoiler_phase_at(base);
    let p1 = spoiler_phase_at(base + Duration::from_millis(800));
    let p_wrapped = spoiler_phase_at(base + Duration::from_millis(3200));
    assert!((0.0..1.0).contains(&p0));
    assert!((0.0..1.0).contains(&p1));
    assert!((p0 - p_wrapped).abs() < 1e-5);
    assert_ne!(p0, p1);
}

#[test]
fn tiny_or_invalid_dimensions_emit_no_particles() {
    let seed = spoiler_seed("ses_tiny");
    assert!(collect(seed, 0.0, 14.0, 0.0).is_empty());
    assert!(collect(seed, 3.9, 14.0, 0.0).is_empty());
    assert!(collect(seed, 80.0, 3.5, 0.0).is_empty());
    assert!(collect(seed, f32::NAN, 14.0, 0.0).is_empty());
}

#[test]
fn spoiler_width_is_clamped() {
    let seed = spoiler_seed("ses_width");
    let short = spoiler_width_px(0, seed);
    let long = spoiler_width_px(200, seed);
    assert!((52.0..=184.0).contains(&short));
    assert!((52.0..=184.0).contains(&long));
    assert!(long > short);
}

struct SpoilerHost {
    probe: Rc<Cell<f32>>,
    left_clicks: Rc<Cell<usize>>,
    right_clicks: Rc<Cell<usize>>,
}

impl Render for SpoilerHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let left_clicks = self.left_clicks.clone();
        let right_clicks = self.right_clicks.clone();
        let seed = spoiler_seed("ses_hover");
        let title_el = div()
            .flex_1()
            .min_w_0()
            .h(px(18.0))
            .text_color(hsla(0.0, 0.0, 0.9, 1.0))
            .child("Secret session title");
        div().size_full().child(
            div()
                .id("spoiler-parent-row")
                .w(px(220.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .on_click(move |_, _, _| {
                    left_clicks.set(left_clicks.get() + 1);
                })
                .on_mouse_down(MouseButton::Right, move |_, _, _| {
                    right_clicks.set(right_clicks.get() + 1);
                })
                .child(
                    Spoiler::new(
                        "test-spoiler",
                        seed,
                        120.0,
                        px(14.0),
                        hsla(0.0, 0.0, 0.9, 1.0),
                        title_el,
                    )
                    .animate(false)
                    .probe_progress(self.probe.clone()),
                ),
        )
    }
}

fn step_frames(vcx: &mut VisualTestContext, total_ms: u64) {
    let mut elapsed = 0u64;
    while elapsed < total_ms {
        let step = (total_ms - elapsed).min(16);
        vcx.background_executor
            .advance_clock(Duration::from_millis(step));
        vcx.update(|window, cx| {
            let _ = window.simulate_next_frame(cx);
            window.refresh();
        });
        vcx.run_until_parked();
        elapsed += step;
    }
}

#[gpui::test]
fn hover_reveals_and_unhover_reveils(cx: &mut TestAppContext) {
    let probe = Rc::new(Cell::new(-1.0));
    let left_clicks = Rc::new(Cell::new(0));
    let right_clicks = Rc::new(Cell::new(0));
    let (_view, vcx) = cx.add_window_view(|_, _| SpoilerHost {
        probe: probe.clone(),
        left_clicks: left_clicks.clone(),
        right_clicks: right_clicks.clone(),
    });
    vcx.run_until_parked();
    assert!((probe.get() - 0.0).abs() < 1e-3);

    // Move pointer inside spoiler bounds.
    vcx.simulate_mouse_move(point(px(60.0), px(14.0)), None, Modifiers::default());
    vcx.run_until_parked();
    step_frames(vcx, 350);
    assert!(
        probe.get() > 0.98,
        "expected revealed progress near 1.0, got {}",
        probe.get()
    );

    // Move pointer outside spoiler bounds.
    vcx.simulate_mouse_move(point(px(300.0), px(200.0)), None, Modifiers::default());
    vcx.run_until_parked();
    step_frames(vcx, 350);
    assert!(
        probe.get() < 0.02,
        "expected veiled progress near 0.0, got {}",
        probe.get()
    );
}

#[gpui::test]
fn hover_retargets_cleanly_mid_transition(cx: &mut TestAppContext) {
    let probe = Rc::new(Cell::new(-1.0));
    let (_view, vcx) = cx.add_window_view(|_, _| SpoilerHost {
        probe: probe.clone(),
        left_clicks: Rc::new(Cell::new(0)),
        right_clicks: Rc::new(Cell::new(0)),
    });
    vcx.run_until_parked();

    vcx.simulate_mouse_move(point(px(60.0), px(14.0)), None, Modifiers::default());
    vcx.run_until_parked();
    step_frames(vcx, 60);
    let mid = probe.get();
    assert!(
        mid > 0.05 && mid < 0.95,
        "expected mid-transition progress, got {mid}"
    );

    vcx.simulate_mouse_move(point(px(300.0), px(200.0)), None, Modifiers::default());
    vcx.run_until_parked();
    step_frames(vcx, 350);
    assert!(
        probe.get() < 0.02,
        "expected re-veiled progress near 0.0 after retarget, got {}",
        probe.get()
    );
}

#[gpui::test]
fn reduce_motion_snaps_spoiler_immediately(cx: &mut TestAppContext) {
    let probe = Rc::new(Cell::new(-1.0));
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_view, vcx) = cx.add_window_view(|_, _| SpoilerHost {
        probe: probe.clone(),
        left_clicks: Rc::new(Cell::new(0)),
        right_clicks: Rc::new(Cell::new(0)),
    });
    vcx.run_until_parked();
    assert!((probe.get() - 0.0).abs() < 1e-3);

    vcx.simulate_mouse_move(point(px(60.0), px(14.0)), None, Modifiers::default());
    vcx.run_until_parked();
    assert!(
        (probe.get() - 1.0).abs() < 1e-3,
        "expected instant reveal under reduce_motion, got {}",
        probe.get()
    );

    vcx.simulate_mouse_move(point(px(300.0), px(200.0)), None, Modifiers::default());
    vcx.run_until_parked();
    assert!(
        (probe.get() - 0.0).abs() < 1e-3,
        "expected instant veil under reduce_motion, got {}",
        probe.get()
    );
}

#[gpui::test]
fn clicks_on_spoiler_propagate_to_parent_row(cx: &mut TestAppContext) {
    let left_clicks = Rc::new(Cell::new(0));
    let right_clicks = Rc::new(Cell::new(0));
    let (_view, vcx) = cx.add_window_view(|_, _| SpoilerHost {
        probe: Rc::new(Cell::new(-1.0)),
        left_clicks: left_clicks.clone(),
        right_clicks: right_clicks.clone(),
    });
    vcx.run_until_parked();

    vcx.simulate_click(point(px(60.0), px(14.0)), Modifiers::default());
    vcx.simulate_mouse_down(
        point(px(60.0), px(14.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(60.0), px(14.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    assert_eq!(left_clicks.get(), 1);
    assert_eq!(right_clicks.get(), 1);
}
