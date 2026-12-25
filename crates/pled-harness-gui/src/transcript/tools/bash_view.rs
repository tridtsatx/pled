//! The shell command of a Bash tool card, ready to draw: the shared tokenizer
//! (`pled_harness_render::bash`) supplies the roles, the card maps them
//! to theme colours. A leading `cd <dir> &&` reads dim and `NAME=value` assignments read as
//! variables, so the program itself stands out; all of it works on a command that is still
//! streaming in.

use std::ops::Range;

use gpui::{AnyElement, HighlightStyle, SharedString, StyledText, div, prelude::*};
use pled_harness_render::bash::{BashRole, split_command, tokenize};
use pled_harness_render::syntax::TokenKind;

use crate::theme::Theme;

#[cfg(test)]
#[path = "bash_view_tests.rs"]
mod bash_view_tests;

/// What a run of the command line is painted as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BashPaint {
    /// The `cd <dir> &&` prefix: context, not the command.
    Dim,
    Role(BashRole),
}

/// A command line as shown, with its coloured runs (sorted, non-overlapping byte ranges of
/// `text`; text outside every run is drawn in the default colour).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BashText {
    pub text: String,
    pub runs: Vec<(Range<usize>, BashPaint)>,
}

/// `command` laid out for display. `single_line` keeps only the program's first non-blank
/// line, marked with `…` when more follow (a collapsed header has one line of room).
pub fn bash_text(command: &str, single_line: bool) -> BashText {
    let parts = split_command(command);
    let mut out = BashText::default();
    if let Some(dir) = &parts.cd {
        if single_line {
            let (first, more) = first_line(dir);
            if more {
                push(&mut out, &format!("cd {first}"), BashPaint::Dim);
                out.text.push_str(" …");
                return out;
            }
            push(&mut out, &format!("cd {first} && "), BashPaint::Dim);
        } else {
            push(&mut out, &format!("cd {dir} && "), BashPaint::Dim);
        }
    }
    for assignment in &parts.env {
        push(
            &mut out,
            &format!("{}=", assignment.name),
            BashPaint::Role(BashRole::Variable),
        );
        if single_line {
            let (first, more) = first_line(assignment.value);
            push(&mut out, first, BashPaint::Role(BashRole::String));
            if more {
                out.text.push_str(" …");
                return out;
            }
        } else {
            push(
                &mut out,
                assignment.value,
                BashPaint::Role(BashRole::String),
            );
        }
        out.text.push(' ');
    }
    let (program, more) = if single_line {
        first_line(parts.command)
    } else {
        (parts.command, false)
    };
    for span in tokenize(program) {
        let start = out.text.len();
        out.text.push_str(span.text);
        if span.role != BashRole::Argument {
            out.runs
                .push((start..out.text.len(), BashPaint::Role(span.role)));
        }
    }
    if more {
        out.text.push_str(" …");
    }
    out
}

fn push(out: &mut BashText, text: &str, paint: BashPaint) {
    if text.is_empty() {
        return;
    }
    let start = out.text.len();
    out.text.push_str(text);
    out.runs.push((start..out.text.len(), paint));
}

/// First non-blank line of `text`, and whether more non-blank lines follow.
fn first_line(text: &str) -> (&str, bool) {
    let mut lines = text
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or("");
    (first, lines.next().is_some())
}

/// The token kind whose theme colour a role borrows, so Bash cards agree with every other
/// code view; `None` leaves the default text colour.
fn role_kind(role: BashRole) -> Option<TokenKind> {
    match role {
        BashRole::Command => Some(TokenKind::Function),
        BashRole::Flag => Some(TokenKind::Type),
        BashRole::String => Some(TokenKind::String),
        BashRole::Operator => Some(TokenKind::Operator),
        BashRole::Variable => Some(TokenKind::Keyword),
        BashRole::Argument => None,
    }
}

/// `preview` without the timed-out marker line (`pled_harness_types::bash_marker`), and whether that
/// line was there: the row shows a muted "timed out" chip instead of the raw marker.
pub(crate) fn take_timed_out(preview: String) -> (bool, String) {
    let stripped = {
        let (hit, rest) = pled_harness_types::bash_marker::split_timed_out(&preview);
        hit.then(|| rest.into_owned())
    };
    match stripped {
        Some(rest) => (true, rest),
        None => (false, preview),
    }
}

/// The command as a coloured text element.
pub fn render_bash_text(shown: BashText, theme: &Theme) -> AnyElement {
    let highlights: Vec<(Range<usize>, HighlightStyle)> = shown
        .runs
        .iter()
        .filter_map(|(range, paint)| {
            let color = match paint {
                BashPaint::Dim => theme.fg_dim,
                BashPaint::Role(role) => theme.syntax_color(role_kind(*role)?),
            };
            Some((
                range.clone(),
                HighlightStyle {
                    color: Some(color),
                    ..HighlightStyle::default()
                },
            ))
        })
        .collect();
    let text = SharedString::from(shown.text);
    div()
        .min_w_0()
        .child(StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}
