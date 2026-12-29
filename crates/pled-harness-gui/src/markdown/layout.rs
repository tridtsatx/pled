//! Per-frame text/code layout registry, hit-testing, selection quad geometry, and
//! selectable GPUI wrapper elements.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Edges, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Length, Pixels, Point, ScrollHandle, SharedString, Size, Style,
    TextAlign, TextLayout, Window, fill, font, point, px, quad, relative, size, transparent_black,
};

use crate::theme::ActiveTheme as _;
use crate::widgets::code_block::code_block_gutter_width;

use super::selection::{DocPosition, DocRange};

const FALLBACK_MONO_ADVANCE: f32 = 7.5;

/// Live theme-derived metrics mirrored from `crate::widgets::CodeBlock`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CodeBlockMetrics {
    pub(crate) border: Pixels,
    pub(crate) header_height: Pixels,
    pub(crate) body_pad_x: Pixels,
    pub(crate) body_pad_y: Pixels,
    pub(crate) row_height: Pixels,
    pub(crate) gutter_width: Pixels,
}

/// Result of hit-testing a window pointer coordinate against the last painted markdown frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitTestResult {
    /// Pointer mapped to a document position.
    Position(DocPosition),
    /// Pointer landed on non-text interactive chrome (e.g. a code block header/copy button).
    IgnoredChrome,
    /// Document had no laid-out selectable blocks.
    Empty,
}

#[derive(Clone)]
pub(crate) enum BlockLayoutEntry {
    Text {
        block_ix: usize,
        layout: TextLayout,
        text_align: TextAlign,
        text_len: usize,
    },
    Code {
        block_ix: usize,
        bounds: Bounds<Pixels>,
        has_header: bool,
        metrics: CodeBlockMetrics,
        char_width: Pixels,
        x_scroll: ScrollHandle,
        text: SharedString,
    },
}

impl BlockLayoutEntry {
    fn block_ix(&self) -> usize {
        match self {
            Self::Text { block_ix, .. } | Self::Code { block_ix, .. } => *block_ix,
        }
    }

    fn text_len(&self) -> usize {
        match self {
            Self::Text { text_len, .. } => *text_len,
            Self::Code { text, .. } => text.len(),
        }
    }

    fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Text { layout, .. } => layout.bounds(),
            Self::Code { bounds, .. } => *bounds,
        }
    }
}

/// Frame-local layout geometry collected during `prepaint` for mouse hit-testing and
/// context-menu selection anchoring.
#[derive(Default)]
pub(crate) struct FrameBlockLayouts {
    entries: Vec<BlockLayoutEntry>,
}

impl FrameBlockLayouts {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn push(&mut self, entry: BlockLayoutEntry) {
        self.entries.push(entry);
    }

