//! The tool-call cell — one card for every invocation (`mockMain` rows
//! 17-27):
//!
//! ```text
//! ╭─ ✔ bash  docker ps --format "table {{.Names}}" ───────── 0.4s ─╮
//! │ NAMES              STATUS                                       │
//! │ … more lines · ctrl+o                                           │
//! │ Exited with code 1                                              │
//! ╰─────────────────────────────────────────────────────────────────╯
//! ```
//!
//! The title in the card's top edge is the status glyph in the outcome's
//! colour, the tool name bold and its argument dim (a bash call's argument is
//! its command); the meta flush right is the duration, or `+A −R` for an edit.
//! The body holds the output in fg, a `path:line:` prefix in cyan. ANSI
//! escapes in the program's own output are stripped before render so they
//! can never restyle the card. Shared strings come from `pled_harness_render::text`
//! so this crate keeps no display literals of its own.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::anim::sweep_spans;

use pled_harness_i18n::t;
use pled_harness_render::text as rtext;
use pled_harness_render::{
    RenderOptions, render_diff_card, truncate_to_width, wrap_line, wrap_text,
};
use pled_harness_types::transcript::{DiffStat, ToolStatus};

#[path = "toolcell_args.rs"]
mod args;
#[path = "toolcell_bg.rs"]
mod bg;
#[path = "toolcell_row.rs"]
mod row;
#[path = "toolcell_stream.rs"]
mod stream;

pub(crate) use bg::{card, card_body_width, paint_block, status_bg};
#[cfg(test)]
pub(crate) use row::OUTCOMES_COUNTED;
pub(crate) use row::{compact_row, group_title, more_row};

#[cfg(test)]
use args::title_arg;
use args::{display_arg, is_content_tool, streaming_content};

#[cfg(test)]
#[path = "toolcell_tests.rs"]
mod toolcell_tests;

/// Collapsed success: first `HEAD` + last `TAIL` output lines around the fold.
pub const COLLAPSED_HEAD_LINES: usize = 6;
pub const COLLAPSED_TAIL_LINES: usize = 3;
/// Failure output is read from the end — the error sits at the bottom.
pub const ERROR_TAIL_LINES: usize = 8;
/// Ceiling on an expanded cell — expansion is a reading aid, not a 200 MB log.
pub const EXPANDED_MAX_LINES: usize = 400;

/// The fields of `TranscriptKind::ToolCall` the cell reads, flattened.
pub struct ToolCallView<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub status: ToolStatus,
    pub preview: &'a str,
    pub diff: Option<&'a DiffStat>,
    pub duration_ms: Option<u64>,
    /// Output the call has produced while it is still running. `None` when
    /// nothing has arrived yet; the transcript keeps it (capped) until the
    /// call's final item brings the real preview.
    pub streamed: Option<crate::state::transcript::ToolStreamView<'a>>,
}

impl<'a> ToolCallView<'a> {
    /// The view of a `ToolCall` item; `None` for every other kind.
    pub fn of(
        kind: &'a pled_harness_types::TranscriptKind,
        streamed: Option<crate::state::transcript::ToolStreamView<'a>>,
    ) -> Option<Self> {
        let pled_harness_types::TranscriptKind::ToolCall {
            name,
            title,
            status,
            preview,
            diff,
            duration_ms,
            ..
        } = kind
        else {
            return None;
        };
        Some(Self {
            name,
            title,
            status: *status,
            preview,
            diff: diff.as_ref(),
            duration_ms: *duration_ms,
            streamed,
        })
    }
}

