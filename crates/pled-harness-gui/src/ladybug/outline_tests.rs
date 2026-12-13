use super::{Outline, wrap_angle};

#[test]
fn one_lap_is_the_rounded_rectangle_perimeter() {
    let outline = Outline::new(100.0, 40.0, 8.0);
    let want = 2.0 * (100.0 - 16.0) + 2.0 * (40.0 - 16.0) + std::f32::consts::TAU * 8.0;
    assert!(
        (outline.length() - want).abs() < 1e-3,
        "{}",
        outline.length()
    );
}

#[test]
fn starts_mid_top_edge_heading_right_and_wraps() {
    let outline = Outline::new(100.0, 40.0, 8.0);
    let start = outline.at(0.0);
    assert!((start.x - 50.0).abs() < 1e-3 && start.y.abs() < 1e-3);
    assert!(wrap_angle(start.heading).abs() < 1e-3);
    let lap = outline.at(outline.length());
    assert!((lap.x - start.x).abs() < 1e-2 && (lap.y - start.y).abs() < 1e-2);
    let back = outline.at(-1.0);
    assert!((back.x - 49.0).abs() < 1e-2);
}

#[test]
fn the_path_is_continuous_and_stays_on_the_border() {
    let (w, h, r) = (120.0, 50.0, 10.0);
    let outline = Outline::new(w, h, r);
    let mut prev = outline.at(0.0);
    let step = 0.5;
    let mut s = step;
    while s < outline.length() {
        let spot = outline.at(s);
        let jump = (spot.x - prev.x).hypot(spot.y - prev.y);
        assert!(jump <= step + 1e-2, "jump {jump} at {s}");
        // On the border: inside the box, and on an edge or a corner arc.
        assert!((-1e-3..=w + 1e-3).contains(&spot.x) && (-1e-3..=h + 1e-3).contains(&spot.y));
        let on_edge = spot.x.abs() < 1e-3
            || (spot.x - w).abs() < 1e-3
            || spot.y.abs() < 1e-3
            || (spot.y - h).abs() < 1e-3;
        assert!(
            on_edge || corner_distance(spot.x, spot.y, w, h, r),
            "{spot:?}"
        );
        // The heading is the direction the next step actually goes.
        let next = outline.at(s + 0.01);
        let want = (next.y - spot.y).atan2(next.x - spot.x);
        assert!(
            wrap_angle(spot.heading - want).abs() < 0.05,
            "heading at {s}"
        );
        prev = spot;
        s += step;
    }
}

/// Within a corner arc: `r` from that corner's circle centre.
fn corner_distance(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    [(r, r), (w - r, r), (w - r, h - r), (r, h - r)]
        .iter()
        .any(|(cx, cy)| ((x - cx).hypot(y - cy) - r).abs() < 1e-2)
}

#[test]
fn degenerate_boxes_do_not_panic() {
    let flat = Outline::new(0.0, 0.0, 5.0);
    assert_eq!(flat.at(3.0).x, 0.0);
    let pill = Outline::new(40.0, 10.0, 99.0);
    assert!(pill.length() > 0.0);
    let _ = pill.at(12.3);
}
