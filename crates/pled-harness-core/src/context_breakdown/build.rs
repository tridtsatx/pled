//! The pure part of the context breakdown: prompt pieces and history rows in, items out.

use std::collections::HashMap;
use std::sync::Arc;

use pled_harness_types::{
    CacheBreakpoint, CallId, ContentBlock, ContextBreakdown, ContextItem, ContextKind,
    MAX_CONTEXT_ITEMS, Message, MessageKind, Role, context_text, estimate_tokens,
    estimate_tokens_for_chars,
};

use super::marks::{self, Call};
use crate::compaction::{PINNED_TOOLS, STUB_PREFIX, key_arg};

/// What the request carries before the history.
pub(crate) struct PromptParts<'a> {
    pub system_static: &'a str,
    /// The rendered dynamic part; `None` before the first request froze it.
    pub dynamic: Option<&'a str>,
    pub tool_names: Vec<&'a str>,
    pub tool_tokens: u32,
}

/// The agent's history as the next request would carry it.
pub(crate) struct HistoryParts<'a> {
    pub summary: Option<&'a str>,
    pub rows: &'a [(u64, Arc<Message>)],
    /// `rows[..wire_len]` is what the provider already holds cached.
    pub wire_len: usize,
}

/// Dynamic prompt sections: title → text including its `## ` line.
fn sections(dynamic: &str) -> Vec<(&str, &str)> {
    let mut starts: Vec<usize> = Vec::new();
    if dynamic.starts_with("## ") {
        starts.push(0);
    }
    starts.extend(dynamic.match_indices("\n## ").map(|(at, _)| at + 1));
    starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let end = starts.get(n + 1).copied().unwrap_or(dynamic.len());
            let body = &dynamic[start..end];
            let title = body.lines().next().unwrap_or("").trim_start_matches("## ");
            (title.trim(), body)
        })
        .collect()
}

fn item(
    id: &str,
    kind: ContextKind,
    label: &str,
    note: Option<String>,
    tokens: u32,
) -> ContextItem {
    ContextItem {
        id: id.to_string(),
        kind,
        label: context_text(label),
        note: note.map(|n| context_text(&n)).filter(|n| !n.is_empty()),
        tokens,
        mark: None,
    }
}

/// The prompt items: system, tools, project files, memory.
fn prompt_items(prompt: &PromptParts<'_>) -> Vec<ContextItem> {
    let mut system = estimate_tokens(prompt.system_static);
    let mut tools = prompt.tool_tokens;
    let (mut files, mut memory): (Option<&str>, Option<&str>) = (None, None);
    for (title, body) in prompt.dynamic.map(sections).unwrap_or_default() {
        match title {
            "Tools" => tools = tools.saturating_add(estimate_tokens(body)),
            "Project Instructions" => match body.split_once("\n\n# Memory (") {
                Some((instructions, _)) => {
                    files = Some(instructions);
                    memory = Some(&body[instructions.len() + 2..]);
                }
                None => files = Some(body),
            },
            _ => system = system.saturating_add(estimate_tokens(body)),
        }
    }
    let file_names: Vec<&str> = files
        .map(|text| {
            text.lines()
                .filter_map(|l| l.strip_prefix("# /"))
                .filter_map(|path| path.rsplit('/').next())
                .collect()
        })
        .unwrap_or_default();
    let mut out = vec![
        item(
            "system",
            ContextKind::System,
            "System prompt",
            Some(if prompt.dynamic.is_some() {
                "static rules, environment, skills".to_string()
            } else {
                "static rules; environment not rendered yet".to_string()
            }),
            system,
        ),
        item(
            "tools",
            ContextKind::Tools,
            "Tool definitions",
            Some(format!("{} tools", prompt.tool_names.len())),
            tools,
        ),
    ];
    if let Some(text) = files {
        let note = (!file_names.is_empty()).then(|| file_names.join(", "));
        out.push(item(
            "files",
            ContextKind::Files,
            "Project instructions",
            note,
            estimate_tokens(text),
        ));
    }
    if let Some(text) = memory {
        out.push(item(
            "memory",
            ContextKind::Memory,
            "Memory",
            Some("pinned entries and an index".to_string()),
            estimate_tokens(text),
        ));
    }
    out
}

