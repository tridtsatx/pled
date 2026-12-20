//! Streaming and transcript-replay deduplication state for ACP mapping.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, SessionUpdate, TextContent};
use pled_harness_types::transcript::{ToolStatus, TranscriptItem, TranscriptKind};

use super::MAPPING_RETENTION_LIMIT;
use super::events::final_item_update;
use super::transcript::{tool_call_update, transcript_item_to_session_updates};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ToolView {
    name: String,
    title: String,
    preview: String,
}

fn tool_view(kind: &TranscriptKind) -> ToolView {
    match kind {
        TranscriptKind::ToolCall {
            name,
            title,
            preview,
            ..
        } => ToolView {
            name: name.clone(),
            title: title.clone(),
            preview: preview.clone(),
        },
        TranscriptKind::User { .. }
        | TranscriptKind::Assistant { .. }
        | TranscriptKind::Reasoning { .. }
        | TranscriptKind::Notice { .. }
        | TranscriptKind::Permission(_)
        | TranscriptKind::Question { .. }
        | TranscriptKind::BashCommand { .. }
        | TranscriptKind::Images { .. }
        | TranscriptKind::Files { .. }
        | TranscriptKind::AgentMessage { .. } => ToolView::default(),
    }
}

/// Tracks streaming state for a prompt turn to avoid duplicate chunks on item updates.
#[derive(Debug, Default)]
pub struct MappingState {
    pub streamed_items: HashMap<u64, String>,
    pub(super) completed_items: HashSet<u64>,
    pub(super) replayed_items: HashSet<u64>,
    pub(super) tool_statuses: HashMap<u64, ToolStatus>,
    pub(super) tool_views: HashMap<u64, ToolView>,
    pub(super) retained_items: HashSet<u64>,
    retention_order: VecDeque<u64>,
    replayed_floor: u64,
    /// Session working directory: tool paths are relative to it, ACP wants
    /// them absolute. Empty until set, which drops relative locations.
    pub(super) cwd: PathBuf,
}

