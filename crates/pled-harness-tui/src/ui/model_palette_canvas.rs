//! The model picker's paint surface: positioned strings and fills, copied
//! into the buffer clipped to the box, and the two style helpers every part
//! of the picker draws with.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use pled_harness_render::{RenderOptions, display_width};

/// Positioned strings and fills, clipped to the box when drawn.
pub(crate) struct Canvas {
    clip: Rect,
    ops: Vec<Op>,
}

enum Op {
    Text {
        x: u16,
        y: u16,
        text: String,
        style: Style,
    },
    Fill {
        area: Rect,
        style: Style,
    },
}

impl Canvas {
    pub(crate) fn new(clip: Rect) -> Self {
        Self {
            clip,
            ops: Vec::new(),
        }
    }

    /// `text` from `x`; returns the column after it.
    pub(crate) fn put(&mut self, x: u16, y: u16, text: &str, style: Style) -> u16 {
        let end = x.saturating_add(u16::try_from(display_width(text)).unwrap_or(u16::MAX));
        if !text.is_empty() {
            self.ops.push(Op::Text {
                x,
                y,
                text: text.to_string(),
                style,
            });
        }
        end
    }

    /// `text` ending just before `end`; returns its first column.
    pub(crate) fn rput(&mut self, end: u16, y: u16, text: &str, style: Style) -> u16 {
        let x = end.saturating_sub(u16::try_from(display_width(text)).unwrap_or(u16::MAX));
        self.put(x, y, text, style);
        x
    }

    pub(crate) fn fill(&mut self, area: Rect, style: Style) {
        self.ops.push(Op::Fill { area, style });
    }

    pub(crate) fn draw(&self, frame: &mut Frame) {
        let clip = self.clip.intersection(frame.area());
        let buf = frame.buffer_mut();
        for op in &self.ops {
            match op {
                Op::Text { x, y, text, style } => {
                    if *y < clip.y || *y >= clip.bottom() || *x < clip.x || *x >= clip.right() {
                        continue;
                    }
                    buf.set_stringn(*x, *y, text, usize::from(clip.right() - *x), *style);
                }
                Op::Fill { area, style } => buf.set_style(area.intersection(clip), *style),
            }
        }
    }
}

/// `unicode` unless the terminal is `ascii_only`.
pub(crate) fn glyph(
    opts: &RenderOptions,
    unicode: &'static str,
    ascii: &'static str,
) -> &'static str {
    if opts.glyphs.ascii { ascii } else { unicode }
}

/// A span's style on the selection bar. A bar with a background of its own
/// keeps every span's colour over it; a bar drawn with `REVERSED` (ANSI-16,
/// mono), or with no background at all, takes the bar's style alone, so the
/// row is one uniform bar rather than a patchwork.
pub(crate) fn on_bar(style: Style, selected: bool, opts: &RenderOptions) -> Style {
    if !selected {
        return style;
    }
    let bar = opts.theme.selected_bg;
    if bar.bg.is_some() && !bar.add_modifier.contains(Modifier::REVERSED) {
        style
    } else {
        bar
    }
}
