//! Custom GPUI `Element` painting single-line and soft-wrapped multi-line text,
//! selection quads, IME preedit underline, steady caret, and internal scroll thumb
//! for [`super::TextInput`].

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, AvailableSpace, BorderStyle, Bounds, ContentMask, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, GlobalElementId, Hsla, InspectorElementId, LayoutId, PaintQuad,
    Pixels, ShapedLine, SharedString, Size, Style, TextAlign, Window, fill, point, px, quad,
    relative, size, transparent_black,
};

use super::super::scrollbar_math::compute_thumb_geometry;
use super::geometry::{
    CARET_WIDTH, MultiLineLayout, TextInputLayout, build_text_runs, clamp_auto_height,
    scroll_x_for_cursor, scroll_y_for_cursor, shape_multiline_layout,
};
use super::{TextInput, mask_text_for_display, raw_to_masked_byte_offset};

const MULTILINE_RIGHT_GUTTER: f32 = 8.0;
const SCROLLBAR_THUMB_WIDTH: f32 = 4.0;
const SCROLLBAR_MIN_THUMB: f32 = 18.0;

/// Trait implemented by entities that host a [`TextInput`] core (both [`TextInput`]
/// itself and thin wrappers such as `InlineInput` and `Composer`).
pub trait TextInputHost: EntityInputHandler + 'static {
    fn text_input(&self) -> &TextInput;
    fn text_input_mut(&mut self) -> &mut TextInput;
}

pub(super) struct TextInputElement<V: TextInputHost> {
    input: Entity<V>,
    placeholder_color: Hsla,
    selection_color: Hsla,
    cursor_color: Hsla,
    scrollbar_color: Hsla,
    scrollbar_radius: Pixels,
    measured_multiline: Rc<RefCell<Option<MultiLineLayout>>>,
}

impl<V: TextInputHost> TextInputElement<V> {
    pub(super) fn new(
        input: Entity<V>,
        placeholder_color: Hsla,
        selection_color: Hsla,
        cursor_color: Hsla,
        scrollbar_color: Hsla,
        scrollbar_radius: Pixels,
    ) -> Self {
        Self {
            input,
            placeholder_color,
            selection_color,
            cursor_color,
            scrollbar_color,
            scrollbar_radius,
            measured_multiline: Rc::new(RefCell::new(None)),
        }
    }
}

enum PrepaintLayout {
    Single(Box<ShapedLine>),
    Multi(MultiLineLayout),
}

pub(super) struct TextInputPrepaint {
    layout: Option<PrepaintLayout>,
    scroll_x: Pixels,
    scroll_y: Pixels,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    scrollbar_thumb: Option<PaintQuad>,
    line_height: Pixels,
}

impl<V: TextInputHost> Element for TextInputElement<V> {
    type RequestLayoutState = ();
    type PrepaintState = TextInputPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let host = self.input.read(cx);
        let input = host.text_input();
        let line_height = input.line_height;

        if !input.is_multiline() {
            let mut style = Style::default();
            style.size.width = relative(1.0).into();
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }

        let is_empty = input.buffer.is_empty();
        let display_text: SharedString = if is_empty {
            input.placeholder.clone()
        } else {
            SharedString::from(input.buffer.text().to_owned())
        };
        let marked_range = input.buffer.marked_range();
        let min_height = input.min_height;
        let max_height = input.max_height;
        let fallback_w = input
            .last_bounds
            .map_or(px(400.0), |bounds| bounds.size.width);

        let text_style = window.text_style();
        let font = text_style.font();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let text_color = if is_empty {
            self.placeholder_color
        } else {
            text_style.color
        };

        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        let measured_slot = self.measured_multiline.clone();

        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, _cx| {
                let avail_w = known_dimensions
                    .width
                    .or(match available_space.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    })
                    .unwrap_or(fallback_w)
                    .max(px(1.0));
                let wrap_w = (avail_w - px(MULTILINE_RIGHT_GUTTER)).max(px(1.0));
                let layout = shape_multiline_layout(
                    display_text.clone(),
                    is_empty,
                    marked_range.as_ref(),
                    font.clone(),
                    font_size,
                    text_color,
                    line_height,
                    wrap_w,
                    window,
                );
                let height = px(clamp_auto_height(
                    f32::from(layout.content_height),
                    f32::from(min_height),
                    f32::from(max_height),
                ));
                *measured_slot.borrow_mut() = Some(layout);
                Size {
                    width: avail_w,
                    height,
                }
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let host = self.input.read(cx);
        let input = host.text_input();
        let is_empty = input.buffer.is_empty();
        let selected_range = input.buffer.selected_range();
        let cursor_offset = input.buffer.cursor_offset();
        let marked_range = input.buffer.marked_range();
        let line_height = input.line_height;
        let style = window.text_style();
        let font = style.font();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let masked = input.is_masked() && !input.is_multiline();
        let (display_text, text_color): (SharedString, Hsla) = if is_empty {
            (input.placeholder.clone(), self.placeholder_color)
        } else if masked {
            (
                SharedString::from(mask_text_for_display(input.buffer.text())),
                style.color,
            )
        } else {
            (
                SharedString::from(input.buffer.text().to_owned()),
                style.color,
            )
        };

