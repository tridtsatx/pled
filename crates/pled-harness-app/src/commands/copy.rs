//! `/copy`: the last answer's markdown source on the clipboard; `/copy code`:
//! the last fenced code block in it. Both go through `PendingCopy` (OSC 52
//! plus arboard, off the frame), which caps and reports the copy.

use pled_harness_i18n::t;
use pled_harness_types::TranscriptKind;
use pled_harness_types::state::ToastLevel;

use crate::action::Action;
use crate::state::transcript::{CellKind, TranscriptRender};
use crate::state::{ClientState, PendingCopy};

pub fn run<T: TranscriptRender, D>(state: &mut ClientState<T, D>, arg: &str) -> Vec<Action> {
    let answer = state
        .transcript
        .cells
        .iter()
        .rev()
        .find_map(|c| match &c.kind {
            CellKind::Item(TranscriptKind::Assistant { text, .. }) if !text.trim().is_empty() => {
                Some(text.as_str())
            }
            _ => None,
        });
    let picked = match (arg, answer) {
        ("" | "code", None) => Err(t!("app-cmd-copy-empty")),
        ("", Some(answer)) => Ok(answer.to_string()),
        ("code", Some(answer)) => last_code_block(answer).ok_or_else(|| t!("app-cmd-copy-no-code")),
        _ => Err(t!("app-cmd-copy-usage")),
    };
    match picked {
        Ok(text) => {
            state.pending_copy = Some(PendingCopy { text, auto: false });
            state.dirty = true;
        }
        Err(why) => state.push_notice_with_level(ToastLevel::Info, why),
    }
    vec![]
}

/// The body of the last ```` ``` ```` / `~~~` block; one left open runs to the
/// end of the text.
fn last_code_block(markdown: &str) -> Option<String> {
    let mut last = None;
    let mut open: Option<(String, Vec<&str>)> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        match open.as_mut() {
            Some((fence, body)) => {
                if trimmed.trim_end() == fence.as_str() {
                    last = Some(body.join("\n"));
                    open = None;
                } else {
                    body.push(line);
                }
            }
            None => {
                let marker = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
                if let Some(c) = marker {
                    let fence: String = trimmed.chars().take_while(|x| *x == c).collect();
                    if fence.len() >= 3 {
                        open = Some((fence, Vec::new()));
                    }
                }
            }
        }
    }
    open.map(|(_, body)| body.join("\n")).or(last)
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod copy_tests;
