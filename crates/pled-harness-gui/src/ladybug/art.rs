//! The ladybug as SVG, in layers that are tinted separately (the renderer takes one colour per
//! document): legs (with the feelers and a rim round the head), red dome, and the dark details (head,
//! spots, centre line).
//!
//! Drawn in a 24-unit square looking along +x, so rotating by the heading of the path points it
//! along the way. SVG goes through the same rasteriser as the UI icons, which gives exact edge
//! coverage; the two leg poses are the only things that change from frame to frame, so the
//! atlas holds three small sprites in all.

use std::fmt::Write as _;

/// The documents of one bug, rendered once per walk and owned by it.
pub struct Art {
    pub legs: [String; 2],
    pub dome: String,
    pub details: String,
}

/// Side of the drawing, in px, on screen.
pub const BUG_PX: f32 = 14.0;

const OPEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#;

/// Legs in x for the three pairs (rear, middle, front) and how far each leans along the way.
const LEGS: [(f32, f32); 3] = [(7.0, -1.6), (11.0, 0.0), (15.0, 1.6)];
/// Reach of a leg's foot along x in the forward / backward phase of its stride.
const FORWARD: f32 = 2.2;
const BACKWARD: f32 = -1.8;

impl Art {
    pub fn new() -> Self {
        Self {
            legs: [legs(false), legs(true)],
            dome: format!(
                r##"{OPEN}<ellipse cx="11" cy="12" rx="7.4" ry="6.6" fill="#000"/></svg>"##
            ),
            details: details(),
        }
    }
}

/// A tripod gait: the front and rear legs of one side and the middle leg of the other swing
/// together, then the other three.
fn legs(second: bool) -> String {
    let mut d = String::new();
    for (pair, (x, lean)) in LEGS.into_iter().enumerate() {
        for (side, sign) in [(0, -1.0_f32), (1, 1.0)] {
            // Pair 1 (the middle) moves with the opposite phase of pairs 0 and 2.
            let forward = (pair % 2 == side) ^ second;
            let reach = if forward { FORWARD } else { BACKWARD };
            let (y0, y1) = (12.0 + sign * 4.5, 12.0 + sign * 11.2);
            let _ = write!(d, "M{x:.2} {y0:.2}L{:.2} {y1:.2}", x + lean + reach);
        }
    }
    // The feelers go with the legs, and a rim under the head: on a dark card the black head
    // would otherwise vanish, so the legs' (lighter) colour outlines it.
    format!(
        r##"{OPEN}<circle cx="19.2" cy="12" r="3.7" fill="#000"/><path d="{d}M21 10.9L23.4 9.6M21 13.1L23.4 14.4" fill="none" stroke="#000" stroke-width="1.2" stroke-linecap="round"/></svg>"##
    )
}

fn details() -> String {
    let spots = [
        (7.0, 8.6, 1.3),
        (7.0, 15.4, 1.3),
        (12.4, 8.8, 1.15),
        (12.4, 15.2, 1.15),
    ];
    let mut svg = String::from(OPEN);
    // Head over the front of the dome, a line down the middle of the back, the spots.
    svg.push_str(r##"<circle cx="19.2" cy="12" r="2.8" fill="#000"/>"##);
    svg.push_str(r##"<rect x="3.8" y="11.35" width="13.2" height="1.3" fill="#000"/>"##);
    for (x, y, r) in spots {
        let _ = write!(svg, r##"<circle cx="{x}" cy="{y}" r="{r}" fill="#000"/>"##);
    }
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
#[path = "art_tests.rs"]
mod art_tests;
