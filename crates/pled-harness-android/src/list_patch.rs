//! The smallest change that turns the rows a list shows into the rows the model has now.
//!
//! `gpui::ListState` keeps measured heights per row, so it must be told which rows changed:
//! `remeasure_items` for a row whose content grew (a streaming answer), `splice` for rows that
//! came or went, `reset` when the whole content was replaced.

use std::ops::Range;

use crate::chat::RowKey;

#[cfg(test)]
#[path = "list_patch_tests.rs"]
mod list_patch_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Patch {
    Noop,
    Reset(usize),
    Remeasure(Range<usize>),
    Splice { old: Range<usize>, new_count: usize },
}

pub type Signature = [(RowKey, u64)];

pub fn diff(old: &Signature, new: &Signature) -> Patch {
    if old == new {
        return Patch::Noop;
    }
    if old.is_empty() || new.is_empty() {
        return Patch::Reset(new.len());
    }
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    // The same rows with new content: keep the scroll anchor, just measure them again.
    let same_rows =
        old_end - prefix == new_end - prefix && (prefix..old_end).all(|ix| old[ix].0 == new[ix].0);
    if same_rows {
        Patch::Remeasure(prefix..old_end)
    } else {
        Patch::Splice {
            old: prefix..old_end,
            new_count: new_end - prefix,
        }
    }
}