    /// Maps a window point to a document position.
    ///
    /// When `ignore_code_header` is `true` (on initial pointer press), clicks inside a
    /// code block's header bar return [`HitTestResult::IgnoredChrome`] so the embedded
    /// Copy button handles the click instead of starting a text selection.
    pub(crate) fn hit_test(
        &self,
        position: Point<Pixels>,
        ignore_code_header: bool,
    ) -> HitTestResult {
        if self.entries.is_empty() {
            return HitTestResult::Empty;
        }

        // 1. Exact bounding-box hit (handles multi-column table rows cleanly).
        for entry in &self.entries {
            let bounds = entry.bounds();
            if bounds.contains(&position) {
                if let BlockLayoutEntry::Code {
                    has_header: true,
                    metrics,
                    ..
                } = entry
                    && ignore_code_header
                    && position.y < bounds.top() + metrics.border + metrics.header_height
                {
                    return HitTestResult::IgnoredChrome;
                }
                return HitTestResult::Position(entry_position_for_point(entry, position));
            }
        }

        // 2. Above the first block or below the last block.
        let mut min_top = Pixels::MAX;
        let mut max_bottom = Pixels::MIN;
        let mut first_ix = 0usize;
        let mut last_ix = 0usize;
        for (ix, entry) in self.entries.iter().enumerate() {
            let b = entry.bounds();
            if b.top() < min_top {
                min_top = b.top();
                first_ix = ix;
            }
            if b.bottom() > max_bottom {
                max_bottom = b.bottom();
                last_ix = ix;
            }
        }

        if position.y < min_top {
            let first = &self.entries[first_ix];
            return HitTestResult::Position(DocPosition::new(first.block_ix(), 0));
        }
        if position.y > max_bottom {
            let last = &self.entries[last_ix];
            return HitTestResult::Position(DocPosition::new(last.block_ix(), last.text_len()));
        }

        // 3. Same vertical band as one or more blocks (margins / table cell gaps).
        let mut band_best: Option<(&BlockLayoutEntry, Pixels)> = None;
        for entry in &self.entries {
            let b = entry.bounds();
            if position.y >= b.top() && position.y <= b.bottom() {
                let dist_x = if position.x < b.left() {
                    b.left() - position.x
                } else if position.x > b.right() {
                    position.x - b.right()
                } else {
                    Pixels::ZERO
                };
                if band_best.is_none_or(|(_, best_d)| dist_x < best_d) {
                    band_best = Some((entry, dist_x));
                }
            }
        }
        if let Some((entry, _)) = band_best {
            return HitTestResult::Position(entry_position_for_point(entry, position));
        }

        // 4. Vertical gap between blocks: snap to the end of the nearest block above.
        let mut above_best: Option<(&BlockLayoutEntry, Pixels)> = None;
        for entry in &self.entries {
            let b = entry.bounds();
            if b.bottom() <= position.y {
                let dist_y = position.y - b.bottom();
                if above_best.is_none_or(|(_, best_d)| dist_y < best_d) {
                    above_best = Some((entry, dist_y));
                }
            }
        }
        if let Some((entry, _)) = above_best {
            return HitTestResult::Position(DocPosition::new(entry.block_ix(), entry.text_len()));
        }

        let first = &self.entries[first_ix];
        HitTestResult::Position(DocPosition::new(first.block_ix(), 0))
    }

    /// Computes the window-space bounding box enclosing all visual selection highlights
    /// for `range`, used to anchor a selection context menu popover.
    pub(crate) fn selection_bounds(&self, range: DocRange) -> Option<Bounds<Pixels>> {
        let mut union_bounds: Option<Bounds<Pixels>> = None;
        let mut include = |rect: Bounds<Pixels>| {
            union_bounds = Some(match union_bounds {
                Some(acc) => acc.union(&rect),
                None => rect,
            });
        };

        for entry in &self.entries {
            let Some(local_range) = range.block_range(entry.block_ix(), entry.text_len()) else {
                continue;
            };
            match entry {
                BlockLayoutEntry::Text {
                    layout, text_align, ..
                } => {
                    for_each_text_layout_rect(layout, *text_align, local_range, &mut include);
                }
                BlockLayoutEntry::Code {
                    bounds,
                    has_header,
                    metrics,
                    char_width,
                    x_scroll,
                    text,
                    ..
                } => {
                    for rect in code_block_selection_rects(
                        *bounds,
                        *has_header,
                        *metrics,
                        *char_width,
                        x_scroll.offset().x,
                        text,
                        local_range,
                    ) {
                        include(rect);
                    }
                }
            }
        }

        union_bounds
    }
}

/// Custom element wrapping `StyledText` or `InteractiveText` to paint rounded inline-code
/// chips and selection highlights beneath the foreground glyphs, and register its layout
/// for cross-block selection hit-testing.
pub(crate) struct SelectableTextElement {
    inner: AnyElement,
    layout: TextLayout,
    block_ix: usize,
    text_len: usize,
    text_align: TextAlign,
    stretch_width: bool,
    code_ranges: Vec<Range<usize>>,
    selection_range: Option<Range<usize>>,
    code_chip_bg: Hsla,
    code_chip_radius: Pixels,
    selection_bg: Hsla,
    frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
}