/// The card (title, body, frame, status band) + the blank separator every
/// cell ends with (never painted).
pub fn render(
    call: &ToolCallView<'_>,
    width: u16,
    opts: &RenderOptions,
    anim_frame: u64,
    expanded: bool,
) -> Vec<Line<'static>> {
    let width = width as usize;
    let body_w = card_body_width(width);
    let mut body = Vec::new();

    let stripped = strip_ansi(call.preview);
    // A command its own timeout killed says so on a marker line; it is shown
    // as the closing row below, not as raw text in the output.
    let (timed_out, without_marker) = {
        let (hit, rest) = pled_harness_types::bash_marker::split_timed_out(&stripped);
        (hit, hit.then(|| rest.into_owned()))
    };
    let preview = without_marker.unwrap_or(stripped);
    let (timed_out, exit_code) = match call.status {
        ToolStatus::Ok | ToolStatus::Error => (timed_out, parse_exit_code(&preview)),
        ToolStatus::Running | ToolStatus::Backgrounded | ToolStatus::Denied => (false, None),
    };

    if call.status == ToolStatus::Running {
        // While the call runs, `preview` is the streamed raw-args JSON the
        // daemon keeps so the row does not blink empty — never rendered
        // verbatim (a JSON blob is not a preview). The title already carries
        // the parsed argument; expanded, the body spells it out whole the
        // way a finished cell does: `$ <command>` for bash, the arg itself
        // for every other tool.
        if expanded {
            if call.name == "bash" {
                push_command_lines(&mut body, call, body_w, opts);
            } else {
                push_arg_lines(&mut body, call, body_w, opts);
            }
        } else if is_content_tool(call.name) {
            // The arguments of a writing tool *are* the thing being written, and
            // they arrive as the model emits them. Drawing the whole growing
            // value — not the first line of it — is the difference between
            // "a write is running" and "this is what it is writing".
            let content = streaming_content(call);
            if !content.is_empty() {
                stream::push_live_body(&mut body, &strip_ansi(&content), 0, body_w, opts, true);
            }
        }
        // The daemon's own note when the 1 MiB args cap bit — still a row.
        if let Some(marker) = args_truncation_marker(&preview) {
            body.push(Line::from(Span::styled(
                marker.to_string(),
                opts.theme.faint,
            )));
        }
        // Output the call has produced so far, on the rows a finished body
        // uses. It arrives with the same escapes the finished preview has, so
        // it is stripped here too — a live body must never restyle the card.
        if let Some(streamed) = call.streamed {
            let text = strip_ansi(streamed.text);
            stream::push_live_body(&mut body, &text, streamed.dropped, body_w, opts, expanded);
        }
    } else if is_diff_preview(&preview) {
        // A diff preview goes through the card's diff renderer at body width
        // so its bands end exactly at the card's padding.
        let mut diff_opts = opts.clone();
        diff_opts.width = body_w as u16;
        body.extend(render_diff_card(&preview, &diff_opts, expanded));
    } else {
        // The `[exit code N]` line is dropped from the body once the footer
        // row carries the code — and always on failure, matching the old cell.
        let drop_exit = exit_code.is_some() || call.status == ToolStatus::Error;
        let content_lines: Vec<&str> = preview
            .lines()
            .filter(|l| !(drop_exit && is_exit_line(l)))
            .collect();
        if expanded {
            // Expanded spells out the call's input first — the command on the
            // `$` row for bash, the title arg on its own row for every other
            // tool — then every output line wrapped, never cut or folded.
            if call.name == "bash" {
                push_command_lines(&mut body, call, body_w, opts);
            } else {
                push_arg_lines(&mut body, call, body_w, opts);
            }
            if content_lines.iter().any(|l| !l.trim().is_empty()) {
                push_expanded(&mut body, &content_lines, body_w, opts);
            }
        } else if content_lines.iter().any(|l| !l.trim().is_empty()) {
            push_collapsed(&mut body, call.status, &content_lines, body_w, opts);
        }
    }

    // `Exited with code N` closes the body of a call that failed; the title
    // stays clean of it, and a zero says nothing the `✔` does not.
    if timed_out {
        body.push(Line::from(Span::styled(
            t!("tui-toolcell-timed-out"),
            opts.theme.faint,
        )));
    } else if let Some(code) = exit_code.filter(|code| *code != 0) {
        body.push(Line::from(Span::styled(
            t!("tui-toolcell-exited-code", code = code),
            opts.theme.faint,
        )));
    }

    let (title, meta) = title_parts(call, opts, anim_frame);
    let mut out = card(title, meta, body, status_bg(call.status, opts), width, opts);
    out.push(Line::default());
    out
}

/// Outcome → glyph tone: accent while running, green ok, red failed, violet
/// backgrounded, dim when the call was refused.
fn status_tone(status: ToolStatus, opts: &RenderOptions) -> Style {
    match status {
        ToolStatus::Running => opts.theme.accent,
        ToolStatus::Ok => opts.theme.green,
        ToolStatus::Error => opts.theme.red,
        ToolStatus::Denied => opts.theme.dim,
        ToolStatus::Backgrounded => opts.theme.violet,
    }
}

