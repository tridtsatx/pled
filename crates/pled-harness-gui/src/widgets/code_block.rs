//! Monospace code block with disabled ligatures, optional line numbers, lexer syntax colors,
//! horizontal scroll + thin scrollbar, and clipboard copy button.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, ElementId, FontFeatures, FontWeight, HighlightStyle,
    IntoElement, Pixels, RenderOnce, ScrollHandle, SharedString, StyledText, Window, canvas,
    combine_highlights, div, px,
};
use pled_harness_i18n::t;
use pled_harness_render::syntax::{Lang, Lexer, Token, detect_lang};

use crate::icons::{check_icon, copy_icon};
use crate::theme::{ActiveTheme as _, Theme};

use super::scrollbar::Scrollbar;

/// Single lexed source line ready for rendering or further highlight merging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexedLine<'a> {
    pub line_number: usize,
    pub text: &'a str,
    pub tokens: Vec<Token>,
}

/// Resolves a `Lexer` from an explicit `Lang` or path/language hint string. `sample` is the
/// text about to be lexed: it can be a slice from inside a document, so the lexer infers where
/// it starts (e.g. inside an HTML `<script>` body whose opening tag is out of view).
pub fn resolve_lexer(lang: Option<Lang>, hint: Option<&str>, sample: &str) -> Option<Lexer> {
    if let Some(explicit) = lang {
        Some(Lexer::for_fragment(explicit, sample))
    } else {
        hint.and_then(|hint| Lexer::detect_fragment(hint, sample))
    }
}

/// Splits `code` into CRLF-trimmed lines and lexes each line sequentially so multi-line constructs
/// remain stateful across lines.
pub fn lex_code_lines<'a>(
    code: &'a str,
    lang: Option<Lang>,
    lang_hint: Option<&str>,
    start_line: usize,
) -> Vec<LexedLine<'a>> {
    let mut lexer = resolve_lexer(lang, lang_hint, code);
    let raw_lines: Vec<&'a str> = if code.is_empty() {
        vec![""]
    } else {
        code.split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect()
    };

    // Drop a single trailing empty entry produced by a terminating '\n' in non-empty input.
    let effective_lines = if raw_lines.len() > 1 && raw_lines.last().is_some_and(|l| l.is_empty()) {
        &raw_lines[..raw_lines.len() - 1]
    } else {
        &raw_lines[..]
    };

    effective_lines
        .iter()
        .enumerate()
        .map(|(ix, &text)| {
            let tokens = lexer
                .as_mut()
                .map(|lex| lex.lex_line(text))
                .unwrap_or_default();
            LexedLine {
                line_number: start_line.saturating_add(ix),
                text,
                tokens,
            }
        })
        .collect()
}

/// Shared slot updated by a `canvas` probe on the single active find match row/block.
pub type ActiveMatchBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Case-insensitive inline find highlight configuration shared by code, log, diff, and markdown views.
#[derive(Clone, Debug)]
pub struct FindHighlight {
    pub query: SharedString,
    /// Zero-based match ordinal within this widget to emphasize as the active hit.
    pub active_ordinal: Option<usize>,
    /// Optional bounds slot populated by the active match's prepaint probe for scroll-to-match.
    pub active_bounds: Option<ActiveMatchBounds>,
}

/// Default cap on collected find matches so pathological queries stay bounded.
pub const MAX_FIND_MATCHES: usize = 5_000;

/// Returns non-overlapping UTF-8-safe byte ranges in `text` matching `query` case-insensitively,
/// capped at `limit`. The boolean is `true` when additional matches were truncated.
pub fn find_match_ranges(text: &str, query: &str, limit: usize) -> (Vec<Range<usize>>, bool) {
    if query.is_empty() || text.is_empty() || limit == 0 {
        return (Vec::new(), false);
    }
    let needle_lower = query.to_lowercase();
    if needle_lower.is_ascii() {
        return find_ascii_ranges(text.as_bytes(), needle_lower.as_bytes(), limit);
    }
    find_unicode_ranges(text, &needle_lower, limit)
}

/// Counts non-overlapping case-insensitive matches in `text`, stopping at `limit + 1`.
pub fn count_find_matches(text: &str, query: &str, limit: usize) -> (usize, bool) {
    let (ranges, truncated) = find_match_ranges(text, query, limit);
    (ranges.len(), truncated)
}