pub(crate) struct SelectableTextConfig {
    pub(crate) inner: AnyElement,
    pub(crate) layout: TextLayout,
    pub(crate) block_ix: usize,
    pub(crate) text_len: usize,
    pub(crate) text_align: TextAlign,
    pub(crate) stretch_width: bool,
    pub(crate) code_ranges: Vec<Range<usize>>,
    pub(crate) selection_range: Option<Range<usize>>,
    pub(crate) code_chip_bg: Hsla,
    pub(crate) code_chip_radius: Pixels,
    pub(crate) selection_bg: Hsla,
    pub(crate) frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
}

impl SelectableTextElement {
    pub(crate) fn new(cfg: SelectableTextConfig) -> Self {
        Self {
            inner: cfg.inner,
            layout: cfg.layout,
            block_ix: cfg.block_ix,
            text_len: cfg.text_len,
            text_align: cfg.text_align,
            stretch_width: cfg.stretch_width,
            code_ranges: cfg.code_ranges,
            selection_range: cfg.selection_range,
            code_chip_bg: cfg.code_chip_bg,
            code_chip_radius: cfg.code_chip_radius,
            selection_bg: cfg.selection_bg,
            frame_layouts: cfg.frame_layouts,
        }
    }
}

impl Element for SelectableTextElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        let child_layout = self.inner.request_layout(window, cx);
        let style = if self.stretch_width {
            Style {
                size: Size {
                    width: Length::Definite(relative(1.0)),
                    height: Length::Auto,
                },
                min_size: Size {
                    width: px(0.0).into(),
                    height: Length::Auto,
                },
                ..Style::default()
            }
        } else {
            Style::default()
        };
        let layout_id = window.request_layout(style, [child_layout], cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
        self.frame_layouts
            .borrow_mut()
            .push(BlockLayoutEntry::Text {
                block_ix: self.block_ix,
                layout: self.layout.clone(),
                text_align: self.text_align,
                text_len: self.text_len,
            });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // 1. Rounded tinted background chips behind inline code spans.
        for code_range in &self.code_ranges {
            for_each_text_layout_rect(&self.layout, self.text_align, code_range.clone(), |rect| {
                let h_outset = px(2.0);
                let v_inset = rect.size.height * 0.1;
                let chip_bounds = Bounds {
                    origin: point(rect.origin.x - h_outset, rect.origin.y + v_inset),
                    size: size(
                        rect.size.width + h_outset * 2.0,
                        (rect.size.height - v_inset * 2.0).max(px(1.0)),
                    ),
                };
                window.paint_quad(quad(
                    chip_bounds,
                    self.code_chip_radius,
                    self.code_chip_bg,
                    Edges::default(),
                    transparent_black(),
                    BorderStyle::default(),
                ));
            });
        }

        // 2. Selection highlight quads painted below foreground glyphs (and above code chips).
        if let Some(sel) = &self.selection_range {
            for_each_text_layout_rect(&self.layout, self.text_align, sel.clone(), |rect| {
                window.paint_quad(fill(rect, self.selection_bg));
            });
        }

        // 3. Foreground glyphs, underlines, strikethroughs, and link click listeners.
        self.inner.paint(window, cx);
    }
}

/// Configuration for [`SelectableCodeBlockElement`].
pub(crate) struct SelectableCodeBlockConfig {
    pub(crate) inner: AnyElement,
    pub(crate) block_ix: usize,
    pub(crate) has_header: bool,
    pub(crate) show_line_numbers: bool,
    pub(crate) start_line: usize,
    pub(crate) text: SharedString,
    pub(crate) selection_range: Option<Range<usize>>,
    pub(crate) selection_overlay: Hsla,
    pub(crate) x_scroll: ScrollHandle,
    pub(crate) frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
}

/// Custom element wrapping `widgets::CodeBlock` so code blocks participate seamlessly in
/// cross-block selection hit-testing, highlight overlays, and selection bounds.
pub(crate) struct SelectableCodeBlockElement {
    inner: AnyElement,
    block_ix: usize,
    has_header: bool,
    show_line_numbers: bool,
    start_line: usize,
    text: SharedString,
    selection_range: Option<Range<usize>>,
    selection_overlay: Hsla,
    x_scroll: ScrollHandle,
    frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
}

