//! The line the ladybug walks: the centre line of a rounded rectangle's border, parameterised
//! by arc length (clockwise on screen, starting at the middle of the top edge).

use std::f32::consts::{FRAC_PI_2, PI};

/// A point on the outline and the direction of travel there (radians, y down: `0` is +x).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub heading: f32,
}

#[derive(Clone, Copy)]
enum Seg {
    Line {
        from: (f32, f32),
        to: (f32, f32),
    },
    /// A clockwise quarter circle starting at angle `from` (screen angles, y down).
    Arc {
        centre: (f32, f32),
        r: f32,
        from: f32,
    },
}

impl Seg {
    fn len(self) -> f32 {
        match self {
            Self::Line { from, to } => (to.0 - from.0).hypot(to.1 - from.1),
            Self::Arc { r, .. } => r * FRAC_PI_2,
        }
    }

    /// The spot `at` units along this segment (`0..=len`).
    fn spot(self, at: f32) -> Spot {
        match self {
            Self::Line { from, to } => {
                let len = self.len().max(f32::EPSILON);
                let t = (at / len).clamp(0.0, 1.0);
                Spot {
                    x: from.0 + (to.0 - from.0) * t,
                    y: from.1 + (to.1 - from.1) * t,
                    heading: (to.1 - from.1).atan2(to.0 - from.0),
                }
            }
            Self::Arc { centre, r, from } => {
                let angle = from + at / r.max(f32::EPSILON);
                Spot {
                    x: centre.0 + r * angle.cos(),
                    y: centre.1 + r * angle.sin(),
                    heading: angle + FRAC_PI_2,
                }
            }
        }
    }
}

/// A rounded rectangle `w` by `h` with corner radius `r`, with its top-left at the origin.
pub struct Outline {
    segs: [Seg; 9],
    total: f32,
}

impl Outline {
    pub fn new(w: f32, h: f32, r: f32) -> Self {
        let (w, h) = (w.max(0.0), h.max(0.0));
        let r = r.clamp(0.0, w.min(h) / 2.0);
        let line = |from, to| Seg::Line { from, to };
        let arc = |centre, from| Seg::Arc { centre, r, from };
        let segs = [
            line((w / 2.0, 0.0), (w - r, 0.0)),
            arc((w - r, r), -FRAC_PI_2),
            line((w, r), (w, h - r)),
            arc((w - r, h - r), 0.0),
            line((w - r, h), (r, h)),
            arc((r, h - r), FRAC_PI_2),
            line((0.0, h - r), (0.0, r)),
            arc((r, r), PI),
            line((r, 0.0), (w / 2.0, 0.0)),
        ];
        let total = segs.iter().map(|seg| seg.len()).sum();
        Self { segs, total }
    }

    /// Length of one lap.
    pub fn length(&self) -> f32 {
        self.total
    }

    /// The spot `s` units along the outline; laps wrap around.
    pub fn at(&self, s: f32) -> Spot {
        if self.total <= f32::EPSILON {
            return Spot {
                x: 0.0,
                y: 0.0,
                heading: 0.0,
            };
        }
        let mut left = s.rem_euclid(self.total);
        for seg in self.segs {
            let len = seg.len();
            if left <= len {
                return seg.spot(left);
            }
            left -= len;
        }
        self.segs[0].spot(0.0)
    }
}

/// `angle` folded into `(-PI, PI]`, for comparing headings.
#[cfg(test)]
pub(super) fn wrap_angle(angle: f32) -> f32 {
    let a = angle.rem_euclid(2.0 * PI);
    if a > PI { a - 2.0 * PI } else { a }
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod outline_tests;
