//! Draws the markdown blocks of `crate::markdown`.

use gpui::{Div, Font, FontWeight, Hsla, StyledText, TextRun, div, prelude::*, px};

use crate::markdown::{Block, Span, SpanStyle, parse};

use super::theme;

/// `text` as paragraphs, list items and code blocks. `base` is the surrounding font (spans
/// that change the weight or family are derived from it) and `ink` the text color.
pub fn markdown(text: &str, base: &Font, ink: Hsla) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(parse(text).into_iter().map(|block| {
            match block {
                Block::Paragraph(spans) => div().child(styled(&spans, base, ink, false)),
                Block::Heading(spans) => div()
                    .pt(px(4.))
                    .text_size(px(theme::BODY_SIZE + 2.))
                    .child(styled(&spans, base, ink, true)),
                Block::ListItem { marker, spans } => div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(20.))
                            .flex_none()
                            .text_color(theme::dim())
                            .child(marker),
                    )
                    .child(div().flex_1().child(styled(&spans, base, ink, false))),
                Block::Code { text, .. } => div()
                    .w_full()
                    .p(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme::line())
                    .bg(theme::surface())
                    .font_family(theme::MONO)
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::fg())
                    .child(text),
            }
        }))
}

fn styled(spans: &[Span], base: &Font, ink: Hsla, bold: bool) -> StyledText {
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    let runs = spans
        .iter()
        .map(|span| {
            let font = match span.style {
                SpanStyle::Plain if bold => Font {
                    weight: FontWeight::BOLD,
                    ..base.clone()
                },
                SpanStyle::Plain => base.clone(),
                SpanStyle::Bold => Font {
                    weight: FontWeight::BOLD,
                    ..base.clone()
                },
                SpanStyle::Code => Font {
                    family: theme::MONO.into(),
                    ..base.clone()
                },
            };
            TextRun {
                len: span.text.len(),
                font,
                color: ink,
                background_color: (span.style == SpanStyle::Code).then(|| theme::raised().into()),
                underline: None,
                strikethrough: None,
            }
        })
        .collect();
    StyledText::new(text).with_runs(runs)
}