impl SelectableCodeBlockElement {
    pub(crate) fn new(config: SelectableCodeBlockConfig) -> Self {
        Self {
            inner: config.inner,
            block_ix: config.block_ix,
            has_header: config.has_header,
            show_line_numbers: config.show_line_numbers,
            start_line: config.start_line.max(1),
            text: config.text,
            selection_range: config.selection_range,
            selection_overlay: config.selection_overlay,
            x_scroll: config.x_scroll,
            frame_layouts: config.frame_layouts,
        }
    }
}

impl Element for SelectableCodeBlockElement {
    type RequestLayoutState = ();
    type PrepaintState = (Pixels, CodeBlockMetrics);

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
        let child_layout = self.inner.request_layout(window, cx);
        let style = Style {
            size: Size {
                width: Length::Definite(relative(1.0)),
                height: Length::Auto,
            },
            min_size: Size {
                width: px(0.0).into(),
                height: Length::Auto,
            },
            ..Style::default()
        };
        let layout_id = window.request_layout(style, [child_layout], cx);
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
        self.inner.prepaint(window, cx);
        let theme = cx.theme();
        let style = &theme.components.code_block;
        let metrics = CodeBlockMetrics {
            border: style.border_width,
            header_height: style.header_height,
            body_pad_x: theme.spacing.s12,
            body_pad_y: px(10.0),
            row_height: style.row_height,
            gutter_width: if self.show_line_numbers {
                code_block_gutter_width(code_line_spans(&self.text).len(), self.start_line)
            } else {
                Pixels::ZERO
            },
        };
        let code_font_size = style.font_size;
        let mono_id = window
            .text_system()
            .resolve_font(&font(theme.fonts.mono.clone()));
        let char_width = window
            .text_system()
            .advance(mono_id, code_font_size, 'm')
            .ok()
            .map_or(px(FALLBACK_MONO_ADVANCE), |adv| adv.width)
            .max(px(1.0));

        self.frame_layouts
            .borrow_mut()
            .push(BlockLayoutEntry::Code {
                block_ix: self.block_ix,
                bounds,
                has_header: self.has_header,
                metrics,
                char_width,
                x_scroll: self.x_scroll.clone(),
                text: self.text.clone(),
            });
        (char_width, metrics)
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
        self.inner.paint(window, cx);
        if let Some(sel) = &self.selection_range {
            let (char_width, metrics) = *prepaint;
            let scroll_x = self.x_scroll.offset().x;
            for rect in code_block_selection_rects(
                bounds,
                self.has_header,
                metrics,
                char_width,
                scroll_x,
                &self.text,
                sel.clone(),
            ) {
                window.paint_quad(fill(rect, self.selection_overlay));
            }
        }
    }
}

fn alignment_offset_for_segment(
    available_width: Pixels,
    segment_start_x: Pixels,
    segment_end_x: Pixels,
    text_align: TextAlign,
) -> Pixels {
    let segment_width = segment_end_x - segment_start_x;
    match text_align {
        TextAlign::Left => Pixels::ZERO,
        TextAlign::Center => ((available_width - segment_width) / 2.0).max(Pixels::ZERO),
        TextAlign::Right => (available_width - segment_width).max(Pixels::ZERO),
    }
}