        if !input.is_multiline() {
            let (display_selected_range, display_cursor_offset, display_marked) = if masked
                && !is_empty
            {
                let raw = input.buffer.text();
                let sel = raw_to_masked_byte_offset(raw, selected_range.start)
                    ..raw_to_masked_byte_offset(raw, selected_range.end);
                let cur = raw_to_masked_byte_offset(raw, cursor_offset);
                let marked = marked_range.as_ref().map(|r| {
                    raw_to_masked_byte_offset(raw, r.start)..raw_to_masked_byte_offset(raw, r.end)
                });
                (sel, cur, marked)
            } else {
                (selected_range, cursor_offset, marked_range)
            };
            return self.prepaint_single_line(
                display_text,
                is_empty,
                display_marked.as_ref(),
                display_selected_range,
                display_cursor_offset,
                input.scroll_x,
                font,
                font_size,
                text_color,
                line_height,
                bounds,
                window,
            );
        }

        let wrap_w = (bounds.size.width - px(MULTILINE_RIGHT_GUTTER)).max(px(1.0));
        let layout = match self.measured_multiline.borrow_mut().take() {
            Some(existing) if (f32::from(existing.wrap_width) - f32::from(wrap_w)).abs() <= 0.5 => {
                existing
            }
            _ => shape_multiline_layout(
                display_text,
                is_empty,
                marked_range.as_ref(),
                font,
                font_size,
                text_color,
                line_height,
                wrap_w,
                window,
            ),
        };

        let (cursor_x, cursor_top, cursor_h) = if is_empty {
            (px(0.0), px(0.0), line_height)
        } else {
            layout.caret_position(cursor_offset)
        };

        let viewport_h = f32::from(bounds.size.height);
        let content_h = f32::from(layout.content_height);
        let max_scroll = (content_h - viewport_h).max(0.0);
        let scroll_y_f = if input.reveal_cursor {
            scroll_y_for_cursor(
                f32::from(input.scroll_y),
                f32::from(cursor_top),
                f32::from(cursor_top + cursor_h),
                viewport_h,
                content_h,
            )
        } else {
            f32::from(input.scroll_y).clamp(0.0, max_scroll)
        };
        let scroll_y = px(scroll_y_f);

