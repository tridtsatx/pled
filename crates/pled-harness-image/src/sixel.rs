//! Sixel graphics protocol encoding via `icy_sixel` (quantette-based palette
//! quantization, DCS framing `ESC P … q` … `ESC \` included in the output).
//! Sizing and cropping live in [`crate::graphic`]: sixel draws device pixels,
//! so the caller hands over pixels already at the cell box size.

#[cfg(test)]
#[path = "sixel_tests.rs"]
mod sixel_tests;

/// Error diffusion for the palette dither: half the default 7/8. Measured on
/// the user's pasted screenshot (570x258 px) and two 710x396 px stand-ins,
/// 256 colours: 7-25% fewer bytes than the default (64.3 → 60.1 KB for the
/// screenshot, 113 → 98 KB UI-like, 240 → 199 KB noisy photo), and less dither
/// noise around text, which is what pasted images mostly are. Every scrolled
/// line re-sends a moved sixel whole, so its size is paid per line.
const DIFFUSION: f32 = 0.5;

/// Encode raw RGBA pixels as a Sixel escape sequence (DCS `ESC P … q` … `ESC \`).
pub fn encode_sixel_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<String, icy_sixel::SixelError> {
    icy_sixel::sixel_encode(
        rgba,
        width as usize,
        height as usize,
        &icy_sixel::EncodeOptions {
            diffusion: DIFFUSION,
            ..icy_sixel::EncodeOptions::default()
        },
    )
}