fn block_tokens(block: &ContentBlock) -> u32 {
    estimate_tokens_for_chars(match block {
        ContentBlock::Text { text } | ContentBlock::Reasoning { text, .. } => text.chars().count(),
        ContentBlock::ToolUse { name, input, .. } => name.len() + input.to_string().len(),
        ContentBlock::ToolResult { content, .. } => content.chars().count(),
        ContentBlock::Image { source } => source.estimate_chars(),
    })
}

fn verb(name: &str) -> &str {
    match name {
        "read" => "Read",
        "edit" | "multi_edit" => "Edit",
        "write" => "Write",
        "grep" => "Search",
        "glob" => "Find files",
        "bash" => "Run",
        "webfetch" => "Fetch",
        "websearch" | "WebSearch" | "search_web" | "web_search" => "Web search",
        other => other,
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    context_text(&line.chars().take(80).collect::<String>())
}

/// One tool call as an item: the call's input and its result together.
fn tool_item(call: &Call<'_>) -> ContextItem {
    let key = key_arg(&call.input).unwrap_or_default();
    let label = format!("{} {key}", verb(call.name));
    let note = match &call.result {
        Some(done) if done.text.starts_with(STUB_PREFIX) => Some("pruned".to_string()),
        Some(done) if done.is_error => Some(format!("failed: {}", first_line(done.text))),
        Some(done) => Some(first_line(done.text)),
        None => Some("no result yet".to_string()),
    };
    let kind = if call.name == "agent" {
        ContextKind::Agent
    } else {
        ContextKind::Tool
    };
    // Tokens start at zero: the call's input and the result are added from the
    // messages, where every block is seen exactly once.
    item(&format!("t:{}", call.id), kind, &label, note, 0)
}

fn kind_label(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::System => "system",
        ContextKind::Tools => "tool definitions",
        ContextKind::Files => "project files",
        ContextKind::Memory => "memory",
        ContextKind::Summary => "summary",
        ContextKind::User => "your messages",
        ContextKind::Assistant => "replies",
        ContextKind::Tool => "tool results",
        ContextKind::Agent => "subagent results",
    }
}

/// Folds the oldest unmarked history items into one item per kind until at most
/// `room` items are left; marked items stay (prune acts on them whether shown or not).
fn fold_oldest(items: Vec<ContextItem>, room: usize) -> Vec<ContextItem> {
    if items.len() <= room {
        return items;
    }
    let mut excess = items.len() - room;
    let mut folded: Vec<(ContextKind, u32, u32)> = Vec::new();
    let mut kept = Vec::with_capacity(room);
    for it in items {
        if excess > 0 && it.mark.is_none() {
            excess -= 1;
            match folded.iter_mut().find(|(kind, ..)| *kind == it.kind) {
                Some((_, count, tokens)) => {
                    *count += 1;
                    *tokens = tokens.saturating_add(it.tokens);
                }
                None => folded.push((it.kind, 1, it.tokens)),
            }
        } else {
            kept.push(it);
        }
    }
    let mut out: Vec<ContextItem> = folded
        .into_iter()
        .map(|(kind, count, tokens)| {
            item(
                &format!("older:{}", kind_label(kind)),
                kind,
                &format!("Earlier {} ({count})", kind_label(kind)),
                Some("folded to keep the list short".to_string()),
                tokens,
            )
        })
        .collect();
    out.extend(kept);
    out
}

/// [`build_with_milestones`] without the model's own marks or extra cache milestones.
#[cfg(test)]
pub(crate) fn build(prompt: &PromptParts<'_>, history: &HistoryParts<'_>) -> ContextBreakdown {
    build_with_milestones(prompt, history, &[], &[])
}