fn find_ascii_ranges(hay: &[u8], needle: &[u8], limit: usize) -> (Vec<Range<usize>>, bool) {
    let mut out = Vec::new();
    let n = needle.len();
    let mut i = 0usize;
    while i + n <= hay.len() {
        if hay[i..i + n].eq_ignore_ascii_case(needle) {
            if out.len() >= limit {
                return (out, true);
            }
            out.push(i..i + n);
            i += n;
        } else {
            i += 1;
        }
    }
    (out, false)
}

fn find_unicode_ranges(text: &str, needle_lower: &str, limit: usize) -> (Vec<Range<usize>>, bool) {
    let mut folded = String::with_capacity(text.len());
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            let start = folded.len();
            folded.push(lower_ch);
            for _ in start..folded.len() {
                spans.push((orig_start, orig_end));
            }
        }
    }
    let mut out = Vec::new();
    let mut search_from = 0usize;
    let n = needle_lower.len();
    while let Some(rel) = folded[search_from..].find(needle_lower) {
        let start = search_from + rel;
        let end = start + n;
        let Some((orig_start, _)) = spans.get(start).copied() else {
            break;
        };
        let Some((_, orig_end)) = spans.get(end.saturating_sub(1)).copied() else {
            break;
        };
        if out.len() >= limit {
            return (out, true);
        }
        out.push(orig_start..orig_end);
        search_from = end;
    }
    (out, false)
}