fn for_each_text_layout_rect(
    layout: &TextLayout,
    text_align: TextAlign,
    range: Range<usize>,
    mut f: impl FnMut(Bounds<Pixels>),
) {
    if range.start >= range.end {
        return;
    }

    let line_bounds = layout.bounds();
    let line_height = layout.line_height();
    let line_layouts = layout.line_layouts();
    let mut row_top = line_bounds.top();
    let mut line_start = 0usize;

    for wrapped_line in line_layouts {
        let line_end = line_start + wrapped_line.len();
        let line_height_total = wrapped_line.size(line_height).height;

        if line_start >= range.end {
            break;
        }
        if line_end <= range.start {
            row_top += line_height_total;
            line_start = line_end + 1;
            continue;
        }

        let unwrapped = &wrapped_line.unwrapped_layout;
        let mut sub_row_top = row_top;
        let mut row_start = line_start;
        let mut row_start_x = Pixels::ZERO;

        let row_ends = wrapped_line
            .wrap_boundaries()
            .iter()
            .filter_map(|boundary| {
                let glyph = unwrapped
                    .runs
                    .get(boundary.run_ix)
                    .and_then(|run| run.glyphs.get(boundary.glyph_ix))?;
                Some((line_start + glyph.index, glyph.position.x))
            })
            .chain([(line_end, unwrapped.width)]);

        for (row_end, row_end_x) in row_ends {
            let sel_start = range.start.max(row_start);
            let sel_end = range.end.min(row_end);
            if sel_start < sel_end {
                let align_offset = alignment_offset_for_segment(
                    line_bounds.size.width,
                    row_start_x,
                    row_end_x,
                    text_align,
                );
                let x_at = |idx: usize| {
                    line_bounds.left()
                        + align_offset
                        + unwrapped.x_for_index(idx.saturating_sub(line_start))
                        - row_start_x
                };
                f(Bounds::from_corners(
                    point(x_at(sel_start), sub_row_top),
                    point(x_at(sel_end), sub_row_top + line_height),
                ));
            }
            row_start = row_end;
            row_start_x = row_end_x;
            sub_row_top += line_height;
        }

        row_top += line_height_total;
        line_start = line_end + 1;
    }
}

fn entry_position_for_point(entry: &BlockLayoutEntry, position: Point<Pixels>) -> DocPosition {
    match entry {
        BlockLayoutEntry::Text {
            block_ix,
            layout,
            text_align,
            text_len,
        } => {
            let adjusted = adjust_point_for_alignment(layout, *text_align, position);
            let offset = match layout.index_for_position(adjusted) {
                Ok(ix) | Err(ix) => ix.min(*text_len),
            };
            DocPosition::new(*block_ix, offset)
        }
        BlockLayoutEntry::Code {
            block_ix,
            bounds,
            has_header,
            metrics,
            char_width,
            x_scroll,
            text,
        } => {
            let offset = hit_test_code_block(
                *bounds,
                *has_header,
                *metrics,
                *char_width,
                x_scroll.offset().x,
                text,
                position,
            );
            DocPosition::new(*block_ix, offset)
        }
    }
}

fn adjust_point_for_alignment(
    layout: &TextLayout,
    text_align: TextAlign,
    position: Point<Pixels>,
) -> Point<Pixels> {
    if text_align == TextAlign::Left {
        return position;
    }
    let Some(wrapped) = layout.line_layout_for_index(0) else {
        return position;
    };
    let bounds = layout.bounds();
    let line_height = layout.line_height();
    if line_height <= Pixels::ZERO {
        return position;
    }
    let rel_y = (position.y - bounds.top()).max(Pixels::ZERO);
    let row_ix = (rel_y / line_height) as usize;
    let boundaries = wrapped.wrap_boundaries();
    let unwrapped = &wrapped.unwrapped_layout;

    let x_of = |b_ix: usize| {
        boundaries.get(b_ix).and_then(|b| {
            unwrapped
                .runs
                .get(b.run_ix)
                .and_then(|r| r.glyphs.get(b.glyph_ix))
                .map(|g| g.position.x)
        })
    };

    let seg_start_x = if row_ix == 0 {
        Pixels::ZERO
    } else {
        x_of(row_ix - 1).unwrap_or(Pixels::ZERO)
    };
    let seg_end_x = x_of(row_ix).unwrap_or(unwrapped.width);
    let offset =
        alignment_offset_for_segment(bounds.size.width, seg_start_x, seg_end_x, text_align);
    point(position.x - offset, position.y)
}