/// [`build_with_milestones`] without extra cache milestones.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn build_with_marks(
    prompt: &PromptParts<'_>,
    history: &HistoryParts<'_>,
    model_marks: &[CallId],
) -> ContextBreakdown {
    build_with_milestones(prompt, history, model_marks, &[])
}

/// Why an item the model marked (and no rule did) shows as prunable.
const MODEL_MARK: &str = "Marked stale by model";

/// Builds the breakdown. No I/O; every figure is `estimate_tokens`. `model_marks` are
/// the agent's own pending marks (`context` tool); they join the rules' marks.
/// `milestone_tokens` are cumulative history token offsets (from the end of the static
/// prefix) for placed cache milestones.
pub(crate) fn build_with_milestones(
    prompt: &PromptParts<'_>,
    history: &HistoryParts<'_>,
    model_marks: &[CallId],
    milestone_tokens: &[u32],
) -> ContextBreakdown {
    let mut items = prompt_items(prompt);
    let prompt_tokens: u32 = items.iter().map(|i| i.tokens).sum();
    let head = items.len();
    if let Some(summary) = history.summary {
        items.push(item(
            "summary",
            ContextKind::Summary,
            "Compaction summary",
            Some("older turns, summarised".to_string()),
            estimate_tokens(summary),
        ));
    }

    let calls = marks::collect(history.rows);
    let marked = marks::marked(history.rows, &calls);
    let injected_marks = marks::marked_injected(history.rows);
    let call_at: HashMap<&CallId, &Call<'_>> = calls.iter().map(|c| (c.id, c)).collect();
    let mut tool_slot: HashMap<&CallId, usize> = HashMap::new();
    let mut last_tool: Option<usize> = None;
    let mut turn = 0usize;
    let mut reply_slot: Option<usize> = None;
    let mut pruned_items = 0u32;

    for (seq, msg) in history.rows.iter() {
        if msg.meta.kind == MessageKind::CompactionSummary {
            items.push(item(
                &format!("s:{seq}"),
                ContextKind::Summary,
                "Compaction summary",
                None,
                msg.estimate_tokens(),
            ));
            continue;
        }
        match msg.role {
            Role::User if msg.meta.kind == MessageKind::Normal => {
                turn += 1;
                reply_slot = None;
                items.push(item(
                    &format!("u:{seq}"),
                    ContextKind::User,
                    &format!("Turn {turn} · your message"),
                    Some(first_line(&msg.text())),
                    msg.estimate_tokens(),
                ));
            }
            Role::User | Role::System => {
                let mut it = agent_item(*seq, msg);
                if msg.role == Role::User && msg.meta.kind == MessageKind::Injected {
                    if marks::has_pruned_injected_report(&msg.text()) {
                        pruned_items += 1;
                    }
                    it.mark = injected_marks.get(seq).cloned();
                }
                items.push(it);
            }
            Role::Assistant => {
                for block in &msg.content {
                    match block {
                        ContentBlock::ToolUse { id, .. } => {
                            if let Some(call) = call_at.get(id) {
                                let mut it = tool_item(call);
                                it.tokens = it.tokens.saturating_add(block_tokens(block));
                                it.mark = marked.get(id).cloned().or_else(|| {
                                    (model_marks.contains(id) && markable(call))
                                        .then(|| MODEL_MARK.to_string())
                                });
                                tool_slot.insert(id, items.len());
                                last_tool = Some(items.len());
                                items.push(it);
                            }
                        }
                        ContentBlock::Text { .. }
                        | ContentBlock::Reasoning { .. }
                        | ContentBlock::ToolResult { .. }
                        | ContentBlock::Image { .. } => {
                            let tokens = block_tokens(block);
                            match reply_slot {
                                Some(at) => {
                                    items[at].tokens = items[at].tokens.saturating_add(tokens)
                                }
                                None => {
                                    reply_slot = Some(items.len());
                                    let label = if turn == 0 {
                                        "Replies".to_string()
                                    } else {
                                        format!("Replies, turn {turn}")
                                    };
                                    items.push(item(
                                        &format!("a:{seq}"),
                                        ContextKind::Assistant,
                                        &label,
                                        None,
                                        tokens,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            Role::Tool => {
                for block in &msg.content {
                    let slot = match block {
                        ContentBlock::ToolResult {
                            call_id, content, ..
                        } => {
                            if content.starts_with(STUB_PREFIX) {
                                pruned_items += 1;
                            }
                            tool_slot.get(call_id).copied()
                        }
                        ContentBlock::Image { .. } => last_tool,
                        ContentBlock::Text { .. }
                        | ContentBlock::Reasoning { .. }
                        | ContentBlock::ToolUse { .. } => last_tool,
                    };
                    let tokens = block_tokens(block);
                    match slot {
                        Some(at) => {
                            items[at].tokens = items[at].tokens.saturating_add(tokens);
                            last_tool = Some(at);
                        }
                        None => {
                            last_tool = Some(items.len());
                            items.push(item(
                                &format!("x:{seq}"),
                                ContextKind::Tool,
                                "Tool output",
                                None,
                                tokens,
                            ));
                        }
                    }
                }
            }
        }
    }

    let history_items = items.split_off(head);
    // Folding adds at most one item per kind; leave room for all of them.
    const KINDS: usize = 9;
    let room = MAX_CONTEXT_ITEMS.saturating_sub(head + KINDS);
    items.extend(fold_oldest(history_items, room));

    let summary_tokens = history.summary.map(estimate_tokens).unwrap_or(0);
    let mut breakpoints = vec![CacheBreakpoint {
        label: "Static prefix".to_string(),
        note: Some("system prompt, tools, project files".to_string()),
        at_tokens: prompt_tokens,
    }];
    let last_at = (history.wire_len > 0).then(|| {
        let sent: u32 = history.rows[..history.wire_len.min(history.rows.len())]
            .iter()
            .map(|(_, m)| m.estimate_tokens())
            .sum();
        prompt_tokens
            .saturating_add(summary_tokens)
            .saturating_add(sent)
    });
    for &at in milestone_tokens {
        let at_tokens = prompt_tokens.saturating_add(at);
        if at_tokens > prompt_tokens && last_at.is_none_or(|last| at_tokens < last) {
            breakpoints.push(CacheBreakpoint {
                label: "Cache milestone".to_string(),
                note: Some("extra cache breakpoint inside the history".to_string()),
                at_tokens,
            });
        }
    }
    if let Some(at_tokens) = last_at {
        breakpoints.push(CacheBreakpoint {
            label: "Last request".to_string(),
            note: Some("the provider's cache is estimated to reach here".to_string()),
            at_tokens,
        });
    }
    ContextBreakdown {
        total_tokens: items.iter().fold(0, |sum, i| sum.saturating_add(i.tokens)),
        items,
        breakpoints,
        pruned_items,
        prompt_complete: prompt.dynamic.is_some(),
    }
}

/// A model mark counts on a live result: not a stub, not a pinned tool's.
fn markable(call: &Call<'_>) -> bool {
    call.result
        .as_ref()
        .is_some_and(|r| !r.text.starts_with(STUB_PREFIX))
        && !PINNED_TOOLS.contains(&call.name)
}

fn agent_item(seq: u64, msg: &Message) -> ContextItem {
    let text = msg.text();
    let label = if text.contains("<agent_finished") {
        "Subagent result"
    } else if text.contains("<task_finished") {
        "Background task result"
    } else {
        "Harness message"
    };
    item(
        &format!("g:{seq}"),
        ContextKind::Agent,
        label,
        Some(first_line(&text)),
        msg.estimate_tokens(),
    )
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod build_tests;
