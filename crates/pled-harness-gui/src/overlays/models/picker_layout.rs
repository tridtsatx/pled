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
mod tests {
    use super::*;

    #[test]
    fn modal_never_exceeds_the_window_share() {
        assert_eq!(modal_height(1400.0, 700.0), 700.0);
        assert!((modal_height(610.0, 700.0) - 512.4).abs() < 0.01);
    }

    #[test]
    fn small_windows_are_compact() {
        assert!(is_compact(modal_height(610.0, 700.0)));
        assert!(!is_compact(modal_height(900.0, 700.0)));
    }
}
