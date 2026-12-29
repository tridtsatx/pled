//! Height budget of the model picker: how tall the modal is for a window and which of its
//! optional rows (Kind filter, key legend, wrapped chip rows) are kept when it is short.

/// Share of the window height the modal may take on roomy windows.
pub(super) const MODAL_MAX_H_FRAC: f32 = 0.84;
/// Share of the window height the modal may take on shorter windows (`< 760px`).
pub(super) const MODAL_MAX_H_FRAC_SHORT: f32 = 0.90;
/// Viewport height below which we reclaim vertical margin and allow a taller share.
pub(super) const SHORT_VIEWPORT_H_PX: f32 = 760.0;
/// Viewport width below which the picker collapses to single-pane (list or detail).
pub(super) const SINGLE_PANE_BELOW_W_PX: f32 = 740.0;

/// Below this modal height the header and footer tighten to preserve list room.
const COMPACT_BELOW_PX: f32 = 620.0;

/// The modal height for a window of `viewport_h`: the preferred height, never more than
/// the height-budget share of the window.
pub(super) fn modal_height(viewport_h: f32, preferred: f32) -> f32 {
    let frac = if viewport_h < SHORT_VIEWPORT_H_PX {
        MODAL_MAX_H_FRAC_SHORT
    } else {
        MODAL_MAX_H_FRAC
    };
    preferred.min(viewport_h * frac)
}

/// Max height fraction used for `modal_frame`.
pub(super) fn modal_max_h_frac(viewport_h: f32) -> f32 {
    if viewport_h < SHORT_VIEWPORT_H_PX {
        MODAL_MAX_H_FRAC_SHORT
    } else {
        MODAL_MAX_H_FRAC
    }
}

/// Whether a modal of `modal_h` uses compact chrome (one-line chip strip, tighter rows,
/// no key legend).
pub(super) fn is_compact(modal_h: f32) -> bool {
    modal_h < COMPACT_BELOW_PX
}

/// Whether a window of `viewport_w` collapses list + detail into a single pane.
pub(super) fn is_single_pane(viewport_w: f32) -> bool {
    viewport_w < SINGLE_PANE_BELOW_W_PX
}

#[cfg(test)]
#[path = "picker_layout_tests.rs"]
mod picker_layout_tests;
