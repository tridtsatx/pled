//! Reasoning ("thinking") blocks: the open/closed state machine ported from Zed's
//! `entry_view_state.rs` and the cell renderer.
//!
//! While a thought streams in a live turn its block opens by itself as a bounded
//! preview that follows the newest text; once the thought ends it closes again,
//! unless the user toggled that block, whose choice then sticks.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, App, ScrollHandle, Window, div, linear_color_stop, linear_gradient, px};
use pled_harness_i18n::t;

use crate::icons::chevron_icon;
use crate::theme::ActiveTheme as _;
use crate::widgets::activity::{elapsed_label, pulse, spinner};

use super::model::{TimelineEntry, TimelineEntryKind};
use super::view::TranscriptView;

/// Height cap of an auto-opened preview (Zed's `max_h_64`, 16 rem).
const PREVIEW_MAX_H: f32 = 256.0;

/// Open state of reasoning blocks, keyed by cell id.
///
/// Bounded like the transcript: ids leave through [`Self::remove`] when their cells
/// are evicted and through [`Self::clear`] on a reset.
#[derive(Debug, Default)]
pub struct ThinkingExpansion {
    open: HashSet<u64>,
    user_toggled: HashSet<u64>,
    auto_open: Option<u64>,
    /// `ui.show_thinking` is off: follow the streaming thought (for the working
    /// row and the live header) but leave it closed.
    no_auto_open: bool,
}

impl ThinkingExpansion {
    /// Follows the thought streaming right now (`None` when none is). Opens it unless
    /// the user already toggled it, and closes the one it replaces unless the user
    /// toggled that one. Returns the ids whose rendering changed.
    pub fn follow_streaming(&mut self, streaming: Option<u64>) -> [Option<u64>; 2] {
        if self.auto_open == streaming {
            return [None, None];
        }
        let previous = self.auto_open;
        if let Some(prev) = previous
            && !self.user_toggled.contains(&prev)
        {
            self.open.remove(&prev);
        }
        if let Some(next) = streaming
            && !self.no_auto_open
            && !self.user_toggled.contains(&next)
        {
            self.open.insert(next);
        }
        self.auto_open = streaming;
        [previous, streaming]
    }

    /// The user clicked the block header: flip it and stop managing it.
    pub fn toggle(&mut self, id: u64) {
        self.user_toggled.insert(id);
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }

    /// Whether a streaming thought opens by itself (`ui.show_thinking`).
    pub fn auto_open_enabled(&mut self, enabled: bool) {
        self.no_auto_open = !enabled;
    }

    /// The thought streaming right now, if any.
    pub fn streaming(&self) -> Option<u64> {
        self.auto_open
    }

    /// Whether `id` is the single thought currently streaming (the only one that
    /// animates and hides the trailing working row).
    pub fn is_streaming(&self, id: u64) -> bool {
        self.auto_open == Some(id)
    }

    pub fn is_open(&self, id: u64) -> bool {
        self.open.contains(&id)
    }

    /// Open by itself for the streaming thought: rendered as a bounded preview.
    pub fn is_preview(&self, id: u64) -> bool {
        self.auto_open == Some(id) && self.open.contains(&id) && !self.user_toggled.contains(&id)
    }

