//! Mapping from `pled_harness_types` transcript items and `ToolCallDetails` into [`ToolCallRow`].

use pled_harness_types::{ToolCallDetails, TranscriptItem, TranscriptKind};

use super::ansi::{contains_truncation_marker, strip_ansi};
use super::bash_view::take_timed_out;
use super::document;
use super::model::{BackgroundTaskMeta, ToolCallRow, ToolKind, ToolPatch, ToolRowStatus};

impl ToolCallRow {
    /// Maps a [`TranscriptItem`] to a [`ToolCallRow`] when the item represents a tool or command.
    pub fn from_transcript_item(item: &TranscriptItem) -> Option<Self> {
        let mut row = Self::from_transcript(&item.kind)?;
        if row.id.is_empty() {
            row.id = format!("seq-{}", item.seq);
        }
        Some(row)
    }

    /// Maps [`TranscriptKind::ToolCall`] (and [`TranscriptKind::BashCommand`]) into [`ToolCallRow`].
    pub fn from_transcript(kind: &TranscriptKind) -> Option<Self> {
        match kind {
            TranscriptKind::ToolCall {
                call_id,
                name,
                title,
                intent,
                status,
                preview,
                diff,
                duration_ms,
                task,
            } => {
                let row_status = ToolRowStatus::from(*status);
                let tool_kind = ToolKind::from_tool_name(name);
                let raw_arg = strip_ansi(extract_title_arg(name, title));
                let preview_clean = strip_ansi(preview);
                // A finished call's timed-out marker line becomes the row's chip.
                let (timed_out, preview_clean) = if row_status == ToolRowStatus::Running {
                    (false, preview_clean)
                } else {
                    take_timed_out(preview_clean)
                };

                let arg = resolve_summary_arg(name, &raw_arg, &preview_clean, row_status);
                let summary = if tool_kind == ToolKind::Mcp && name.contains("__") {
                    format_mcp_summary(name, &arg)
                } else {
                    arg.clone()
                };

                let command = if tool_kind == ToolKind::Bash && !arg.is_empty() {
                    Some(arg)
                } else {
                    None
                };

                let (exit_code, cleaned_output) = if row_status == ToolRowStatus::Running {
                    let streaming = if is_raw_json_object(&preview_clean) {
                        extract_streaming_content(name, &preview_clean).unwrap_or_default()
                    } else {
                        preview_clean.clone()
                    };
                    (None, streaming)
                } else {
                    extract_exit_code_and_output(&preview_clean)
                };

                let output_truncated = contains_truncation_marker(&preview_clean);
                let is_new_file = matches!(name.as_str(), "write" | "write_file");

                Some(Self {
                    id: call_id.as_str().to_owned(),
                    name: name.clone(),
                    kind: tool_kind,
                    status: row_status,
                    title: ToolKind::default_title(name),
                    summary,
                    meta: intent.clone(),
                    note: None,
                    command,
                    cwd: None,
                    exit_code,
                    timed_out,
                    duration_ms: *duration_ms,
                    diff_stats: diff.map(|d| (d.added, d.removed)),
                    output: cleaned_output,
                    output_truncated,
                    patches: Vec::new(),
                    background_task: task.as_ref().map(|t| BackgroundTaskMeta::new(t.as_str())),
                    is_new_file,
                    images: Vec::new(),
                    images_more: 0,
                })
            }
            TranscriptKind::BashCommand {
                command,
                output,
                exit_code,
                truncated,
            } => {
                let status = match exit_code {
                    Some(0) | None => ToolRowStatus::Ok,
                    Some(_) => ToolRowStatus::Failed,
                };
                Some(Self {
                    id: String::new(),
                    name: "bash".to_owned(),
                    kind: ToolKind::Bash,
                    status,
                    title: "Bash".to_owned(),
                    summary: command.clone(),
                    meta: None,
                    note: None,
                    command: Some(command.clone()),
                    cwd: None,
                    exit_code: *exit_code,
                    timed_out: false,
                    duration_ms: None,
                    diff_stats: None,
                    output: strip_ansi(output),
                    output_truncated: *truncated,
                    patches: Vec::new(),
                    background_task: None,
                    is_new_file: false,
                    images: Vec::new(),
                    images_more: 0,
                })
            }
            TranscriptKind::User { .. }
            | TranscriptKind::Assistant { .. }
            | TranscriptKind::Reasoning { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::AgentMessage { .. } => None,
        }
    }

    /// Merges durable full arguments, output, and patches returned by `Request::GetToolCall`.
    pub fn with_details(mut self, details: &ToolCallDetails) -> Self {
        if let Some(cmd) = details.arguments.get("command").and_then(|v| v.as_str())
            && !cmd.trim().is_empty()
        {
            self.command = Some(cmd.trim().to_owned());
            if self.kind == ToolKind::Bash {
                self.summary = cmd.trim().to_owned();
            }
        }
        if let Some(cwd) = details.arguments.get("cwd").and_then(|v| v.as_str())
            && !cwd.trim().is_empty()
        {
            self.cwd = Some(cwd.trim().to_owned());
        }
        if let Some(path) = details
            .arguments
            .get("path")
            .or_else(|| details.arguments.get("file_path"))
            .and_then(|v| v.as_str())
            && !path.trim().is_empty()
            && self.kind != ToolKind::Bash
        {
            self.summary = path.trim().to_owned();
        }
        if let Some(result) = &details.result {
            let clean = strip_ansi(result);
            let (timed_out, clean) = take_timed_out(clean);
            self.timed_out |= timed_out;
            let (code, body) = extract_exit_code_and_output(&clean);
            if self.exit_code.is_none() {
                self.exit_code = code;
            }
            self.output = body;
        }
        if !details.patches.is_empty() {
            self.patches = details.patches.iter().map(ToolPatch::from).collect();
            if self
                .patches
                .iter()
                .all(|p| p.before.is_none() && p.after.is_some())
            {
                self.is_new_file = true;
                if self.kind == ToolKind::Edit {
                    self.title = pled_harness_i18n::t!("transcript-tool-title-create");
                }
            }
        }
        if self.kind == ToolKind::Read {
            self.images = details
                .images
                .iter()
                .take(document::MAX_RESULT_IMAGES)
                .cloned()
                .collect();
            self.images_more = details.images.len().saturating_sub(self.images.len());
            if self.note.is_none() {
                self.note = document::read_note(&self.summary, &details.arguments);
            }
        }
        if details.is_error && self.status == ToolRowStatus::Ok {
            self.status = ToolRowStatus::Failed;
        }
        self.output_truncated = details.result_truncated || details.truncated;
        self
    }

    /// Attaches live streamed output for a currently running tool call.
    pub fn with_streamed_output(mut self, streamed: &str) -> Self {
        if !streamed.is_empty() {
            self.output = strip_ansi(streamed);
        }
        self
    }
}

pub(super) fn capitalize_tool_name(name: &str) -> String {
    let mut out = String::new();
    let mut chars = name.chars();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out.replace('_', " ")
}

fn extract_title_arg<'a>(name: &str, title: &'a str) -> &'a str {
    let prefix_len = name.len();
    if title
        .get(..prefix_len)
        .is_some_and(|head| head.eq_ignore_ascii_case(name))
    {
        return title[prefix_len..].trim_start();
    }
    title.trim()
}

