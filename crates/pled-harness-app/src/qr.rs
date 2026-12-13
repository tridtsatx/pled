//! QR codes for pairing: the module matrix, and a terminal rendering. The GUI draws the
//! same matrix with its own quads.

use qrcode::{Color, EcLevel, QrCode};

/// Modules of quiet zone around a code (the QR standard asks for four).
pub const QUIET_ZONE: usize = 4;

/// A QR code as a square grid of modules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    size: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    /// Encodes `text` at error-correction level M; `None` when it does not fit a code.
    pub fn encode(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
        let size = code.width();
        let dark = code
            .to_colors()
            .into_iter()
            .map(|color| color == Color::Dark)
            .collect();
        Some(Self { size, dark })
    }

    /// Modules per side, without the quiet zone.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether the module at `(x, y)` is dark; everything outside the code is light.
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }

    /// The code as text lines of half blocks (two module rows per line), quiet zone
    /// included. Drawn for a dark terminal: a lit cell is a *light* module, so the
    /// code reads as an inverted QR on a light frame, which phone scanners accept.
    pub fn half_block_lines(&self) -> Vec<String> {
        let total = self.size + 2 * QUIET_ZONE;
        let light = |x: usize, y: usize| {
            x < QUIET_ZONE
                || y < QUIET_ZONE
                || x >= QUIET_ZONE + self.size
                || y >= QUIET_ZONE + self.size
                || !self.is_dark(x - QUIET_ZONE, y - QUIET_ZONE)
        };
        (0..total)
            .step_by(2)
            .map(|y| {
                (0..total)
                    .map(|x| match (light(x, y), y + 1 < total && light(x, y + 1)) {
                        (true, true) => '\u{2588}',
                        (true, false) => '\u{2580}',
                        (false, true) => '\u{2584}',
                        (false, false) => ' ',
                    })
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "qr_tests.rs"]
mod qr_tests;
