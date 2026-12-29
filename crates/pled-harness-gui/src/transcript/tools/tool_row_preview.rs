//! The live body of a write/edit that has streamed text but no diff yet: the newest lines of
//! what arrived, syntax-highlighted by the target file's extension with the same lexer the
//! diff view uses.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, StyledText, Window, div, px};
use pled_harness_render::syntax::{Lang, Lexer, Token, detect_lang};

use crate::theme::ActiveTheme as _;
use crate::widgets::code_block::line_syntax_highlights;

use super::ansi::tail_lines;
use super::model::ToolKind;
use super::tool_row::ToolRow;

#[cfg(test)]
#[path = "tool_row_preview_tests.rs"]
mod tool_row_preview_tests;

/// Lines of a streaming write kept on screen: the newest ones, so the card stays small
/// and the per-frame text work stays bounded however large the file grows.
pub(super) const STREAM_PREVIEW_LINES: usize = 12;

/// Lines lexed (output discarded) before the visible ones, so a block comment or multiline
/// string opened just above the window still colours it. The lexer carries only that one
/// piece of state between lines, but replaying the whole file on every streamed chunk would
/// make the cost grow with it; a construct opened further up than this restarts plain
/// (a transient preview, replaced by the real diff when the call ends).
const WARMUP_LINES: usize = 48;

/// Characters of a line that are lexed and drawn: the card is a nowrap, clipped strip, and
/// a minified blob must not turn into a giant text layout every frame.
const MAX_PREVIEW_LINE_CHARS: usize = 400;

/// One visible line and its highlight tokens (empty when the language is unknown).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PreviewLine {
    pub(super) text: String,
    pub(super) tokens: Vec<Token>,
}

/// The language of the file a live row writes: its header summary is the target path for
/// edit/write calls. A summary that is not a single path-like word is not trusted.
pub(super) fn preview_lang(kind: ToolKind, summary: &str) -> Option<Lang> {
    let path = summary.trim();
    if kind != ToolKind::Edit || path.is_empty() || path.contains(char::is_whitespace) {
        return None;
    }
    detect_lang(path)
}

/// The newest [`STREAM_PREVIEW_LINES`] lines of `output`, lexed with `lang`. The lines before
/// them (up to [`WARMUP_LINES`]) are lexed first for their carried state only.
pub(super) fn preview_lines(output: &str, lang: Option<Lang>) -> Vec<PreviewLine> {
    let visible = tail_lines(output, STREAM_PREVIEW_LINES);
    if visible.is_empty() {
        return Vec::new();
    }
    let region = tail_lines(output, STREAM_PREVIEW_LINES + WARMUP_LINES);
    // The window is a slice of the output: the lexer infers its start state from it.
    let mut lexer = lang.map(|lang| Lexer::for_fragment(lang, region));
    if let Some(lexer) = lexer.as_mut() {
        // `visible` is the tail of `region`; what precedes it ends with the newline between.
        let before = &region[..region.len() - visible.len()];
        if let Some(before) = before.strip_suffix('\n') {
            for line in before.split('\n') {
                lexer.lex_line(clip(line));
            }
        }
    }
    visible
        .split('\n')
        .map(|line| {
            let text = clip(line);
            let tokens = lexer
                .as_mut()
                .map(|lexer| lexer.lex_line(text))
                .unwrap_or_default();
            PreviewLine {
                text: text.to_owned(),
                tokens,
            }
        })
        .collect()
}

/// A line without its CR, cut to [`MAX_PREVIEW_LINE_CHARS`] characters.
fn clip(line: &str) -> &str {
    let line = line.strip_suffix('\r').unwrap_or(line);
    match line.char_indices().nth(MAX_PREVIEW_LINE_CHARS) {
        Some((cut, _)) => &line[..cut],
        None => line,
    }
}

/// Lexed lines remembered for one row, valid for one `(output length, language)` version:
/// streamed output only grows, so the length names the version and repaints that change
/// nothing (scroll, hover, other rows) reuse the lines.
#[derive(Default)]
struct PreviewCache {
    version: Option<(usize, Option<Lang>)>,
    lines: Rc<[PreviewLine]>,
}

impl PreviewCache {
    fn lines(&mut self, output: &str, lang: Option<Lang>) -> Rc<[PreviewLine]> {
        let version = (output.len(), lang);
        if self.version != Some(version) {
            self.lines = preview_lines(output, lang).into();
            self.version = Some(version);
        }
        Rc::clone(&self.lines)
    }
}

/// Body of a live write or edit that has streamed text but no diff yet, framed like the
/// expanded body (and like `render_diff_skeleton`).
pub(super) fn render_stream_preview(
    view: &ToolRow,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cache = window.use_keyed_state((view.id.clone(), "stream-preview"), cx, |_, _| {
        PreviewCache::default()
    });
    let lang = preview_lang(view.row.kind, &view.row.summary);
    let lines = cache.update(cx, |cache, _| cache.lines(&view.row.output, lang));

    let theme = cx.theme();
    let rows = lines.iter().map(|line| {
        let text = if line.text.is_empty() {
            " "
        } else {
            line.text.as_str()
        };
        let highlights = line_syntax_highlights(line.text.len(), &line.tokens, theme);
        div()
            .h(px(18.0))
            .child(StyledText::new(text.to_owned()).with_highlights(highlights))
    });
    div()
        .w_full()
        .min_w_0()
        .mt(theme.spacing.s2)
        .mb(theme.spacing.s8)
        .pl(if view.nested { px(44.0) } else { px(28.0) })
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .rounded(theme.components.tool_card.radius)
                .border(theme.components.tool_card.border_width)
                .border_color(theme.components.tool_card.border_color)
                .bg(theme.components.tool_card.bg)
                .overflow_hidden()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .line_height(px(18.0))
                .text_color(theme.fg_dim)
                .whitespace_nowrap()
                .flex()
                .flex_col()
                .children(rows),
        )
        .into_any_element()
}
