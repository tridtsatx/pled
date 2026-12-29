//! Smooth reveal of streamed text the view already holds in full: a live thought and the
//! preview of a streaming file write.
//!
//! The daemon delivers both in bursts, so drawing them as received looks choppy. Each
//! live item gets a cursor into its text that a [`RevealPacer`] (the controller the
//! paced assistant stream uses) moves forward every frame, with the lag capped so the
//! cursor never trails far behind what has arrived. The cursor only moves while a frame
//! timer runs, and the timer runs only while some displayed text is pending and the view
//! is on screen: at rest nothing ticks.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::Context;
use pled_harness_render::RevealPacer;

use super::model::TimelineEntryKind;
use super::view::TranscriptView;

/// Frame interval of the reveal (30 fps).
const REVEAL_FRAME: Duration = Duration::from_millis(33);
/// The most the cursor may trail the received text by. A burst larger than this (a
/// session attached mid-stream, a view that was off screen) jumps to within it.
const MAX_LAG_BYTES: usize = 2_400;

#[derive(Debug)]
struct Pace {
    pacer: RevealPacer,
    /// Revealed prefix of the text, in bytes (always on a char boundary of it).
    shown: usize,
    /// Length of the text received so far.
    len: usize,
    /// The text is on screen: only then does it need frames.
    displayed: bool,
}

/// Reveal cursors of the live streaming texts, keyed by transcript cell id.
///
/// Bounded by what is streaming right now (a thought, a write): [`Self::retain`] drops
/// every id that is not, and an id without a cursor shows its full text.
#[derive(Debug, Default)]
pub(super) struct RevealSet {
    paces: HashMap<u64, Pace>,
}

impl RevealSet {
    /// Records that `id` now holds `text` (the whole text received so far).
    pub(super) fn observe(&mut self, id: u64, text: &str, displayed: bool, now: Instant) {
        let pace = self.paces.entry(id).or_insert_with(|| Pace {
            pacer: RevealPacer::new(now),
            shown: 0,
            len: 0,
            displayed,
        });
        pace.displayed = displayed;
        pace.len = text.len();
        pace.shown = floor_boundary(text, pace.shown.min(text.len()));
        if text.len() - pace.shown > MAX_LAG_BYTES {
            pace.shown = ceil_boundary(text, text.len() - MAX_LAG_BYTES);
        }
    }

    /// Forgets every id outside `live`; their text shows in full again.
    pub(super) fn retain(&mut self, live: &HashSet<u64>) {
        self.paces.retain(|id, _| live.contains(id));
    }

    /// Bytes of `text` to draw for `id`: the revealed prefix, or all of it without a cursor.
    pub(super) fn visible_len(&self, id: u64, text: &str) -> usize {
        match self.paces.get(&id) {
            Some(pace) => floor_boundary(text, pace.shown.min(text.len())),
            None => text.len(),
        }
    }

    /// The revealed prefix of `text` for `id`.
    pub(super) fn visible<'a>(&self, id: u64, text: &'a str) -> &'a str {
        &text[..self.visible_len(id, text)]
    }

    /// Displayed text that has not been fully revealed yet.
    pub(super) fn pending(&self) -> bool {
        self.paces
            .values()
            .any(|pace| pace.displayed && pace.shown < pace.len)
    }

    /// Moves every displayed cursor on by the pacer's budget; returns the ids that moved.
    /// `text_of` yields the current full text of an id.
    pub(super) fn advance<'t>(
        &mut self,
        now: Instant,
        text_of: impl Fn(u64) -> Option<&'t str>,
    ) -> Vec<u64> {
        let mut moved = Vec::new();
        for (&id, pace) in &mut self.paces {
            if !pace.displayed {
                continue;
            }
            let Some(text) = text_of(id) else { continue };
            let from = floor_boundary(text, pace.shown.min(text.len()));
            let rest = &text[from..];
            let budget = pace.pacer.budget(now, rest.chars().count());
            if budget == 0 {
                continue;
            }
            let step = rest
                .char_indices()
                .nth(budget)
                .map_or(rest.len(), |(ix, _)| ix);
            pace.shown = from + step;
            moved.push(id);
        }
        moved
    }

    /// Shows everything at once (the view went off screen); returns the ids that changed.
    pub(super) fn finish_all(&mut self) -> Vec<u64> {
        let mut moved = Vec::new();
        for (&id, pace) in &mut self.paces {
            if pace.shown < pace.len {
                pace.shown = pace.len;
                moved.push(id);
            }
        }
        moved
    }
}

fn floor_boundary(text: &str, mut ix: usize) -> usize {
    ix = ix.min(text.len());
    while !text.is_char_boundary(ix) {
        ix -= 1;
    }
    ix
}

fn ceil_boundary(text: &str, mut ix: usize) -> usize {
    ix = ix.min(text.len());
    while !text.is_char_boundary(ix) {
        ix += 1;
    }
    ix
}