/// The status glyph: the spinner while running, the outcome after.
fn status_glyph(status: ToolStatus, opts: &RenderOptions, anim_frame: u64) -> &'static str {
    match status {
        ToolStatus::Running => opts.glyphs.spinner(anim_frame),
        ToolStatus::Ok => opts.glyphs.tool_ok,
        ToolStatus::Error => opts.glyphs.fail,
        ToolStatus::Denied => opts.glyphs.disabled,
        ToolStatus::Backgrounded => opts.glyphs.running,
    }
}

/// `read` for `read`, `search` for `grep`, `github: search` for an MCP tool —
/// the name the title shows.
fn tool_name(name: &str) -> String {
    rtext::tool_label(name)
        .map(str::to_string)
        .unwrap_or_else(|| capitalize(name))
        .to_lowercase()
}

/// The card's top edge: `✔ bash  <arg>` on the left, the outcome on the
/// right. The card cuts the title from its end, so the argument yields
/// before the name and the glyph.
fn title_parts(
    call: &ToolCallView<'_>,
    opts: &RenderOptions,
    anim_frame: u64,
) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
    let glyph = status_glyph(call.status, opts, anim_frame);
    let mut title = vec![
        Span::styled(format!("{glyph} "), status_tone(call.status, opts)),
        Span::styled(tool_name(call.name), opts.theme.bold),
    ];
    let arg = short_arg(call);
    if !arg.is_empty() {
        title.push(Span::styled(format!("  {arg}"), opts.theme.dim));
    }
    (title, outcome_spans(call, opts))
}

/// The title's "with what": the first line of the argument — the command
/// for `bash`, the path or pattern for every other tool.
fn short_arg(call: &ToolCallView<'_>) -> String {
    let cleaned = display_arg(call);
    cleaned.lines().next().unwrap_or("").trim().to_string()
}

/// The `…[arguments truncated at 1 MiB]` line the daemon appends to the
/// streamed-args preview when the raw-args cap bit — kept visible while the
/// args themselves are never rendered.
fn args_truncation_marker(preview: &str) -> Option<&str> {
    preview
        .lines()
        .map(str::trim)
        .find(|l| l.contains("arguments truncated"))
}

/// `$ <command>` wrapped across as many body rows as it needs — the
/// expanded bash body shows the whole command, highlighted; continuation
/// lines align under the command (the `$ ` prefix is two cells).
fn push_command_lines(
    out: &mut Vec<Line<'static>>,
    call: &ToolCallView<'_>,
    body_w: usize,
    opts: &RenderOptions,
) {
    let cleaned = display_arg(call);
    if cleaned.trim().is_empty() {
        return;
    }
    // A leading `cd <dir> &&` and `NAME=value` words read as context, so the program stands out.
    let parts = crate::bash::split_command(&cleaned);
    let mut code = vec![Span::styled("$ ", opts.theme.dim)];
    if let Some(dir) = &parts.cd {
        code.push(Span::styled(format!("cd {dir} && "), opts.theme.faint));
    }
    for env in &parts.env {
        code.push(Span::styled(
            format!("{}=", env.name),
            opts.theme
                .bash_style(pled_harness_render::BashRole::Variable),
        ));
        code.push(Span::styled(
            format!("{} ", env.value),
            opts.theme.bash_style(pled_harness_render::BashRole::String),
        ));
    }
    code.extend(
        crate::bash::tokenize(parts.command)
            .into_iter()
            .map(|s| Span::styled(s.text.to_string(), opts.theme.bash_style(s.role))),
    );
    out.extend(wrap_line(Line::from(code), body_w.max(1), 2));
}

/// `<arg>` — a non-bash call's full argument, wrapped; the title only ever
/// has room for a truncated summary, so expansion is where the whole arg shows.
fn push_arg_lines(
    out: &mut Vec<Line<'static>>,
    call: &ToolCallView<'_>,
    body_w: usize,
    opts: &RenderOptions,
) {
    let cleaned = display_arg(call);
    for l in cleaned.lines() {
        for wrapped in wrap_text(l, body_w.max(1)) {
            out.push(Line::from(Span::styled(wrapped, opts.theme.fg)));
        }
    }
}

/// One output row, cut to the body width — never wrapped.
fn body_line(text: &str, body_w: usize, opts: &RenderOptions) -> Line<'static> {
    Line::from(output_spans(truncate_to_width(text, body_w, true), opts))
}