/// Zero-size overlay probe recording the active find match's window bounds during prepaint.
pub fn active_match_probe(slot: ActiveMatchBounds) -> AnyElement {
    canvas(
        move |bounds, _window, _cx| {
            slot.set(Some(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Merges find highlight styles onto `base` syntax/inline highlights.
pub fn merge_find_highlights(
    base: Vec<(Range<usize>, HighlightStyle)>,
    matches: &[Range<usize>],
    active_local: Option<usize>,
    theme: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if matches.is_empty() {
        return base;
    }
    let find_hl = matches.iter().enumerate().map(|(ix, range)| {
        let is_active = active_local == Some(ix);
        let bg = if is_active {
            theme.yellow.opacity(0.55)
        } else {
            theme.yellow.opacity(0.24)
        };
        let color = is_active.then_some(theme.fg_strong);
        (
            range.clone(),
            HighlightStyle {
                background_color: Some(bg),
                color,
                ..HighlightStyle::default()
            },
        )
    });
    if base.is_empty() {
        find_hl.collect()
    } else {
        combine_highlights(base, find_hl).collect()
    }
}

/// Converts lexed `tokens` for a single line of `line_len` bytes into sorted, non-overlapping
/// GPUI `StyledText` highlight ranges.
pub fn line_syntax_highlights(
    line_len: usize,
    tokens: &[Token],
    theme: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut highlights = Vec::new();
    for token in tokens {
        let Some(kind) = token.kind else {
            continue;
        };
        let start = token.range.start.min(line_len);
        let end = token.range.end.min(line_len);
        if start < end {
            highlights.push((
                start..end,
                HighlightStyle {
                    color: Some(theme.syntax_color(kind)),
                    ..HighlightStyle::default()
                },
            ));
        }
    }
    highlights
}

fn lang_display_name(lang: Lang) -> &'static str {
    match lang {
        Lang::Rust => "rust",
        Lang::Python => "python",
        Lang::TypeScript => "typescript",
        Lang::Json => "json",
        Lang::Toml => "toml",
        Lang::Yaml => "yaml",
        Lang::Bash => "bash",
        Lang::Markdown => "markdown",
        Lang::Http => "http",
        Lang::Java => "java",
        Lang::Kotlin => "kotlin",
        Lang::C => "c",
        Lang::Cpp => "cpp",
        Lang::CSharp => "csharp",
        Lang::Go => "go",
        Lang::Swift => "swift",
        Lang::Scala => "scala",
        Lang::Dart => "dart",
        Lang::Php => "php",
        Lang::Groovy => "groovy",
        Lang::Html => "html",
        Lang::Css => "css",
        Lang::Ruby => "ruby",
        Lang::Sql => "sql",
    }
}

fn hash_str(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Width of the pinned line-number gutter for a block with `line_count` lines starting at
/// `start_line`.
pub fn code_block_gutter_width(line_count: usize, start_line: usize) -> Pixels {
    let max_line_no = start_line.saturating_add(line_count.saturating_sub(1));
    let digits = format!("{max_line_no}").len().max(2);
    px((digits as f32 * 8.0) + 20.0)
}

struct CodeBlockState {
    x_scroll: ScrollHandle,
    y_scroll: ScrollHandle,
    copied_hash: Option<u64>,
}

/// Syntax-highlighted monospace code block with horizontal scroll and clipboard copy.
#[derive(IntoElement)]
pub struct CodeBlock {
    id: ElementId,
    code: SharedString,
    lang: Option<Lang>,
    lang_hint: Option<SharedString>,
    title: Option<SharedString>,
    show_header: bool,
    show_line_numbers: bool,
    show_copy_button: bool,
    start_line: usize,
    max_height: Option<Pixels>,
    x_scroll_handle: Option<ScrollHandle>,
    find_highlight: Option<FindHighlight>,
    wrap_lines: bool,
}

impl CodeBlock {
    /// Shares an external horizontal scroll handle so wrappers (e.g. selectable code blocks)
    /// can stay aligned with the scrolled viewport.
    pub fn x_scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.x_scroll_handle = Some(handle);
        self
    }

    /// Scrolls sideways through `handle`, so a test can read the overflow.
    #[cfg(test)]
    pub(crate) fn x_scroll_probe(self, handle: ScrollHandle) -> Self {
        self.x_scroll_handle(handle)
    }

    /// Creates a code block displaying `code`.
    pub fn new(id: impl Into<ElementId>, code: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            code: code.into(),
            lang: None,
            lang_hint: None,
            title: None,
            show_header: true,
            show_line_numbers: false,
            show_copy_button: true,
            start_line: 1,
            max_height: None,
            x_scroll_handle: None,
            find_highlight: None,
            wrap_lines: false,
        }
    }

    /// Wraps long lines inside the container width instead of scrolling sideways.
    /// Kept `false` by default so syntax-highlighted source files keep horizontal scrolling.
    pub fn wrap_lines(mut self, wrap: bool) -> Self {
        self.wrap_lines = wrap;
        self
    }

    /// Highlights case-insensitive find matches inside this block (zero overhead when `None`).
    pub fn find_highlight(mut self, highlight: Option<FindHighlight>) -> Self {
        self.find_highlight = highlight.filter(|h| !h.query.is_empty());
        self
    }

    /// Sets an explicit syntax lexer language.
    pub fn lang(mut self, lang: Lang) -> Self {
        self.lang = Some(lang);
        self
    }

    /// Sets a filename or language tag used for syntax detection and default header label.
    pub fn lang_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.lang_hint = Some(hint.into());
        self
    }

    /// Overrides the header title shown in the top-left corner.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Shows or hides the header bar containing the title/language and copy button.
    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    /// Shows or hides the pinned left line-number gutter.
    pub fn show_line_numbers(mut self, show: bool) -> Self {
        self.show_line_numbers = show;
        self
    }

    /// Shows or hides the clipboard copy button in the header.
    pub fn show_copy_button(mut self, show: bool) -> Self {
        self.show_copy_button = show;
        self
    }

    /// Sets the starting line number when line numbers are visible (defaults to 1).
    pub fn start_line(mut self, start_line: usize) -> Self {
        self.start_line = start_line.max(1);
        self
    }

    /// Constrains vertical height and enables vertical scrolling + vertical thin scrollbar.
    pub fn max_height(mut self, max_height: Pixels) -> Self {
        self.max_height = Some(max_height);
        self
    }
}

impl RenderOnce for CodeBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state =
            window.use_keyed_state((self.id.clone(), "code-state"), cx, |_, _| CodeBlockState {
                x_scroll: ScrollHandle::new(),
                y_scroll: ScrollHandle::new(),
                copied_hash: None,
            });

        let code_hash = hash_str(self.code.as_ref());
        let (x_scroll, y_scroll, is_copied) = {
            let st = state.read(cx);
            (
                st.x_scroll.clone(),
                st.y_scroll.clone(),
                st.copied_hash == Some(code_hash),
            )
        };

        let x_scroll = self.x_scroll_handle.clone().unwrap_or(x_scroll);

        let theme = cx.theme();
        let style = &theme.components.code_block;
        let focus_shadow = theme.focus_ring_shadow();
        let row_h = style.row_height;
        let hint_str = self.lang_hint.as_deref();
        let lexed = lex_code_lines(self.code.as_ref(), self.lang, hint_str, self.start_line);

        let gutter_w = code_block_gutter_width(lexed.len(), self.start_line);

        let header_label = self
            .title
            .clone()
            .or_else(|| self.lang_hint.clone())
            .or_else(|| self.lang.map(|l| SharedString::from(lang_display_name(l))))
            .or_else(|| {
                hint_str
                    .and_then(detect_lang)
                    .map(|l| SharedString::from(lang_display_name(l)))
            });

        let has_header = self.show_header && (header_label.is_some() || self.show_copy_button);

        let narrow = f32::from(window.viewport_size().width) < 480.0;
        let body_row: gpui::AnyElement = if self.wrap_lines || narrow {
            let mut match_cursor = 0usize;
            let find_hl = self.find_highlight.as_ref();
            let wrapped_rows = lexed.iter().map(|line| {
                let line_str = if line.text.is_empty() { " " } else { line.text };
                let mut highlights = if line.text.is_empty() {
                    Vec::new()
                } else {
                    line_syntax_highlights(line.text.len(), &line.tokens, theme)
                };
                let mut probe: Option<AnyElement> = None;
                if let Some(hl) = find_hl
                    && !line.text.is_empty()
                {
                    let (matches, _) =
                        find_match_ranges(line.text, hl.query.as_ref(), MAX_FIND_MATCHES);
                    if !matches.is_empty() {
                        let active_local = hl.active_ordinal.and_then(|ord| {
                            (ord >= match_cursor && ord < match_cursor + matches.len())
                                .then(|| ord - match_cursor)
                        });
                        highlights =
                            merge_find_highlights(highlights, &matches, active_local, theme);
                        if active_local.is_some()
                            && let Some(slot) = hl.active_bounds.clone()
                        {
                            probe = Some(active_match_probe(slot));
                        }
                        match_cursor += matches.len();
                    }
                }
                if self.show_line_numbers {
                    div()
                        .relative()
                        .flex()
                        .flex_row()
                        .items_start()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .justify_end()
                                .flex_shrink_0()
                                .w(gutter_w)
                                .min_h(row_h)
                                .px(px(10.0))
                                .bg(theme.surface)
                                .border_r(style.border_width)
                                .border_color(style.border_color)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(line.line_number.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_h(row_h)
                                .px(theme.spacing.s12)
                                .child(
                                    StyledText::new(line_str.to_owned())
                                        .with_highlights(highlights),
                                ),
                        )
                        .children(probe)
                        .into_any_element()
                } else {
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .min_h(row_h)
                        .px(theme.spacing.s12)
                        .child(StyledText::new(line_str.to_owned()).with_highlights(highlights))
                        .children(probe)
                        .into_any_element()
                }
            });
            div()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .py(px(10.0))
                .bg(theme.bg_side)
                .font_family(theme.fonts.mono.clone())
                .font_features(FontFeatures::disable_ligatures())
                .text_size(style.font_size)
                .line_height(row_h)
                .text_color(theme.fg)
                .children(wrapped_rows)
                .into_any_element()
        } else {
            let gutter_rows = self.show_line_numbers.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .w(gutter_w)
                    .py(px(10.0))
                    .bg(theme.surface)
                    .border_r(style.border_width)
                    .border_color(style.border_color)
                    .children(lexed.iter().map(|line| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .h(row_h)
                            .px(px(10.0))
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(line.line_number.to_string())
                    }))
            });

            let mut match_cursor = 0usize;
            let find_hl = self.find_highlight.as_ref();
            let code_rows = lexed.iter().map(|line| {
                let line_str = if line.text.is_empty() { " " } else { line.text };
                let mut highlights = if line.text.is_empty() {
                    Vec::new()
                } else {
                    line_syntax_highlights(line.text.len(), &line.tokens, theme)
                };
                let mut probe: Option<AnyElement> = None;
                if let Some(hl) = find_hl
                    && !line.text.is_empty()
                {
                    let (matches, _) =
                        find_match_ranges(line.text, hl.query.as_ref(), MAX_FIND_MATCHES);
                    if !matches.is_empty() {
                        let active_local = hl.active_ordinal.and_then(|ord| {
                            (ord >= match_cursor && ord < match_cursor + matches.len())
                                .then(|| ord - match_cursor)
                        });
                        highlights =
                            merge_find_highlights(highlights, &matches, active_local, theme);
                        if active_local.is_some()
                            && let Some(slot) = hl.active_bounds.clone()
                        {
                            probe = Some(active_match_probe(slot));
                        }
                        match_cursor += matches.len();
                    }
                }
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(row_h)
                    .px(theme.spacing.s12)
                    .child(StyledText::new(line_str.to_owned()).with_highlights(highlights))
                    .children(probe)
            });

            // A flex row, so the lines' column below keeps its own (full text) width. In a
            // block viewport that column is as wide as the viewport and the long lines
            // overflow it: the viewport's content is then no wider than itself and it
            // never scrolls sideways.
            let code_viewport = div()
                .id((self.id.clone(), "x-scroll"))
                .relative()
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&x_scroll)
                .on_scroll(super::scrollbar::contain_scroll_x(x_scroll.clone()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .min_w_full()
                        .py(px(10.0))
                        .font_family(theme.fonts.mono.clone())
                        .font_features(FontFeatures::disable_ligatures())
                        .text_size(style.font_size)
                        .line_height(row_h)
                        .text_color(theme.fg)
                        .whitespace_nowrap()
                        .children(code_rows),
                );

            let code_with_x_bar = div()
                .relative()
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .child(code_viewport)
                .child(Scrollbar::horizontal(
                    (self.id.clone(), "h-scrollbar"),
                    x_scroll,
                ));

            div()
                .flex()
                .flex_row()
                .w_full()
                .min_w_0()
                .bg(theme.bg_side)
                .children(gutter_rows)
                .child(code_with_x_bar)
                .into_any_element()
        };

        let body: gpui::AnyElement = if let Some(max_h) = self.max_height {
            div()
                .relative()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .id((self.id.clone(), "y-scroll"))
                        .w_full()
                        .min_w_0()
                        .max_h(max_h)
                        .overflow_y_scroll()
                        .track_scroll(&y_scroll)
                        .on_scroll(super::scrollbar::contain_scroll(y_scroll.clone()))
                        .child(body_row),
                )
                .child(Scrollbar::vertical(
                    (self.id.clone(), "v-scrollbar"),
                    y_scroll,
                ))
                .into_any_element()
        } else {
            body_row
        };

        let copy_code = self.code.clone();
        let copy_state = state;
        let copy_button = self.show_copy_button.then(|| {
            let fg = if is_copied { theme.green } else { theme.fg_dim };
            div()
                .id((self.id.clone(), "copy-btn"))
                .focusable()
                .cursor_pointer()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap(theme.spacing.s4)
                .h(px(22.0))
                .px(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(if is_copied {
                    theme.green.opacity(0.35)
                } else {
                    theme.line
                })
                .bg(if is_copied {
                    theme.green_soft
                } else {
                    theme.surface_2
                })
                .text_color(fg)
                .text_size(theme.font_sizes.fs_11)
                .font_weight(FontWeight::NORMAL)
                .hover(|s| s.bg(theme.hover).text_color(theme.fg_strong))
                .focus_visible(|s| s.shadow(vec![focus_shadow]))
                .on_click(move |_event, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_code.to_string()));
                    copy_state.update(cx, |st, cx| {
                        st.copied_hash = Some(code_hash);
                        cx.notify();
                    });
                })
                .child(if is_copied {
                    check_icon(fg, px(12.0)).into_any_element()
                } else {
                    copy_icon(fg, px(12.0)).into_any_element()
                })
                .child(if is_copied {
                    t!("transcript-code-copied")
                } else {
                    t!("transcript-code-copy")
                })
        });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .rounded(style.radius)
            .border(style.border_width)
            .border_color(style.border_color)
            .bg(style.bg)
            .overflow_hidden()
            .when(has_header, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(theme.spacing.s8)
                        .min_w_0()
                        .h(style.header_height)
                        .px(theme.spacing.s12)
                        .bg(theme.surface)
                        .border_b(style.border_width)
                        .border_color(style.border_color)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(header_label.unwrap_or_default()),
                        )
                        .children(copy_button),
                )
            })
            .child(body)
    }
}

#[cfg(test)]
#[path = "code_block_tests.rs"]
mod code_block_tests;
