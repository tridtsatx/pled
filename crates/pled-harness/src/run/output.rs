//! Reconcile streamed transcript items and render text or JSON output.

use super::*;

impl RunState {
    pub(super) fn prune_items(&mut self) {
        while self.items.len() > MAX_RETAINED_TRANSCRIPT_ITEMS {
            let Some(seq) = self.items.keys().min().copied() else {
                break;
            };
            self.items.remove(&seq);
            self.item_floor = Some(self.item_floor.map_or(seq, |floor| floor.max(seq)));
        }
    }

    fn apply_delta(&mut self, agent: &AgentId, item_seq: u64, text: &str) -> Option<String> {
        if !agent.is_main()
            || text.is_empty()
            || self.item_floor.is_some_and(|floor| item_seq <= floor)
        {
            return None;
        }
        let output = {
            let item = self.items.entry(item_seq).or_default();
            if item.complete {
                return None;
            }
            item.text.push_str(text);
            text.to_owned()
        };
        self.prune_items();
        Some(output)
    }

    fn apply_item(&mut self, item: &TranscriptItem) -> Option<String> {
        let (text, complete) = match &item.kind {
            TranscriptKind::Assistant { text, complete } => (text, *complete),
            _ => return None,
        };
        if !item.agent.is_main() || self.item_floor.is_some_and(|floor| item.seq <= floor) {
            return None;
        }
        let output = self.items.entry(item.seq).or_default();
        if output.complete {
            return None;
        }
        if !complete {
            if !output.text.is_empty() && !text.starts_with(&output.text) {
                self.prune_items();
                return None;
            }
            output.text = text.clone();
            self.prune_items();
            return None;
        }
        let addition = authoritative_delta(&output.text, text);
        output.text = text.clone();
        output.complete = true;
        self.prune_items();
        (!addition.is_empty()).then_some(addition.to_owned())
    }

    pub(super) fn apply_event(&mut self, event: &Event) -> Vec<String> {
        match event {
            Event::TextDelta {
                agent,
                item_seq,
                text,
            } => self
                .apply_delta(agent, *item_seq, text)
                .into_iter()
                .collect(),
            Event::ItemAdded(item) | Event::ItemUpdated(item) => {
                self.apply_item(item).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn should_replay_item(&self, item: &TranscriptItem) -> bool {
        item.agent.is_main()
            && (self.item_floor.is_none_or(|floor| item.seq > floor)
                || self.items.contains_key(&item.seq))
    }

    pub(super) fn replay_snapshot(&mut self, snapshot: &SessionSnapshot) -> Vec<String> {
        let mut output = Vec::new();
        for item in &snapshot.transcript {
            if self.should_replay_item(item)
                && let Some(text) = self.apply_item(item)
            {
                output.push(text);
            }
        }
        output
    }

    pub(super) fn final_assistant_text(&self) -> String {
        self.items
            .iter()
            .max_by_key(|(seq, _)| *seq)
            .map(|(_, item)| item.text.clone())
            .unwrap_or_default()
    }

    pub(super) fn observe_tool(&mut self, item: &TranscriptItem) -> Option<(String, ToolStatus)> {
        let TranscriptKind::ToolCall {
            call_id,
            title,
            status,
            ..
        } = &item.kind
        else {
            return None;
        };
        if self.tool_statuses.get(call_id) == Some(status) {
            return None;
        }
        if self
            .tool_statuses
            .insert(call_id.clone(), *status)
            .is_none()
        {
            self.tool_status_order.push_back(call_id.clone());
        }
        while self.tool_statuses.len() > MAX_RETAINED_TOOL_STATUSES {
            if let Some(evicted) = self.tool_status_order.pop_front() {
                self.tool_statuses.remove(&evicted);
            }
        }
        Some((title.clone(), *status))
    }
}

fn authoritative_delta<'a>(existing: &str, canonical: &'a str) -> &'a str {
    if canonical.is_empty() {
        return "";
    }
    if let Some(remainder) = canonical.strip_prefix(existing) {
        return remainder;
    }
    if existing.starts_with(canonical) {
        return "";
    }
    let common = canonical
        .char_indices()
        .zip(existing.char_indices())
        .take_while(|((_, left), (_, right))| left == right)
        .last()
        .map(|((index, character), _)| index + character.len_utf8())
        .unwrap_or(0);
    if common == 0 {
        canonical
    } else {
        &canonical[common..]
    }
}

pub(super) fn print_text(text: &str) {
    if text.is_empty() {
        return;
    }
    print!("{text}");
    let _ = std::io::stdout().flush();
}

pub(super) fn print_stdout_line(line: &str) -> anyhow::Result<()> {
    println!("{line}");
    let _ = std::io::stdout().flush();
    Ok(())
}

pub(super) fn json_event_line(
    state: &mut RunState,
    context: &ClientEventContext,
    current_context: &ClientEventContext,
    seq: u64,
    event: &Event,
) -> anyhow::Result<Option<String>> {
    if !state.accept_event_for(context, current_context, seq, event) {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(&serde_json::json!({
        "seq": seq,
        "event": event,
    }))?))
}

pub(super) fn snapshot_json_line(
    recovery_reason: Option<&str>,
    snapshot: &SessionSnapshot,
) -> anyhow::Result<String> {
    let value = match recovery_reason {
        Some(reason) => serde_json::json!({
            "type": "recovery",
            "reason": reason,
            "snapshot": snapshot,
        }),
        None => serde_json::json!({
            "type": "snapshot",
            "snapshot": snapshot,
        }),
    };
    Ok(serde_json::to_string(&value)?)
}

pub(super) fn finish_turn(stop: TurnStop, json: bool) -> anyhow::Result<()> {
    if !json {
        println!();
        let _ = std::io::stdout().flush();
    }
    match stop {
        TurnStop::Completed => Ok(()),
        TurnStop::Interrupted => Err(anyhow::anyhow!("{}", t!("cli-run-turn-interrupted"))),
        TurnStop::Failed { message } => {
            let hint = pled_harness_app::error_text::context_length_hint(&message);
            let mut text = t!("cli-run-turn-failed", message = message);
            if let Some(hint) = hint {
                text.push('\n');
                text.push_str(&hint);
            }
            Err(anyhow::anyhow!(text))
        }
    }
}

pub(super) fn tool_status_key(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Running => key!("cli-run-tool-running"),
        ToolStatus::Ok => key!("cli-run-tool-ok"),
        ToolStatus::Error => key!("cli-run-tool-error"),
        ToolStatus::Backgrounded => key!("cli-run-tool-backgrounded"),
        ToolStatus::Denied => key!("cli-run-tool-denied"),
    }
}