        let (selections, cursor) = if selected_range.is_empty() || is_empty {
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(
                            bounds.left() + cursor_x,
                            bounds.top() + cursor_top - scroll_y,
                        ),
                        size(px(CARET_WIDTH), cursor_h),
                    ),
                    self.cursor_color,
                )),
            )
        } else {
            let quads = layout
                .selection_bounds_for_utf8_range(selected_range, bounds, scroll_y)
                .into_iter()
                .map(|rect| fill(rect, self.selection_color))
                .collect();
            (quads, None)
        };

        let scrollbar_thumb = compute_thumb_geometry(
            viewport_h,
            viewport_h,
            max_scroll,
            -scroll_y_f,
            SCROLLBAR_MIN_THUMB,
        )
        .map(|geom| {
            let thumb_bounds = Bounds::new(
                point(
                    bounds.right() - px(SCROLLBAR_THUMB_WIDTH),
                    bounds.top() + px(geom.thumb_start),
                ),
                size(px(SCROLLBAR_THUMB_WIDTH), px(geom.thumb_len)),
            );
            quad(
                thumb_bounds,
                self.scrollbar_radius,
                self.scrollbar_color,
                px(0.0),
                transparent_black(),
                BorderStyle::Solid,
            )
        });

        TextInputPrepaint {
            layout: Some(PrepaintLayout::Multi(layout)),
            scroll_x: px(0.0),
            scroll_y,
            cursor,
            selections,
            scrollbar_thumb,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, is_empty, pending_ime) = {
            let host = self.input.read(cx);
            let input = host.text_input();
            (
                input.focus_handle.clone(),
                input.buffer.is_empty(),
                input.pending_ime_notify,
            )
        };

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if pending_ime {
            window.notify_text_input_changed(&focus_handle);
        }

        let scroll_x = prepaint.scroll_x;
        let scroll_y = prepaint.scroll_y;
        let line_height = prepaint.line_height;
        let layout = prepaint.layout.take();
        let selections = std::mem::take(&mut prepaint.selections);
        let cursor = prepaint.cursor.take();
        let scrollbar_thumb = prepaint.scrollbar_thumb.take();

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for selection in selections {
                window.paint_quad(selection);
            }
            match layout.as_ref() {
                Some(PrepaintLayout::Single(shaped)) => {
                    let _ = shaped.paint(
                        point(bounds.left() - scroll_x, bounds.top()),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                Some(PrepaintLayout::Multi(ml)) => {
                    let mut y = bounds.top() - scroll_y;
                    for line in &ml.lines {
                        let line_h = line.size(line_height).height;
                        if y + line_h >= bounds.top() && y <= bounds.bottom() {
                            let _ = line.paint(
                                point(bounds.left(), y),
                                line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                        y += line_h;
                    }
                }
                None => {}
            }
            if focus_handle.is_focused(window)
                && let Some(cursor_quad) = cursor
            {
                window.paint_quad(cursor_quad);
            }
            if let Some(thumb) = scrollbar_thumb {
                window.paint_quad(thumb);
            }
        });

        let saved_layout = if is_empty {
            None
        } else {
            layout.map(|l| match l {
                PrepaintLayout::Single(line) => TextInputLayout::SingleLine(line),
                PrepaintLayout::Multi(ml) => TextInputLayout::MultiLine(ml),
            })
        };

        self.input.update(cx, |host, _cx| {
            host.text_input_mut()
                .commit_paint(saved_layout, bounds, scroll_x, scroll_y);
        });
    }
}

impl<V: TextInputHost> TextInputElement<V> {
    #[allow(clippy::too_many_arguments)]
    fn prepaint_single_line(
        &self,
        display_text: SharedString,
        is_empty: bool,
        marked_range: Option<&Range<usize>>,
        selected_range: Range<usize>,
        cursor_offset: usize,
        prev_scroll_x: Pixels,
        font: gpui::Font,
        font_size: Pixels,
        text_color: Hsla,
        line_height: Pixels,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> TextInputPrepaint {
        let mut display_text = display_text;
        let runs = build_text_runs(
            &display_text,
            is_empty,
            marked_range,
            font.clone(),
            text_color,
        );
        let mut line =
            window
                .text_system()
                .shape_line(display_text.clone(), font_size, &runs, None);
        if is_empty && line.width > bounds.size.width && bounds.size.width > px(8.0) {
            let chars: Vec<char> = display_text.chars().collect();
            let mut lo = 0usize;
            let mut hi = chars.len();
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                let mut candidate: String = chars[..mid].iter().collect();
                candidate.push('…');
                let c_runs = build_text_runs(&candidate, true, None, font.clone(), text_color);
                let shaped = window.text_system().shape_line(
                    SharedString::from(candidate),
                    font_size,
                    &c_runs,
                    None,
                );
                if shaped.width <= bounds.size.width {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let mut final_text: String = chars[..lo].iter().collect();
            final_text.push('…');
            display_text = SharedString::from(final_text);
            let f_runs = build_text_runs(&display_text, true, None, font, text_color);
            line = window
                .text_system()
                .shape_line(display_text, font_size, &f_runs, None);
        }
        let cursor_pos = if is_empty {
            px(0.0)
        } else {
            line.x_for_index(cursor_offset)
        };
        let scroll_x = px(scroll_x_for_cursor(
            f32::from(prev_scroll_x),
            f32::from(cursor_pos),
            f32::from(bounds.size.width),
        ));
        let (selections, cursor) = if selected_range.is_empty() || is_empty {
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos - scroll_x, bounds.top()),
                        size(px(CARET_WIDTH), bounds.size.height),
                    ),
                    self.cursor_color,
                )),
            )
        } else {
            (
                vec![fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start) - scroll_x,
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end) - scroll_x,
                            bounds.bottom(),
                        ),
                    ),
                    self.selection_color,
                )],
                None,
            )
        };
        TextInputPrepaint {
            layout: Some(PrepaintLayout::Single(Box::new(line))),
            scroll_x,
            scroll_y: px(0.0),
            cursor,
            selections,
            scrollbar_thumb: None,
            line_height,
        }
    }
}