impl MappingState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mapping state for a session working in `cwd`.
    pub fn with_cwd(cwd: PathBuf) -> Self {
        Self {
            cwd,
            ..Self::default()
        }
    }

    pub fn clear(&mut self) {
        self.streamed_items.clear();
        self.completed_items.clear();
        self.replayed_items.clear();
        self.tool_statuses.clear();
        self.tool_views.clear();
        self.retained_items.clear();
        self.retention_order.clear();
        self.replayed_floor = 0;
    }

    pub fn finish_turn(&mut self) {
        self.streamed_items
            .retain(|item_seq, _| !self.completed_items.contains(item_seq));
    }

    fn retired(&self, item_seq: u64) -> bool {
        item_seq <= self.replayed_floor
    }

    fn track_item(&mut self, item_seq: u64) {
        if self.retired(item_seq) {
            return;
        }
        if self.retained_items.insert(item_seq) {
            self.retention_order.push_back(item_seq);
        }
        while self.retention_order.len() > MAPPING_RETENTION_LIMIT {
            let Some(oldest) = self.retention_order.pop_front() else {
                break;
            };
            self.retained_items.remove(&oldest);
            self.completed_items.remove(&oldest);
            self.replayed_items.remove(&oldest);
            self.tool_statuses.remove(&oldest);
            self.tool_views.remove(&oldest);
            self.streamed_items.remove(&oldest);
            self.replayed_floor = self.replayed_floor.max(oldest);
        }
    }

    pub fn seed_transcript(&mut self, floor: u64, items: &[(u64, String, bool)]) {
        let seen = items.iter().map(|(seq, _, _)| *seq).collect::<Vec<_>>();
        self.seed_transcript_with_seen(floor, items, &seen);
    }

    pub fn seed_transcript_with_seen(
        &mut self,
        _floor: u64,
        items: &[(u64, String, bool)],
        seen: &[u64],
    ) {
        for (seq, text, complete) in items {
            if self.retired(*seq) {
                continue;
            }
            self.track_item(*seq);
            self.streamed_items.insert(*seq, text.clone());
            if *complete {
                self.completed_items.insert(*seq);
                self.streamed_items.remove(seq);
            } else {
                self.completed_items.remove(seq);
            }
        }
        for seq in seen {
            self.mark_item_replayed(*seq);
        }
    }

    pub fn seed_tool_statuses(&mut self, statuses: &[(u64, ToolStatus)]) {
        for (seq, status) in statuses {
            if self.retired(*seq) {
                continue;
            }
            self.track_item(*seq);
            self.tool_statuses.insert(*seq, *status);
        }
    }

    pub fn replay_transcript(
        &mut self,
        items: &[TranscriptItem],
    ) -> Result<Vec<SessionUpdate>, String> {
        let mut updates = Vec::new();
        for item in items {
            updates.extend(self.replay_transcript_item(item)?);
        }
        Ok(updates)
    }

    pub(crate) fn replay_transcript_item(
        &mut self,
        item: &TranscriptItem,
    ) -> Result<Vec<SessionUpdate>, String> {
        if !item.agent.is_main() || self.retired(item.seq) {
            return Ok(Vec::new());
        }
        let is_new = !self.replayed_items.contains(&item.seq);
        let updates = match &item.kind {
            TranscriptKind::Assistant { text, complete } if *complete => {
                self.validate_authoritative(item.seq, text)?;
                final_item_update(self, item.seq, text, true, false)
            }
            TranscriptKind::Assistant { text, .. }
                if is_new || !self.completed_items.contains(&item.seq) =>
            {
                self.replay_partial_text(item.seq, text, false)?
            }
            TranscriptKind::Reasoning { text, complete } if *complete => {
                self.validate_authoritative(item.seq, text)?;
                final_item_update(self, item.seq, text, true, true)
            }
            TranscriptKind::Reasoning { text, .. }
                if is_new || !self.completed_items.contains(&item.seq) =>
            {
                self.replay_partial_text(item.seq, text, true)?
            }
            TranscriptKind::Assistant { .. } | TranscriptKind::Reasoning { .. } => Vec::new(),
            TranscriptKind::ToolCall { status, .. } => {
                self.track_item(item.seq);
                let status_changed = self.tool_statuses.insert(item.seq, *status) != Some(*status);
                let view = tool_view(&item.kind);
                let view_changed = self.tool_views.get(&item.seq) != Some(&view);
                self.tool_views.insert(item.seq, view);
                if is_new {
                    transcript_item_to_session_updates(item, &self.cwd)
                } else if status_changed || view_changed {
                    tool_call_update(item, &self.cwd)
                } else {
                    Vec::new()
                }
            }
            TranscriptKind::User { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => {
                if is_new {
                    transcript_item_to_session_updates(item, &self.cwd)
                } else {
                    Vec::new()
                }
            }
        };
        self.mark_item_replayed(item.seq);
        self.remember_item(item);
        Ok(updates)
    }

    fn validate_authoritative(&self, item_seq: u64, authoritative: &str) -> Result<(), String> {
        if self.completed_items.contains(&item_seq) {
            return Ok(());
        }
        if self
            .streamed_items
            .get(&item_seq)
            .is_some_and(|streamed| !authoritative.starts_with(streamed.as_str()))
        {
            return Err(format!(
                "authoritative transcript item {item_seq} diverges from the ACP v1 prefix"
            ));
        }
        Ok(())
    }

    fn replay_partial_text(
        &mut self,
        item_seq: u64,
        authoritative: &str,
        reasoning: bool,
    ) -> Result<Vec<SessionUpdate>, String> {
        if self.retired(item_seq) || self.completed_items.contains(&item_seq) {
            return Ok(Vec::new());
        }
        self.track_item(item_seq);
        self.validate_authoritative(item_seq, authoritative)?;
        let suffix = self
            .streamed_items
            .get(&item_seq)
            .map_or(authoritative, |streamed| &authoritative[streamed.len()..]);
        self.streamed_items
            .insert(item_seq, authoritative.to_owned());
        if suffix.is_empty() {
            return Ok(Vec::new());
        }
        let content = ContentChunk::new(ContentBlock::Text(TextContent::new(suffix.to_owned())));
        Ok(if reasoning {
            vec![SessionUpdate::AgentThoughtChunk(content)]
        } else {
            vec![SessionUpdate::AgentMessageChunk(content)]
        })
    }

    pub fn remember_item(&mut self, item: &TranscriptItem) {
        if !item.agent.is_main() || self.retired(item.seq) {
            return;
        }
        self.remember_tool_call(item);
        self.track_item(item.seq);
        let (text, complete) = match &item.kind {
            TranscriptKind::Assistant { text, complete }
            | TranscriptKind::Reasoning { text, complete } => (text, *complete),
            TranscriptKind::User { .. }
            | TranscriptKind::ToolCall { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::BashCommand { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => return,
        };
        if complete {
            self.completed_items.insert(item.seq);
            return;
        }
        self.completed_items.remove(&item.seq);
        self.streamed_items.insert(item.seq, text.clone());
    }

    pub(crate) fn remember_tool_call(&mut self, item: &TranscriptItem) {
        if !item.agent.is_main() || self.retired(item.seq) {
            return;
        }
        let TranscriptKind::ToolCall { status, .. } = &item.kind else {
            return;
        };
        self.track_item(item.seq);
        self.tool_statuses.insert(item.seq, *status);
        self.tool_views.insert(item.seq, tool_view(&item.kind));
    }

    pub(super) fn mark_item_replayed(&mut self, item_seq: u64) {
        if self.retired(item_seq) {
            return;
        }
        self.track_item(item_seq);
        self.replayed_items.insert(item_seq);
    }

    pub(super) fn record_delta(&mut self, item_seq: u64, text: &str) -> bool {
        if self.retired(item_seq) || self.completed_items.contains(&item_seq) {
            return false;
        }
        self.mark_item_replayed(item_seq);
        self.streamed_items
            .entry(item_seq)
            .or_default()
            .push_str(text);
        true
    }

    pub(super) fn take_final_text(&mut self, item_seq: u64, authoritative: &str) -> Option<String> {
        if self.retired(item_seq) || self.completed_items.contains(&item_seq) {
            return None;
        }
        self.track_item(item_seq);
        let (prefix_matches, suffix) = self.streamed_items.get(&item_seq).map_or(
            (
                true,
                (!authoritative.is_empty()).then(|| authoritative.to_owned()),
            ),
            |streamed| {
                let matches = authoritative.starts_with(streamed.as_str());
                let suffix = if matches && authoritative.len() > streamed.len() {
                    Some(authoritative[streamed.len()..].to_owned())
                } else {
                    None
                };
                (matches, suffix)
            },
        );
        self.completed_items.insert(item_seq);
        if !prefix_matches {
            self.streamed_items
                .insert(item_seq, authoritative.to_owned());
            return None;
        }
        self.streamed_items.remove(&item_seq);
        suffix
    }
}