fn resolve_summary_arg(name: &str, raw_arg: &str, preview: &str, status: ToolRowStatus) -> String {
    let trimmed = raw_arg.trim();
    if !trimmed.is_empty() {
        if is_raw_json_object(trimmed) {
            return extract_salient_json_arg(name, trimmed).unwrap_or_default();
        }
        return trimmed.to_owned();
    }
    if status == ToolRowStatus::Running && is_raw_json_object(preview) {
        return extract_salient_json_arg(name, preview).unwrap_or_default();
    }
    String::new()
}

fn is_raw_json_object(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

fn format_mcp_summary(name: &str, arg: &str) -> String {
    let base = match name.split_once("__") {
        Some((server, tool)) => format!("{server} · {tool}"),
        None => name.to_owned(),
    };
    if arg.is_empty() {
        base
    } else {
        format!("{base} ({arg})")
    }
}

fn extract_streaming_content(name: &str, preview: &str) -> Option<String> {
    let key = match name {
        "write" | "write_file" | "multi_edit" => "\"content\"",
        "edit" | "edit_file" => "\"new_string\"",
        _ => return None,
    };
    let at = preview.find(key)?;
    let rest = preview[at + key.len()..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    let mut chars = rest.chars();
    if chars.next()? != '"' {
        return None;
    }
    Some(decode_partial_json_string(chars.as_str()))
}

fn extract_salient_json_arg(tool: &str, json_prefix: &str) -> Option<String> {
    let pairs = scan_top_level_json_strings(json_prefix);
    let preferred: &[&str] = match tool {
        "agent" => &["name", "prompt", "agent_id", "kind", "action"],
        "ask_question" => &["question", "header"],
        "ask_parent" => &["question"],
        "bg" => &["task_id", "action", "message"],
        _ => &[
            "command",
            "pattern",
            "query",
            "path",
            "file_path",
            "file",
            "url",
            "uri",
        ],
    };
    for key in preferred {
        if let Some((_, val)) = pairs.iter().find(|(k, _)| k == key)
            && !val.trim().is_empty()
        {
            return Some(first_line_capped(val));
        }
    }
    // Last resort: the first descriptive string. A call's bulk payload never describes
    // it, and models often emit `content` before `path`: while that streams, the header
    // stays bare instead of printing the file.
    for (k, val) in pairs {
        if k != "intent"
            && k != "accept_large_output"
            && !BULK_ARGS.contains(&k.as_str())
            && !val.trim().is_empty()
        {
            return Some(first_line_capped(&val));
        }
    }
    None
}

/// Arguments that carry a call's payload (file text, patches) rather than its target.
const BULK_ARGS: &[&str] = &[
    "content",
    "new_string",
    "old_string",
    "text",
    "body",
    "patch",
    "diff",
    "data",
    "edits",
];

/// One header-sized line of an argument value: the first non-blank line, capped.
fn first_line_capped(value: &str) -> String {
    value
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

fn scan_top_level_json_strings(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut rest = text.trim_start();
    let Some(after_brace) = rest.strip_prefix('{') else {
        return pairs;
    };
    rest = after_brace;

    loop {
        rest = rest.trim_start();
        let Some(after_quote) = rest.strip_prefix('"') else {
            break;
        };
        let Some((key, after_key)) = split_json_string(after_quote) else {
            break;
        };
        rest = after_key.trim_start();
        let Some(after_colon) = rest.strip_prefix(':') else {
            break;
        };
        rest = after_colon.trim_start();

        if let Some(after_val_quote) = rest.strip_prefix('"') {
            if let Some((val, after_val)) = split_json_string(after_val_quote) {
                pairs.push((key, val));
                rest = after_val;
            } else {
                pairs.push((key, decode_partial_json_string(after_val_quote)));
                break;
            }
        } else if rest.starts_with('{') || rest.starts_with('[') {
            rest = skip_json_nested(rest);
        } else {
            rest = rest.trim_start_matches(|c: char| !matches!(c, ',' | '}' | ']'));
        }

        rest = rest.trim_start();
        if let Some(after_comma) = rest.strip_prefix(',') {
            rest = after_comma;
        } else {
            break;
        }
    }
    pairs
}

fn split_json_string(after_open_quote: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = after_open_quote.chars();
    loop {
        match chars.next()? {
            '"' => return Some((out, chars.as_str())),
            '\\' => read_escape(&mut chars, &mut out)?,
            ch => out.push(ch),
        }
    }
}

/// The string so far when the closing quote has not arrived yet.
fn decode_partial_json_string(after_open_quote: &str) -> String {
    let mut out = String::new();
    let mut chars = after_open_quote.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => {
                if read_escape(&mut chars, &mut out).is_none() {
                    break;
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Decodes the JSON escape after a consumed backslash (`\n`, `\"`, `\u00e9`, surrogate
/// pairs) into `out`. `None` when the text ends inside the escape: a still-streaming
/// string, which the caller treats as "wait for more".
fn read_escape(chars: &mut std::str::Chars<'_>, out: &mut String) -> Option<()> {
    match chars.next()? {
        'n' => out.push('\n'),
        'r' => out.push('\r'),
        't' => out.push('\t'),
        'b' => out.push('\u{8}'),
        'f' => out.push('\u{c}'),
        'u' => {
            let unit = read_hex4(chars)?;
            if (0xD800..0xDC00).contains(&unit) {
                // High surrogate: its low half follows as another `\uXXXX`.
                let mut ahead = chars.clone();
                if ahead.next()? != '\\' || ahead.next()? != 'u' {
                    out.push('\u{FFFD}');
                    return Some(());
                }
                let low = read_hex4(&mut ahead)?;
                if (0xDC00..0xE000).contains(&low) {
                    let code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                    *chars = ahead;
                } else {
                    out.push('\u{FFFD}');
                }
            } else {
                out.push(char::from_u32(unit).unwrap_or('\u{FFFD}'));
            }
        }
        other => out.push(other),
    }
    Some(())
}

/// Four hex digits; `None` when the text ends first, U+FFFD-worthy garbage reads as 0xFFFD.
fn read_hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut value = 0u32;
    for _ in 0..4 {
        match chars.next()?.to_digit(16) {
            Some(digit) => value = value * 16 + digit,
            None => return Some(0xFFFD),
        }
    }
    Some(value)
}

fn skip_json_nested(input: &str) -> &str {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (ix, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &input[ix + ch.len_utf8()..];
                }
            }
            _ => {}
        }
    }
    ""
}

fn extract_exit_code_and_output(preview: &str) -> (Option<i32>, String) {
    let mut exit_code = None;
    let mut lines = Vec::new();

    for line in preview.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[exit code ")
            && let Some(num) = rest.strip_suffix(']')
            && let Ok(code) = num.trim().parse::<i32>()
        {
            exit_code = Some(code);
            continue;
        }
        lines.push(line);
    }

    (exit_code, lines.join("\n"))
}
