//! The element that lays out, paints and registers the input handler for a [`TextField`].

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, InspectorElementId, LayoutId, PaintQuad, Pixels, Point, SharedString, Style,
    TextAlign, TextRun, TextStyle, UnderlineStyle, Window, WrappedLine, fill, hsla, point, px,
    relative, rgb, rgba, size,
};

use super::text_field::TextField;

/// Where the last paint put the text: for taps and the IME's geometry queries.
pub struct Layout {
    pub bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    /// Each paragraph with the byte offset where it starts in the content.
    pub lines: Vec<(usize, WrappedLine)>,
}

pub struct FieldElement {
    pub field: Entity<TextField>,
}

pub struct Prepaint {
    layout: Layout,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll: Point<Pixels>,
}

/// The paragraphs of the field's text (its placeholder when empty), shaped to `width` when the
/// field wraps.
fn shape(
    field: &TextField,
    style: &TextStyle,
    rem: Pixels,
    width: Pixels,
    window: &Window,
) -> Vec<(usize, WrappedLine)> {
    let empty = field.content.is_empty();
    let text: SharedString = if empty {
        field.placeholder()
    } else {
        field.content.clone().into()
    };
    let color = if empty {
        hsla(0., 0., 1., 0.35)
    } else {
        style.color
    };
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    // The composition being typed is underlined.
    let runs = match field.marked.as_ref().filter(|_| !empty) {
        Some(marked) => [
            TextRun {
                len: marked.start,
                ..run.clone()
            },
            TextRun {
                len: marked.len(),
                underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: text.len() - marked.end,
                ..run
            },
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect(),
        None => vec![run],
    };
    let wrap = field.config.wrap.then_some(width);
    let shaped = window
        .text_system()
        .shape_text(text, style.font_size.to_pixels(rem), &runs, wrap, None)
        .unwrap_or_default();
    let mut start = 0;
    shaped
        .into_iter()
        .map(|line| {
            let entry = (start, line);
            start += entry.1.len() + 1;
            entry
        })
        .collect()
}

fn content_height(lines: &[(usize, WrappedLine)], line_height: Pixels) -> Pixels {
    lines
        .iter()
        .map(|(_, line)| line.size(line_height).height)
        .fold(Pixels::ZERO, |sum, height| sum + height)
}

impl Layout {
    /// Where a byte offset sits, relative to the element's origin, unscrolled. The placeholder
    /// has no positions: the cursor stays at the start.
    fn position_of(&self, index: usize, placeholder: bool) -> Point<Pixels> {
        if placeholder {
            return Point::default();
        }
        let mut top = Pixels::ZERO;
        for (start, line) in &self.lines {
            if index <= start + line.len() {
                let local = line
                    .position_for_index(index - start, self.line_height)
                    .unwrap_or_default();
                return point(local.x, top + local.y);
            }
            top += line.size(self.line_height).height;
        }
        point(Pixels::ZERO, top)
    }
}

impl Element for FieldElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut layout_style = Style::default();
        layout_style.size.width = relative(1.).into();
        // The height is the text's, up to `max_lines`; the measure runs when the width is known.
        let style = window.text_style();
        let rem = window.rem_size();
        let field = self.field.clone();
        let layout =
            window.request_measured_layout(layout_style, move |known, available, window, cx| {
                let width = known
                    .width
                    .or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    })
                    .unwrap_or(px(0.));
                let line_height = style.line_height_in_pixels(rem);
                let field = field.read(cx);
                let lines = shape(field, &style, rem, width, window);
                let most = line_height * field.config.max_lines as f32;
                let height = content_height(&lines, line_height).clamp(line_height, most);
                size(width, height)
            });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let field = self.field.read(cx);
        let style = window.text_style();
        let line_height = window.line_height();
        let empty = field.content.is_empty();
        let lines = shape(field, &style, window.rem_size(), bounds.size.width, window);
        let layout = Layout {
            bounds,
            line_height,
            lines,
        };

        // Keep the cursor in view: scroll as little as it takes.
        let cursor_at = layout.position_of(field.cursor_offset(), empty);
        let total = content_height(&layout.lines, line_height);
        let mut scroll = field.scroll;
        scroll.y = if cursor_at.y < scroll.y {
            cursor_at.y
        } else if cursor_at.y + line_height > scroll.y + bounds.size.height {
            cursor_at.y + line_height - bounds.size.height
        } else {
            scroll.y
        }
        .clamp(Pixels::ZERO, (total - bounds.size.height).max(Pixels::ZERO));
        scroll.x = if field.config.wrap {
            Pixels::ZERO
        } else if cursor_at.x < scroll.x {
            cursor_at.x
        } else if cursor_at.x + px(2.) > scroll.x + bounds.size.width {
            cursor_at.x + px(2.) - bounds.size.width
        } else {
            scroll.x
        }
        .max(Pixels::ZERO);

        let to_window = |index: usize| bounds.origin + layout.position_of(index, empty) - scroll;
        let (selection, cursor) = if field.selected.is_empty() {
            let at = to_window(field.cursor_offset());
            let quad = fill(Bounds::new(at, size(px(2.), line_height)), rgb(0x8c8c8c));
            (Vec::new(), Some(quad))
        } else {
            let (from, to) = (
                to_window(field.selected.start),
                to_window(field.selected.end),
            );
            (selection_quads(from, to, bounds, line_height), None)
        };
        Prepaint {
            layout,
            selection,
            cursor,
            scroll,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus_handle_for_paint();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepaint.selection.drain(..) {
                window.paint_quad(quad);
            }
            let mut top = Pixels::ZERO;
            for (_, line) in &prepaint.layout.lines {
                let origin = bounds.origin + point(Pixels::ZERO, top) - prepaint.scroll;
                line.paint(
                    origin,
                    prepaint.layout.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
                top += line.size(prepaint.layout.line_height).height;
            }
            if focus.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        let layout = std::mem::replace(
            &mut prepaint.layout,
            Layout {
                bounds,
                line_height: Pixels::ZERO,
                lines: Vec::new(),
            },
        );
        let scroll = prepaint.scroll;
        self.field.update(cx, |field, _| {
            field.set_layout(layout);
            field.scroll = scroll;
        });
    }
}

/// Highlight rectangles from one window position to another: the rest of the first row, the
/// whole rows between, the start of the last.
fn selection_quads(
    from: Point<Pixels>,
    to: Point<Pixels>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
) -> Vec<PaintQuad> {
    let color = rgba(0x8c8c8c55);
    let row = |y: Pixels, left: Pixels, right: Pixels| {
        fill(
            Bounds::from_corners(point(left, y), point(right, y + line_height)),
            color,
        )
    };
    if from.y == to.y {
        return vec![row(from.y, from.x, to.x)];
    }
    let mut quads = vec![row(from.y, from.x, bounds.right())];
    let mut y = from.y + line_height;
    while y < to.y {
        quads.push(row(y, bounds.left(), bounds.right()));
        y += line_height;
    }
    quads.push(row(to.y, bounds.left(), to.x));
    quads
}
