//! Points → EMU and stage geometry for `.pptx` slides.
//!
//! Ported from plexify `apps/converter/src/pptx/geom.rs`.

use crate::frames::{STAGE_H, STAGE_W};

pub const EMU_PER_PT: f64 = 12_700.0;

pub fn emu(pt: f32) -> i64 {
    (f64::from(pt) * EMU_PER_PT).round() as i64
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_stage(&self) -> bool {
        self.x.abs() < 0.5
            && self.y.abs() < 0.5
            && self.w >= STAGE_W - 0.5
            && self.h >= STAGE_H - 0.5
    }
}

pub fn page_emu() -> (i64, i64) {
    (emu(STAGE_W), emu(STAGE_H))
}
