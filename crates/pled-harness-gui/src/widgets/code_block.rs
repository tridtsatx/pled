//! Monospace code block with disabled ligatures, optional line numbers, lexer syntax colors,
//! horizontal scroll + thin scrollbar, and clipboard copy button.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    App, ClipboardItem, ElementId, FontFeatures, FontWeight, HighlightStyle, IntoElement, Pixels,
    RenderOnce, ScrollHandle, SharedString, StyledText, Window, div, px,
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
    /// Layout tests read the block's horizontal offsets through their own handle.
    #[cfg(test)]
    x_scroll_probe: Option<ScrollHandle>,
}

impl CodeBlock {
    /// Scrolls sideways through `handle`, so a test can read the overflow.
    #[cfg(test)]
    pub(crate) fn x_scroll_probe(mut self, handle: ScrollHandle) -> Self {
        self.x_scroll_probe = Some(handle);
        self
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
            #[cfg(test)]
            x_scroll_probe: None,
        }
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

        #[cfg(test)]
        let x_scroll = self.x_scroll_probe.clone().unwrap_or(x_scroll);

        let theme = cx.theme();
        let style = &theme.components.code_block;
        let focus_shadow = theme.focus_ring_shadow();
        let row_h = style.row_height;
        let hint_str = self.lang_hint.as_deref();
        let lexed = lex_code_lines(self.code.as_ref(), self.lang, hint_str, self.start_line);

        let max_line_no = lexed
            .last()
            .map(|l| l.line_number)
            .unwrap_or(self.start_line);
        let digits = format!("{max_line_no}").len().max(2);
        let gutter_w = px((digits as f32 * 8.0) + 20.0);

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

        let code_rows = lexed.iter().map(|line| {
            let line_str = if line.text.is_empty() { " " } else { line.text };
            let highlights = if line.text.is_empty() {
                Vec::new()
            } else {
                line_syntax_highlights(line.text.len(), &line.tokens, theme)
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(row_h)
                .px(theme.spacing.s12)
                .child(StyledText::new(line_str.to_owned()).with_highlights(highlights))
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

        let body_row = div()
            .flex()
            .flex_row()
            .w_full()
            .bg(theme.bg_side)
            .children(gutter_rows)
            .child(code_with_x_bar);

        let body: gpui::AnyElement = if let Some(max_h) = self.max_height {
            div()
                .relative()
                .w_full()
                .child(
                    div()
                        .id((self.id.clone(), "y-scroll"))
                        .w_full()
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
            body_row.into_any_element()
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
                        .h(style.header_height)
                        .px(theme.spacing.s12)
                        .bg(theme.surface)
                        .border_b(style.border_width)
                        .border_color(style.border_color)
                        .child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .text_ellipsis()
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