pub(super) fn code_line_spans(text: &str) -> Vec<Range<usize>> {
    if text.is_empty() {
        return vec![Range { start: 0, end: 0 }];
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    for part in text.split('\n') {
        let trimmed = part.strip_suffix('\r').unwrap_or(part);
        lines.push(start..(start + trimmed.len()));
        start += part.len() + 1;
    }
    if lines.len() > 1
        && let Some(last) = lines.last()
        && last.start == last.end
        && text.ends_with('\n')
    {
        lines.pop();
    }
    lines
}

fn code_viewport_x(bounds: Bounds<Pixels>, metrics: CodeBlockMetrics) -> (Pixels, Pixels) {
    let left = bounds.left() + metrics.border + metrics.gutter_width;
    let right = (bounds.right() - metrics.border).max(left);
    (left, right)
}

fn code_body_origin(
    bounds: Bounds<Pixels>,
    has_header: bool,
    metrics: CodeBlockMetrics,
    scroll_x: Pixels,
) -> Point<Pixels> {
    let header_h = if has_header {
        metrics.header_height
    } else {
        Pixels::ZERO
    };
    point(
        bounds.left() + metrics.border + metrics.gutter_width + metrics.body_pad_x + scroll_x,
        bounds.top() + metrics.border + header_h + metrics.body_pad_y,
    )
}

fn hit_test_code_block(
    bounds: Bounds<Pixels>,
    has_header: bool,
    metrics: CodeBlockMetrics,
    char_width: Pixels,
    scroll_x: Pixels,
    text: &str,
    position: Point<Pixels>,
) -> usize {
    let lines = code_line_spans(text);
    let origin = code_body_origin(bounds, has_header, metrics, scroll_x);
    if position.y < origin.y {
        return 0;
    }
    let line_ix = ((position.y - origin.y) / metrics.row_height) as usize;
    if line_ix >= lines.len() {
        return text.len();
    }

    let line_range = &lines[line_ix];
    let line_str = &text[line_range.clone()];
    let (viewport_left, viewport_right) = code_viewport_x(bounds, metrics);
    if position.x < viewport_left {
        return line_range.start;
    }
    let clamped_x = position.x.min(viewport_right);
    if clamped_x <= origin.x {
        return line_range.start;
    }
    let col = (((clamped_x - origin.x) / char_width) + 0.5).max(0.0) as usize;
    let byte_in_line = line_str
        .char_indices()
        .nth(col)
        .map_or(line_str.len(), |(ix, _)| ix);
    line_range.start + byte_in_line
}

fn code_block_selection_rects(
    bounds: Bounds<Pixels>,
    has_header: bool,
    metrics: CodeBlockMetrics,
    char_width: Pixels,
    scroll_x: Pixels,
    text: &str,
    range: Range<usize>,
) -> Vec<Bounds<Pixels>> {
    if range.start >= range.end {
        return Vec::new();
    }
    let lines = code_line_spans(text);
    let origin = code_body_origin(bounds, has_header, metrics, scroll_x);
    let (viewport_left, viewport_right) = code_viewport_x(bounds, metrics);
    let max_bottom = (bounds.bottom() - metrics.border).max(origin.y);
    let mut rects = Vec::new();

    for (ix, line_range) in lines.iter().enumerate() {
        let line_top = origin.y + metrics.row_height * ix as f32;
        if line_top >= max_bottom {
            break;
        }
        let line_bottom = (line_top + metrics.row_height).min(max_bottom);

        let sel_start = range.start.max(line_range.start);
        let sel_end = range.end.min(line_range.end);
        let selects_newline = range.end > line_range.end && range.start <= line_range.end;

        if sel_start >= sel_end && !selects_newline {
            continue;
        }

        let line_str = &text[line_range.clone()];
        let start_cols = line_str
            [..line_str.floor_char_boundary(sel_start.saturating_sub(line_range.start))]
            .chars()
            .count();
        let end_cols = if sel_end > line_range.start {
            line_str[..line_str.ceil_char_boundary(sel_end.saturating_sub(line_range.start))]
                .chars()
                .count()
        } else {
            start_cols
        };
        let extra = usize::from(selects_newline && start_cols == end_cols);

        let left = (origin.x + char_width * start_cols as f32)
            .max(viewport_left)
            .min(viewport_right);
        let right = (origin.x + char_width * (end_cols + extra) as f32)
            .max(viewport_left)
            .min(viewport_right);
        if right > left {
            rects.push(Bounds::from_corners(
                point(left, line_top),
                point(right, line_bottom),
            ));
        }
    }

    rects
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod layout_tests;