    pub fn remove(&mut self, id: u64) {
        self.open.remove(&id);
        self.user_toggled.remove(&id);
        if self.auto_open == Some(id) {
            self.auto_open = None;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The newest row belonging to the turn stream itself, skipping trailing
/// working indicators and out-of-band overlays (notices, warnings, finished
/// background jobs) that can land mid-thought without ending the thought.
fn newest_stream_entry(entries: &[TimelineEntry]) -> Option<&TimelineEntry> {
    entries.iter().rev().find(|entry| {
        !matches!(
            entry.kind,
            TimelineEntryKind::Working { .. }
                | TimelineEntryKind::BackgroundResult { .. }
                | TimelineEntryKind::Notice { .. }
                | TimelineEntryKind::WarnBlock { .. }
        )
    })
}

/// The thought streaming in a live turn: like Zed, only an unfinished reasoning
/// block that is still the newest turn-stream row (skipping working and
/// out-of-band overlay rows) counts.
pub fn streaming_thought(entries: &[TimelineEntry], turn_active: bool) -> Option<u64> {
    if !turn_active {
        return None;
    }
    let last = newest_stream_entry(entries)?;
    match last.kind {
        TimelineEntryKind::Thinking {
            cell_id, complete, ..
        } => (!complete).then_some(cell_id),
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
        | TimelineEntryKind::Working { .. } => None,
    }
}

/// The answer still streaming in a live turn: the unfinished assistant text that is the
/// newest turn-stream row (skipping working and out-of-band overlay rows). Once a tool
/// call or a thought follows it, the text is done even though the model's response is
/// not, so it loses its caret.
pub fn streaming_answer(entries: &[TimelineEntry], turn_active: bool) -> Option<u64> {
    if !turn_active {
        return None;
    }
    let last = newest_stream_entry(entries)?;
    match last.kind {
        TimelineEntryKind::Assistant {
            cell_id, complete, ..
        } => (!complete).then_some(cell_id),
        TimelineEntryKind::HistoryBanner { .. }
        | TimelineEntryKind::User { .. }
        | TimelineEntryKind::Thinking { .. }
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
        | TimelineEntryKind::Working { .. } => None,
    }
}

impl TranscriptView {
    /// Opens or closes thinking blocks after the timeline changed; returns the rows
    /// whose height changed and need re-measuring.
    pub(super) fn follow_streaming_thought(&mut self) -> Vec<usize> {
        let streaming = streaming_thought(&self.entries, self.turn_active);
        let changed = self.thinking.follow_streaming(streaming);
        let mut rows: Vec<usize> = changed
            .into_iter()
            .flatten()
            .filter_map(|id| {
                self.entries.iter().position(|e| {
                    matches!(e.kind, TimelineEntryKind::Thinking { cell_id, .. } if cell_id == id)
                })
            })
            .collect();
        // The working row hides while a thought streams: re-measure it too.
        if changed.iter().any(Option::is_some)
            && let Some(working) = self
                .entries
                .iter()
                .rposition(|e| matches!(e.kind, TimelineEntryKind::Working { .. }))
        {
            rows.push(working);
        }
        rows
    }
}

/// Everything [`render_thinking_cell`] draws.
pub struct ThinkingCell<'a> {
    pub cell_id: u64,
    pub text: &'a str,
    /// Whether this block is the single thought currently streaming
    /// ([`ThinkingExpansion::is_streaming`]): the only state that animates.
    pub live: bool,
    /// When the thought started (from the cell's wall-clock timestamp), for the live timer.
    pub started: Option<Instant>,
    pub duration_label: Option<&'a str>,
    pub wait_label: Option<&'a str>,
    pub open: bool,
    /// Present while the block is an auto-opened preview; it keeps the newest text in view.
    pub preview_scroll: Option<ScrollHandle>,
}

/// Instant `ts_ms` (Unix ms) corresponds to, given that `now_ms` is now.
pub fn instant_of(ts_ms: u64, now_ms: u64) -> Option<Instant> {
    if ts_ms == 0 {
        return None;
    }
    Instant::now().checked_sub(Duration::from_millis(now_ms.saturating_sub(ts_ms)))
}

/// Renders a collapsible, dimmed reasoning block.
pub fn render_thinking_cell(
    cell: ThinkingCell<'_>,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let id = cell.cell_id;
    let header_text = match (cell.live, cell.wait_label, cell.duration_label) {
        (true, Some(wait), _) => wait.to_owned(),
        (true, None, _) => t!("transcript-thinking-live"),
        (false, _, Some(dur)) => t!("transcript-thinking-thought-for", duration = dur),
        (false, _, None) => t!("transcript-thinking-thought"),
    };
    let label = div()
        .min_w_0()
        .truncate()
        .font_family(theme.fonts.ui.clone())
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .child(header_text);

    let header = div()
        .id(("transcript-thinking-btn", id))
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .gap(theme.spacing.s6)
        .h(px(24.0))
        .px(theme.spacing.s6)
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .hover(|s| s.bg(theme.hover))
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .child(chevron_icon(cell.open, theme.fg_faint, px(12.0)));
    let header = if cell.live {
        header
            .child(spinner(
                ("transcript-thinking-spinner", id),
                theme.accent,
                px(12.0),
            ))
            .child(pulse(label, ("transcript-thinking-pulse", id)))
            .when_some(cell.started, |this, started| {
                this.child(
                    div()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(elapsed_label(("transcript-thinking-elapsed", id), started)),
                )
            })
    } else {
        header.child(label)
    };

    let body = cell.open.then(|| {
        let text = div()
            .id(("transcript-thinking-body", id))
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .pl(theme.spacing.s12)
            .py(theme.spacing.s4)
            .border_l(theme.borders.thick)
            .border_color(theme.line)
            .font_family(theme.fonts.ui.clone())
            .text_size(theme.font_sizes.fs_13)
            .line_height(px(19.0))
            .text_color(theme.fg_dim)
            // Providers end a thought with "\n\n"; GPUI keeps newlines, so untrimmed they draw
            // as a blank band under the block.
            .child(cell.text.trim().to_owned());
        let inner = match cell.preview_scroll {
            // Zed's preview: capped height pinned to the newest text, faded at the top.
            Some(scroll) => div()
                .relative()
                .w_full()
                .min_w_0()
                .child(
                    text.max_h(px(PREVIEW_MAX_H))
                        .overflow_hidden()
                        .track_scroll(&scroll),
                )
                .child(div().absolute().inset_0().size_full().bg(linear_gradient(
                    180.,
                    linear_color_stop(theme.bg.opacity(0.8), 0.),
                    linear_color_stop(theme.bg.opacity(0.), 0.1),
                )))
                .into_any_element(),
            None => text.into_any_element(),
        };
        div()
            .w_full()
            .min_w_0()
            .pl(px(14.0))
            .child(inner)
            .into_any_element()
    });

    div()
        .id(("transcript-thinking", id))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(header)
        .children(body)
        .into_any_element()
}

#[cfg(test)]
#[path = "thinking_tests.rs"]
mod thinking_tests;
