//! `/copy [code]`: copy the last assistant message or fenced code block.

use pled_harness_i18n::t;
use pled_harness_types::TranscriptKind;
use pled_harness_types::state::ToastLevel;

use super::{CommandEffect, UiCommand};
use crate::state::ClientState;
use crate::state::transcript::{CellKind, TranscriptRender};

#[cfg(test)]
#[path = "copy_tests.rs"]
mod copy_tests;

pub fn run<T: TranscriptRender, D>(state: &mut ClientState<T, D>, arg: &str) -> Vec<CommandEffect> {
    match arg {
        "" => match last_assistant_text(state) {
            Some(text) => vec![CommandEffect::Ui(UiCommand::CopyText {
                text: text.to_owned(),
                code_only: false,
            })],
            None => {
                state.push_notice_with_level(ToastLevel::Info, t!("app-cmd-copy-none"));
                vec![]
            }
        },
        "code" => match last_assistant_code_block(state) {
            Some(code) => vec![CommandEffect::Ui(UiCommand::CopyText {
                text: code,
                code_only: true,
            })],
            None => {
                state.push_notice_with_level(ToastLevel::Info, t!("app-cmd-copy-no-code"));
                vec![]
            }
        },
        _ => {
            state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-copy-usage"));
            vec![]
        }
    }
}

/// Text of the most recent non-empty assistant message in the transcript.
pub fn last_assistant_text<T: TranscriptRender, D>(state: &ClientState<T, D>) -> Option<&str> {
    state.transcript.cells.iter().rev().find_map(|cell| {
        if let CellKind::Item(TranscriptKind::Assistant { text, .. }) = &cell.kind
            && !text.trim().is_empty()
        {
            Some(text.as_str())
        } else {
            None
        }
    })
}

/// Body of the most recent fenced code block across assistant messages.
pub fn last_assistant_code_block<T: TranscriptRender, D>(
    state: &ClientState<T, D>,
) -> Option<String> {
    state.transcript.cells.iter().rev().find_map(|cell| {
        if let CellKind::Item(TranscriptKind::Assistant { text, .. }) = &cell.kind {
            last_fenced_code_block(text)
        } else {
            None
        }
    })
}

/// Extract the last CommonMark fenced code block body from `markdown`.
/// Supports backtick and tilde fences of length >= 3 (including nested fences
/// and unclosed trailing fences during streaming).
pub fn last_fenced_code_block(markdown: &str) -> Option<String> {
    let mut open: Option<(char, usize, Vec<&str>)> = None;
    let mut last_closed: Option<String> = None;

    for raw_line in markdown.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((fence_char, fence_len, ref mut body)) = open {
            if is_closing_fence(line, fence_char, fence_len) {
                last_closed = Some(body.join("\n"));
                open = None;
            } else {
                body.push(line);
            }
        } else if let Some((fence_char, fence_len)) = parse_opening_fence(line) {
            open = Some((fence_char, fence_len, Vec::new()));
        }
    }

    if let Some((_, _, body)) = open {
        return Some(body.join("\n"));
    }
    last_closed
}

fn leading_fence(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line
        .strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line);
    let mut chars = trimmed.chars();
    let fence_char = chars.next()?;
    if fence_char != '`' && fence_char != '~' {
        return None;
    }
    let fence_len = 1 + chars.take_while(|&c| c == fence_char).count();
    if fence_len < 3 {
        return None;
    }
    Some((fence_char, fence_len, &trimmed[fence_len..]))
}

fn parse_opening_fence(line: &str) -> Option<(char, usize)> {
    let (fence_char, fence_len, rest) = leading_fence(line)?;
    if fence_char == '`' && rest.contains('`') {
        return None;
    }
    Some((fence_char, fence_len))
}

fn is_closing_fence(line: &str, open_char: char, open_len: usize) -> bool {
    let Some((fence_char, fence_len, rest)) = leading_fence(line) else {
        return false;
    };
    fence_char == open_char
        && fence_len >= open_len
        && rest.bytes().all(|b| b == b' ' || b == b'\t')
}
