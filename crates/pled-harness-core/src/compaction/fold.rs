//! Where a compaction cuts: how much of the history stays verbatim after the fold.
//!
//! The kept tail is searched from the roomiest cut to the tightest. A compaction that
//! exists to get under a ceiling (`FoldBudget::strict`) must not settle for a tail that
//! leaves the prompt over it: that fold would buy one step and be forced again at the
//! next, paying a summary each time. When no cut can fit it is not made at all.

use std::sync::Arc;

use pled_harness_types::Message;

use super::ActiveRequest;
use super::boundary::{HistoryRows, Rescue, fold_boundary};
use super::pipeline::{Density, MIN_SUMMARY_TOKENS, messages_tokens};

/// What the prompt after the fold must fit.
pub(super) struct FoldBudget {
    pub density: Density,
    /// Tokens outside history and summary (system prompt, tool definitions).
    pub base: u32,
    /// What a summary can take at most.
    pub summary_room: u32,
    /// The ceiling, and the window less the reply's room: the prompt must fit under it.
    pub limit: u32,
    /// Strict, for a fold that exists to get under the ceiling: it aims at this lower
    /// bound (the configured target, never above `limit`) so the steps to come have room,
    /// gives the mutating-result rescue up before it gives up fitting, and is not made
    /// when no cut can fit. Otherwise the tightest cut is the answer.
    pub strict: Option<u32>,
}

/// A cut: `folded` leading messages go to the summary, `tail` tokens stay.
pub(super) struct Fold {
    pub folded: usize,
    pub tail: u32,
    pub active: Option<ActiveRequest>,
}

fn fold_at(rows: &HistoryRows, messages: &[Arc<Message>], keep: usize, rescue: Rescue) -> Fold {
    let split = fold_boundary(rows, keep, rescue);
    Fold {
        folded: split.cut,
        tail: messages_tokens(&messages[split.cut..]),
        active: split.active_request,
    }
}

/// The cut with `keep` messages kept, whatever the budget.
pub(super) fn at(rows: &HistoryRows, messages: &[Arc<Message>], keep: usize) -> Fold {
    fold_at(rows, messages, keep, Rescue::Mutating)
}

/// `first`, then halved down to one: the number of messages kept verbatim, roomiest first.
fn keeps(first: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(first), |&keep| (keep > 1).then_some(keep / 2))
}

impl FoldBudget {
    fn fits(&self, fold: &Fold, bound: u32, room: u32) -> bool {
        self.density.prompt(self.base, fold.tail, room) <= bound
    }

    /// The index of the roomiest of `folds` (roomiest first) that fits the first of
    /// `bounds` it fits, with a summary of `room`.
    fn roomiest(&self, folds: &[Fold], bounds: &[u32], room: u32) -> Option<usize> {
        bounds
            .iter()
            .find_map(|&bound| folds.iter().position(|fold| self.fits(fold, bound, room)))
    }
}

/// The cut for a compaction of a history that does not fit `budget` as it is.
///
/// Not strict: the roomiest cut that fits the limit with a summary of any size, else the
/// tightest (`keep` is the configured number of recent messages).
///
/// Strict: the same, aiming lower, the rescued tails first and then the trimmed ones (the
/// rescue given up); else the tightest trimmed cut, if even the smallest valid summary
/// leaves it under the limit; else none (`folded == 0`: nothing a summary buys gets the
/// prompt under the ceiling, and it is not paid for).
pub(super) fn choose(
    rows: &HistoryRows,
    messages: &[Arc<Message>],
    keep: usize,
    budget: &FoldBudget,
) -> Fold {
    let ladder = |rescue| {
        keeps(keep)
            .map(|keep| fold_at(rows, messages, keep, rescue))
            .collect::<Vec<_>>()
    };
    let (limit, room) = (budget.limit, budget.summary_room);
    let mut rescued = ladder(Rescue::Mutating);
    let Some(aim) = budget.strict else {
        return match budget.roomiest(&rescued, &[limit], room) {
            Some(index) => rescued.swap_remove(index),
            None => rescued.pop().unwrap_or_else(|| at(rows, messages, keep)),
        };
    };
    let bounds = [aim, limit];
    if let Some(index) = budget.roomiest(&rescued, &bounds, room) {
        return rescued.swap_remove(index);
    }
    let mut trimmed = ladder(Rescue::Off);
    if let Some(index) = budget.roomiest(&trimmed, &bounds, room) {
        return trimmed.swap_remove(index);
    }
    // None fits a summary of the worst size. The tightest cut is the best chance: it is
    // made if the smallest valid summary fits beside it.
    match trimmed.pop() {
        Some(fold) if budget.fits(&fold, limit, MIN_SUMMARY_TOKENS) => fold,
        _ => Fold {
            folded: 0,
            tail: messages_tokens(messages),
            active: None,
        },
    }
}