/// An output row in fg, a leading `path:line:` (grep's and rg's shape) in
/// cyan so the hits read as locations.
fn output_spans(text: String, opts: &RenderOptions) -> Vec<Span<'static>> {
    match location_prefix(&text) {
        Some(at) => {
            let (loc, rest) = text.split_at(at);
            vec![
                Span::styled(loc.to_string(), opts.theme.cyan),
                Span::styled(rest.to_string(), opts.theme.fg),
            ]
        }
        None => vec![Span::styled(text, opts.theme.fg)],
    }
}

/// Byte length of a `path:123: ` prefix (the space included when present),
/// when the row starts with one: a path without blanks or colons, a line
/// number, a colon.
fn location_prefix(text: &str) -> Option<usize> {
    let (path, rest) = text.split_once(':')?;
    if path.is_empty() || path.contains(char::is_whitespace) {
        return None;
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b':') {
        return None;
    }
    let end = path.len() + 1 + digits + 1;
    Some(if text[end..].starts_with(' ') {
        end + 1
    } else {
        end
    })
}

/// The fold marker: `… N more lines · ctrl+o to expand` — what the cap hides.
fn marker_line(hidden: usize, opts: &RenderOptions) -> Line<'static> {
    Line::from(Span::styled(
        rtext::more_lines(hidden, opts),
        opts.theme.faint,
    ))
}

/// Collapsed caps (§6): ok = first 6 + last 3 around the marker; failure = tail 8.
///
/// Returns the index in `out` of the last *output* row pushed, or `None` when
/// the body was empty — a live body marks that row as still arriving, and a
/// marker row is not one.
fn push_collapsed(
    out: &mut Vec<Line<'static>>,
    status: ToolStatus,
    lines: &[&str],
    body_w: usize,
    opts: &RenderOptions,
) -> Option<usize> {
    let total = lines.len();
    if status == ToolStatus::Error && total > ERROR_TAIL_LINES {
        let hidden = total - ERROR_TAIL_LINES;
        out.push(marker_line(hidden, opts));
        for l in &lines[hidden..] {
            out.push(body_line(l, body_w, opts));
        }
        return last_index(out);
    }
    if status != ToolStatus::Error && total > COLLAPSED_HEAD_LINES + COLLAPSED_TAIL_LINES {
        let hidden = total - COLLAPSED_HEAD_LINES - COLLAPSED_TAIL_LINES;
        for l in &lines[..COLLAPSED_HEAD_LINES] {
            out.push(body_line(l, body_w, opts));
        }
        out.push(marker_line(hidden, opts));
        for l in &lines[total - COLLAPSED_TAIL_LINES..] {
            out.push(body_line(l, body_w, opts));
        }
        return last_index(out);
    }
    let first = out.len();
    for l in lines {
        out.push(body_line(l, body_w, opts));
    }
    if first == out.len() {
        return None;
    }
    Some(out.len() - 1)
}

/// Expanded: the whole output wrapped, still bounded at `EXPANDED_MAX_LINES`.
/// Returns the index of the last output row, as [`push_collapsed`] does — the
/// truncation marker that may follow it is not one.
fn push_expanded(
    out: &mut Vec<Line<'static>>,
    lines: &[&str],
    body_w: usize,
    opts: &RenderOptions,
) -> Option<usize> {
    let mut drawn = 0usize;
    let mut last = None;
    'lines: for l in lines {
        for wrapped in wrap_text(l, body_w.max(1)) {
            out.push(Line::from(output_spans(wrapped, opts)));
            drawn += 1;
            last = Some(out.len() - 1);
            if drawn >= EXPANDED_MAX_LINES {
                out.push(Line::from(Span::styled(
                    t!("tui-toolcell-output-truncated"),
                    opts.theme.faint,
                )));
                break 'lines;
            }
        }
    }
    last
}

