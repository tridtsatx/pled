//! Height budget of the model picker: how tall the modal is for a window and which of its
//! optional rows (Kind filter, key legend, wrapped chip rows) are kept when it is short.

/// Share of the window height the modal may take (the scrim keeps the rest as margin).
pub(super) const MODAL_MAX_H_FRAC: f32 = 0.84;

/// Below this modal height the header and footer would leave the list almost no room.
const COMPACT_BELOW_PX: f32 = 560.0;

/// The modal height for a window of `viewport_h`: the preferred height, never more than
/// [`MODAL_MAX_H_FRAC`] of the window.
pub(super) fn modal_height(viewport_h: f32, preferred: f32) -> f32 {
    preferred.min(viewport_h * MODAL_MAX_H_FRAC)
}

/// Whether a modal of `modal_h` is short enough to drop the Kind row and the key legend and
/// keep the chip rows on one scrolling line.
pub(super) fn is_compact(modal_h: f32) -> bool {
    modal_h < COMPACT_BELOW_PX
}

#[cfg(test)]
#[path = "picker_layout_tests.rs"]
mod picker_layout_tests;
