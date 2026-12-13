//! Pure geometry and target wrapper types for [`super::scrollbar::Scrollbar`].

use gpui::{ListState, Pixels, Point, ScrollHandle, Size};

/// Scroll axes rendered by a [`super::scrollbar::Scrollbar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxes {
    Vertical,
    Horizontal,
    #[default]
    Both,
}

impl ScrollAxes {
    pub(crate) fn shows_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }

    pub(crate) fn shows_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }
}

/// Target backing scroll state driven by a [`super::scrollbar::Scrollbar`].
#[derive(Clone)]
pub enum Scrollable {
    Handle(ScrollHandle),
    List(ListState),
}

impl From<ScrollHandle> for Scrollable {
    fn from(handle: ScrollHandle) -> Self {
        Self::Handle(handle)
    }
}

impl From<ListState> for Scrollable {
    fn from(state: ListState) -> Self {
        Self::List(state)
    }
}

impl Scrollable {
    pub(crate) fn offset(&self) -> Point<Pixels> {
        match self {
            Self::Handle(handle) => handle.offset(),
            Self::List(list) => list.scroll_px_offset_for_scrollbar(),
        }
    }

    pub(crate) fn max_offset(&self) -> Point<Pixels> {
        match self {
            Self::Handle(handle) => handle.max_offset(),
            Self::List(list) => list.max_offset_for_scrollbar(),
        }
    }

    pub(crate) fn viewport_size(&self, fallback: Size<Pixels>) -> Size<Pixels> {
        let size = match self {
            Self::Handle(handle) => handle.bounds().size,
            Self::List(list) => list.viewport_bounds().size,
        };
        if f32::from(size.width) > 0.0 && f32::from(size.height) > 0.0 {
            size
        } else {
            fallback
        }
    }

    pub(crate) fn set_offset(&self, offset: Point<Pixels>) {
        match self {
            Self::Handle(handle) => handle.set_offset(offset),
            Self::List(list) => list.set_offset_from_scrollbar(offset),
        }
    }

    pub(crate) fn drag_started(&self) {
        if let Self::List(list) = self {
            list.scrollbar_drag_started();
        }
    }

    pub(crate) fn drag_ended(&self) {
        if let Self::List(list) = self {
            list.scrollbar_drag_ended();
        }
    }
}

/// Computed thumb metrics along one axis in track-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbGeometry {
    pub track_start: f32,
    pub track_len: f32,
    pub thumb_start: f32,
    pub thumb_len: f32,
}

/// Computes thumb position and length along one axis, or `None` when content fits cleanly.
pub fn compute_thumb_geometry(
    track_len: f32,
    viewport_len: f32,
    max_scroll: f32,
    current_scroll_neg: f32,
    min_thumb_len: f32,
) -> Option<ThumbGeometry> {
    if max_scroll <= 0.5 || track_len <= 0.0 || viewport_len <= 0.0 {
        return None;
    }

    let total_content = viewport_len + max_scroll;
    let clamped_min = min_thumb_len.max(0.0).min(track_len);
    let raw_len = (viewport_len / total_content) * track_len;
    let thumb_len = raw_len.clamp(clamped_min, track_len);
    let travel = (track_len - thumb_len).max(0.0);
    let scrolled = (-current_scroll_neg).clamp(0.0, max_scroll);
    let thumb_start = if max_scroll > 0.0 {
        (scrolled / max_scroll) * travel
    } else {
        0.0
    };

    Some(ThumbGeometry {
        track_start: 0.0,
        track_len,
        thumb_start,
        thumb_len,
    })
}

/// Maps a window pointer coordinate along an axis back into positive scroll distance `0..=max_scroll`.
pub fn compute_scroll_offset_from_pointer(
    pointer_pos: f32,
    track_origin: f32,
    track_len: f32,
    thumb_len: f32,
    grab_offset: f32,
    max_scroll: f32,
) -> f32 {
    let travel = (track_len - thumb_len).max(0.0);
    if travel <= 0.0 || max_scroll <= 0.0 {
        return 0.0;
    }
    let thumb_start = (pointer_pos - track_origin - grab_offset).clamp(0.0, travel);
    (thumb_start / travel) * max_scroll
}

#[cfg(test)]
#[path = "scrollbar_tests.rs"]
mod scrollbar_tests;
