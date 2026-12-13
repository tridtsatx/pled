//! Live text, reasoning and tool output.

use pled_harness_types::{ToolStatus, TranscriptKind};

use super::{CellKind, Transcript, TranscriptRender};

impl<R: TranscriptRender> Transcript<R> {
    /// Apply a delta to its own unfinished item, ignoring late or unrelated chunks.
    pub fn push_delta(&mut self, item_seq: u64, text: &str, reasoning: bool) {
        if text.is_empty() {
            return;
        }
        let Some(index) = self.cell_index(item_seq) else {
            return;
        };
        let cell = &mut self.cells[index];
        let body = match (&mut cell.kind, reasoning) {
            (
                CellKind::Item(TranscriptKind::Assistant {
                    text,
                    complete: false,
                }),
                false,
            )
            | (
                CellKind::Item(TranscriptKind::Reasoning {
                    text,
                    complete: false,
                }),
                true,
            ) => text,
            _ => return,
        };
        body.push_str(text);
        cell.version = cell.version.wrapping_add(1);
        self.live_cell = Some(item_seq);
        self.turn_bytes = self.turn_bytes.saturating_add(text.len());
        let size = self.cell_bytes.entry(item_seq).or_default();
        *size = size.saturating_add(text.len());
        self.bytes = self.bytes.saturating_add(text.len());
        self.enforce_limits();
    }

    /// Output a running tool call has produced, for the cell at `cell_id`.
    ///
    /// Anything that is not a tool cell still `Running` is refused, and clears
    /// the cell's buffer if it had one: a delta that outlives its call (a
    /// chunk in flight when the final item lands) must not leave a live body
    /// behind that nothing ever draws and nothing ever frees.
    pub fn push_tool_output(&mut self, cell_id: u64, chunk: &str) {
        let running = self.cell_index(cell_id).is_some_and(|index| {
            matches!(
                &self.cells[index].kind,
                CellKind::Item(TranscriptKind::ToolCall {
                    status: ToolStatus::Running,
                    ..
                })
            )
        });

        if running {
            self.tool_streams.push(cell_id, chunk);
        } else {
            self.tool_streams.remove(cell_id);
        }
    }
}