/// Index of the last row of `out`, or `None` when there is none.
fn last_index(out: &[Line<'static>]) -> Option<usize> {
    out.len().checked_sub(1)
}

/// The card's meta: `running` (swept) while the call runs, then the diff
/// stat of an edit — its size says more than its few milliseconds — or the
/// duration, `in background` or `denied`. The status glyph is in the title
/// and the exit code in the body's last row.
fn outcome_spans(call: &ToolCallView<'_>, opts: &RenderOptions) -> Vec<Span<'static>> {
    let mut groups: Vec<Vec<Span<'static>>> = Vec::new();
    let mut diffed = false;
    match call.status {
        ToolStatus::Running => {
            // The running cell bypasses the line cache, so the spinner turns
            // on the anim frame alone — and so can the sweep, which is drawn
            // from the same clock. A band crossing the row is what tells the
            // eye it is still moving rather than stuck.
            groups.push(sweep_spans(
                t!("tui-toolcell-running"),
                opts.theme.accent,
                opts,
            ));
        }
        ToolStatus::Ok | ToolStatus::Error => {
            if let Some(diff) = call.diff {
                groups.push(diff_stat_spans(diff, opts));
                diffed = true;
            }
        }
        ToolStatus::Backgrounded => groups.push(vec![Span::styled(
            rtext::in_background().to_string(),
            opts.theme.violet,
        )]),
        ToolStatus::Denied => groups.push(vec![Span::styled(
            t!("tui-toolcell-denied"),
            opts.theme.dim,
        )]),
    }
    if let Some(ms) = call.duration_ms.filter(|_| !diffed) {
        groups.push(vec![Span::styled(
            super::chrome::short_duration(ms),
            opts.theme.faint,
        )]);
    }
    let mut spans = Vec::new();
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(opts.glyphs.dot_sep, opts.theme.faint));
        }
        spans.extend(group);
    }
    spans
}

/// `+A −R` for edit/write calls.
fn diff_stat_spans(diff: &DiffStat, opts: &RenderOptions) -> Vec<Span<'static>> {
    let minus = if opts.glyphs.ascii { "-" } else { "−" };
    vec![
        Span::styled(format!("+{}", diff.added), opts.theme.green),
        Span::raw(" "),
        Span::styled(format!("{minus}{}", diff.removed), opts.theme.red),
    ]
}

/// Whether a preview is a unified diff and goes through the diff renderer.
/// `--- a/` and `--- /dev/null` are the headers `unified_diff` emits; a bare
/// `--- ` prefix alone is not enough (`batch` section headers look alike).
fn is_diff_preview(preview: &str) -> bool {
    preview.starts_with("--- a/")
        || preview.starts_with("--- /dev/null")
        || preview.contains("\n+++ ")
}

/// The `[exit code N]` marker the exec layer appends — the header shows the code.
fn is_exit_line(l: &str) -> bool {
    let t = l.trim();
    t.starts_with("[exit code ") && t.ends_with(']')
}

fn parse_exit_code(preview: &str) -> Option<i32> {
    for line in preview.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[exit code ")
            && let Some(num_str) = rest.strip_suffix(']')
            && let Ok(code) = num_str.trim().parse::<i32>()
        {
            return Some(code);
        }
    }
    if let Some(start) = preview.find("[exit code ") {
        let rest = &preview[start + "[exit code ".len()..];
        if let Some(end) = rest.find(']')
            && let Ok(code) = rest[..end].trim().parse::<i32>()
        {
            return Some(code);
        }
    }
    None
}

/// `read_file` → `Read_file` — fallback for tools without a display label.
/// MCP names are `server__tool`; the `__` reads better as a split.
fn capitalize(name: &str) -> String {
    let mut out = String::new();
    let mut chars = name.chars();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out.replace("__", ": ")
}

/// Remove ANSI escapes before render: CSI (`ESC [ … final`), OSC (`ESC ] …`
/// ended by BEL or ST), charset picks (`ESC ( X`), two-byte `ESC X`.
/// `pub(crate)`: the Background menu's output tail strips spool files with
/// the same table before they reach a detail card.
pub(crate) fn strip_ansi(input: &str) -> String {
    if !input.contains('\u{1b}') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                // CSI: parameter/intermediate bytes until the final byte.
                b'[' => {
                    i += 1;
                    while i < bytes.len() {
                        let b = bytes[i];
                        i += 1;
                        if (0x40..=0x7e).contains(&b) {
                            break;
                        }
                    }
                }
                // OSC: until BEL or ST (`ESC \`).
                b']' => {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                // Charset and other two-part sequences.
                b'(' | b')' | b'*' | b'+' | b'#' => i += 2,
                // `ESC` + single character.
                _ => i += 1,
            }
            continue;
        }
        // Copy one whole char — ESC is ASCII, so `i` only ever lands on a
        // char boundary and the slice is always valid UTF-8.
        let start = i;
        i += utf8_len(bytes[i]);
        out.push_str(&input[start..i]);
    }
    out
}

/// Length of the UTF-8 char starting with byte `b`.
fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else {
        4
    }
}