/// The text a timeline entry reveals gradually: a live thought, or the stream of a
/// write whose card shows its newest lines.
fn streaming_text(
    kind: &TimelineEntryKind,
    turn_active: bool,
    streaming_thought: Option<u64>,
) -> Option<(u64, &str)> {
    match kind {
        TimelineEntryKind::Thinking { cell_id, text, .. } => {
            (streaming_thought == Some(*cell_id)).then_some((*cell_id, text.as_str()))
        }
        TimelineEntryKind::Tool { cell_id, row, .. } => row
            .awaits_diff(turn_active)
            .then_some((*cell_id, row.output.as_str())),
        TimelineEntryKind::HistoryBanner { .. }
        | TimelineEntryKind::User { .. }
        | TimelineEntryKind::Assistant { .. }
        | TimelineEntryKind::ToolGroup { .. }
        | TimelineEntryKind::Permission { .. }
        | TimelineEntryKind::PendingQuestions { .. }
        | TimelineEntryKind::AnsweredQuestion { .. }
        | TimelineEntryKind::Notice { .. }
        | TimelineEntryKind::WarnBlock { .. }
        | TimelineEntryKind::BackgroundResult { .. }
        | TimelineEntryKind::AgentMessage { .. }
        | TimelineEntryKind::TurnEnd { .. }
        | TimelineEntryKind::Working { .. } => None,
    }
}

impl TranscriptView {
    /// Registers the streaming texts of the freshly synced timeline and makes sure the
    /// frame timer runs while any of them still has text to reveal.
    pub(super) fn track_reveals(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut live = HashSet::new();
        let streaming_thought = self.thinking.streaming();
        for entry in &self.entries {
            let Some((id, text)) = streaming_text(&entry.kind, self.turn_active, streaming_thought)
            else {
                continue;
            };
            live.insert(id);
            // A thought only needs frames while its block is open.
            let displayed = match entry.kind {
                TimelineEntryKind::Thinking { .. } => self.thinking.is_open(id),
                TimelineEntryKind::HistoryBanner { .. }
                | TimelineEntryKind::User { .. }
                | TimelineEntryKind::Assistant { .. }
                | TimelineEntryKind::Tool { .. }
                | TimelineEntryKind::ToolGroup { .. }
                | TimelineEntryKind::Permission { .. }
                | TimelineEntryKind::PendingQuestions { .. }
                | TimelineEntryKind::AnsweredQuestion { .. }
                | TimelineEntryKind::Notice { .. }
                | TimelineEntryKind::WarnBlock { .. }
                | TimelineEntryKind::BackgroundResult { .. }
                | TimelineEntryKind::AgentMessage { .. }
                | TimelineEntryKind::TurnEnd { .. }
                | TimelineEntryKind::Working { .. } => true,
            };
            self.reveal.observe(id, text, displayed, now);
        }
        self.reveal.retain(&live);
        self.ensure_reveal_tick(cx);
    }

    /// Starts the frame timer when displayed text is pending and none runs yet.
    pub(super) fn ensure_reveal_tick(&mut self, cx: &mut Context<Self>) {
        if self.reveal_ticking || !self.reveal.pending() {
            return;
        }
        self.reveal_ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REVEAL_FRAME).await;
                let more = this
                    .update(cx, |this, cx| this.tick_reveals(Instant::now(), cx))
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }

    /// One frame: advances the cursors and re-measures the rows that grew. Returns
    /// `true` while more text is pending (the timer keeps running).
    fn tick_reveals(&mut self, now: Instant, cx: &mut Context<Self>) -> bool {
        let on_screen = std::mem::take(&mut self.rendered);
        let moved = if on_screen {
            let entries = &self.entries;
            let turn_active = self.turn_active;
            let streaming_thought = self.thinking.streaming();
            self.reveal.advance(now, |id| {
                entries.iter().rev().find_map(|entry| {
                    streaming_text(&entry.kind, turn_active, streaming_thought)
                        .and_then(|(cell, text)| (cell == id).then_some(text))
                })
            })
        } else {
            // Nothing painted since the last frame: there is no one to animate for.
            self.reveal.finish_all()
        };
        self.remeasure_cells(&moved);
        if !moved.is_empty() {
            cx.notify();
        }
        let more = on_screen && self.reveal.pending();
        if !more {
            self.reveal_ticking = false;
        }
        more
    }

    /// Re-measures the rows of `cell_ids` (their height follows the revealed text).
    fn remeasure_cells(&mut self, cell_ids: &[u64]) {
        let streaming_thought = self.thinking.streaming();
        for &id in cell_ids {
            if let Some(ix) = self.entries.iter().rposition(|entry| {
                streaming_text(&entry.kind, self.turn_active, streaming_thought)
                    .is_some_and(|(cell, _)| cell == id)
            }) {
                self.list_state.remeasure_items(ix..ix + 1);
            }
        }
    }
}

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod reveal_tests;
