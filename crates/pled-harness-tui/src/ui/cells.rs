//! How each transcript item draws: the user band, the assistant's marker,
//! tool calls (via `toolcell`), notices, permissions, questions, `!cmd`
//! results and finished background jobs. `dialog` decides *which* cells draw
//! and caches them; this module decides what one cell looks like.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use pled_harness_i18n::t;
use pled_harness_render::{
    RenderOptions, display_width, render_markdown, truncate_to_width, wrap_text,
};
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{ExplainLevel, RiskLevel, ToastLevel, TranscriptKind};

use crate::state::transcript::{PermExplain, ToolStreamView};

#[path = "cells_copy.rs"]
mod copy;
pub(crate) use copy::{decoration_gap, decoration_width, trailing_decoration_width};

#[cfg(test)]
#[path = "cells_tests.rs"]
mod cells_tests;

/// Width the assistant marker (`● `) and its hanging indent take.
const ASSISTANT_INDENT: usize = 2;

/// Columns the band's bar and its gap take (`▌ `).
pub(crate) const BAND_PREFIX_W: u16 = BAND_INDENT as u16;

/// The user's message as a plaque (`mockMain` rows 2-13): the text wrapped
/// into the band, in the `bold` colour. Under ANSI-16 and mono the band has
/// no background, so the text keeps the bold weight and, with the bar, carries
/// the plaque; on a band the colour alone sets it apart.
/// `attached`: an `Images` row follows and closes the band (`ui::image_rows`),
/// so the bottom row and the gap are its; a message that was only images has
/// no text row.
pub(crate) fn user_band(text: &str, attached: bool, opts: &RenderOptions) -> Vec<Line<'static>> {
    let style = if opts.theme.surface.bg.is_some() {
        opts.theme.bold.remove_modifier(Modifier::BOLD)
    } else {
        opts.theme.bold
    };
    let avail = (opts.width as usize).saturating_sub(BAND_INDENT).max(1);
    let mut out = vec![band_row(Vec::new(), opts)];
    if !(attached && text.is_empty()) {
        out.extend(
            wrap_text(text, avail)
                .into_iter()
                .map(|l| band_row(vec![Span::styled(l, style)], opts)),
        );
    }
    if !attached {
        out.push(band_row(Vec::new(), opts));
        out.push(Line::default());
    }
    out
}

/// Columns the band's `▌ ` takes before its content.
const BAND_INDENT: usize = 2;

/// One row of the band: the `▌` bar in `user_bar` and a one-cell gap, then
/// `content` (a span without a background of its own takes the band's),
/// padded to the full width.
pub(crate) fn band_row(content: Vec<Span<'static>>, opts: &RenderOptions) -> Line<'static> {
    let surface = opts.theme.surface;
    let mut spans = Vec::with_capacity(content.len() + 2);
    spans.push(Span::styled(
        format!("{} ", crate::ui::chrome::band_bar(opts)),
        opts.theme.user_bar.patch(surface),
    ));
    let mut used = BAND_INDENT;
    for mut span in content {
        if span.style.bg.is_none() {
            span.style = span.style.patch(surface);
        }
        used += display_width(&span.content);
        spans.push(span);
    }
    spans.push(Span::styled(
        " ".repeat((opts.width as usize).saturating_sub(used)),
        surface,
    ));
    Line::from(spans)
}

/// The assistant's markdown with its marker: `● ` on the first row, a
/// two-cell hanging indent on the rest, rendered two cells narrower so the
/// indent never pushes a row past the edge. `marked` is false for the tail of
/// a live answer whose stable part already carries the marker.
pub(super) fn assistant_markdown(
    text: &str,
    opts: &RenderOptions,
    marked: bool,
) -> Vec<Line<'static>> {
    let mut inner = opts.clone();
    inner.width = opts.width.saturating_sub(ASSISTANT_INDENT as u16).max(1);
    let marker = format!("{} ", opts.glyphs.main_dot);
    render_markdown(text, &inner)
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let lead = if i == 0 && marked {
                Span::styled(marker.clone(), opts.theme.accent)
            } else {
                Span::raw(" ".repeat(ASSISTANT_INDENT))
            };
            let mut spans = Vec::with_capacity(line.spans.len() + 1);
            spans.push(lead);
            spans.extend(line.spans);
            Line::from(spans)
        })
        .collect()
}

/// The turn's stats under an answer, on the answer's hanging indent.
pub(super) fn assistant_stats_line(stats: String, opts: &RenderOptions) -> Line<'static> {
    Line::from(vec![
        Span::raw(" ".repeat(ASSISTANT_INDENT)),
        Span::styled(stats, opts.theme.faint),
    ])
}

/// A finished background job, drawn in the tool-call idiom: symbol, what ran,
/// then the outcome with its duration and exit code.
pub(super) fn render_background_result(
    result: &crate::state::BackgroundResult,
    width: u16,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    use crate::state::{BackgroundKind, BackgroundOutcome};

    let noun = match result.kind {
        BackgroundKind::Task => t!("tui-cells-bg-task"),
        BackgroundKind::Agent => t!("tui-cells-bg-agent"),
    };
    let dur = pled_harness_types::time::format_duration_ms(result.duration_ms);
    let (mut tail, style) = match result.outcome {
        BackgroundOutcome::Completed => {
            (t!("tui-cells-bg-done", duration = &dur), opts.theme.green)
        }
        BackgroundOutcome::Failed => (t!("tui-cells-bg-failed", duration = &dur), opts.theme.red),
        BackgroundOutcome::Killed => (
            t!("tui-cells-bg-killed", duration = &dur),
            opts.theme.yellow,
        ),
    };
    if let Some(code) = result.exit_code
        && code != 0
    {
        tail.push_str(&format!(" · {}", t!("tui-cells-bg-exit", code = code)));
    }

    // The label is the part that can be arbitrarily long, so it is the part that
    // gets an ellipsis: the outcome must stay readable at any width.
    let sym = opts.glyphs.tool;
    let head = format!("{sym} {noun} ");
    let fixed =
        pled_harness_render::display_width(&head) + pled_harness_render::display_width(&tail) + 1;
    let label = truncate_to_width(&result.label, (width as usize).saturating_sub(fixed), true);

    // The job's outcome tints the row the way a tool call's does; a job
    // stopped on purpose is no failure, so it takes the neutral pending tint.
    let bg = match result.outcome {
        BackgroundOutcome::Completed => opts.theme.tool_success_bg,
        BackgroundOutcome::Failed => opts.theme.tool_error_bg,
        BackgroundOutcome::Killed => opts.theme.tool_pending_bg,
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(head, opts.theme.cyan),
        Span::styled(label, opts.theme.dim),
        Span::raw(" "),
        Span::styled(tail, style),
    ])];
    crate::ui::toolcell::paint_block(&mut lines, bg, width as usize);
    lines
}

/// Rows a folded reasoning block shows before its `… +N lines` row.
const REASONING_FOLD: usize = 6;

/// A reasoning block under `ui.show_thinking` (`mockThink`, right half): the
/// thinking line as its head — `stats` is its span, set once the next item
/// started (`Transcript::seal_reasoning`) — then the text dim italic, indented
/// 2, folded to [`REASONING_FOLD`] rows unless `expanded` (ctrl+o, a click).
/// While the block is live the activity line below already reads
/// `✻ Thinking…`, so the head waits for `complete` instead of stacking a
/// second one on top.
fn reasoning_block(
    text: &str,
    complete: bool,
    stats: Option<&str>,
    opts: &RenderOptions,
    expanded: bool,
) -> Vec<Line<'static>> {
    use crate::state::activity::{thinking_meta, thinking_still};
    let width = opts.width as usize;
    let mut out = Vec::new();
    if complete {
        let tokens = u64::from(pled_harness_types::message::estimate_tokens(text));
        let meta = thinking_meta(stats, tokens, &opts.glyphs);
        out.push(crate::ui::anim::thinking_line(
            thinking_still(&opts.glyphs),
            opts,
            &meta,
            width,
        ));
    }
    let indent = || Span::raw(" ".repeat(REASONING_INDENT));
    if !text.trim().is_empty() {
        let style = opts.theme.dim.add_modifier(Modifier::ITALIC);
        let mut rows = wrap_text(
            text.trim_end(),
            width.saturating_sub(REASONING_INDENT).max(1),
        );
        let hidden = rows.len().saturating_sub(REASONING_FOLD);
        if !expanded && hidden > 0 {
            rows.truncate(REASONING_FOLD);
        }
        out.extend(
            rows.into_iter()
                .map(|row| Line::from(vec![indent(), Span::styled(row, style)])),
        );
        if !expanded && hidden > 0 {
            let fold = format!(
                "{} {}{}{}",
                opts.glyphs.ellipsis,
                t!("tui-cells-reasoning-more", count = hidden),
                opts.glyphs.dot_sep,
                opts.expand_hint
            );
            out.push(Line::from(vec![
                indent(),
                Span::styled(
                    truncate_to_width(&fold, width.saturating_sub(REASONING_INDENT), true),
                    opts.theme.faint,
                ),
            ]));
        }
    }
    // A live block with nothing revealed yet draws nothing, not a blank row.
    if !out.is_empty() {
        out.push(Line::default());
    }
    out
}

/// The reasoning text's left indent (`mockThink`: two columns under the star).
pub(crate) const REASONING_INDENT: usize = 2;

/// `expanded` shows a tool call's whole output, wrapped, instead of its first
/// few lines cut to the width. `perm_explain` rides along for permission
/// cells — the `e`-key answer is cell state, not part of the wire item.
/// `streamed` carries the output a tool call has produced while it is still
/// running; only a `Running` tool call reads it.
pub(super) fn render_item_inner(
    kind: &TranscriptKind,
    perm_explain: Option<&PermExplain>,
    stats: Option<String>,
    streamed: Option<ToolStreamView<'_>>,
    opts: &RenderOptions,
    anim_frame: u64,
    expanded: bool,
) -> Vec<Line<'static>> {
    // The width comes from the options rather than beside them: `RenderOptions`
    // carries it, and a second copy is a second answer to "how wide is this".
    let width = opts.width;
    match kind {
        TranscriptKind::User { text } => user_band(text, false, opts),
        // Chips only: pictures need the transcript's image cache (`dialog`).
        TranscriptKind::Images { images } => {
            crate::ui::image_rows::render_images(images, width, opts, None)
        }
        TranscriptKind::Assistant { text, complete } => {
            if text.is_empty() && !complete {
                return vec![
                    Line::from(vec![
                        Span::styled(format!("{} ", opts.glyphs.main_dot), opts.theme.accent),
                        Span::styled(opts.glyphs.ellipsis, opts.theme.faint),
                    ]),
                    Line::default(),
                ];
            }
            let mut lines = assistant_markdown(text, opts, true);
            if let Some(stats) = stats {
                lines.push(assistant_stats_line(stats, opts));
            }
            lines.push(Line::default());
            lines
        }
        // `ui.show_thinking` off: the live thinking line is all there is.
        TranscriptKind::Reasoning { .. } if !opts.thinking => Vec::new(),
        TranscriptKind::Reasoning { text, complete } => {
            reasoning_block(text, *complete, stats.as_deref(), opts, expanded)
        }
        TranscriptKind::ToolCall {
            call_id: _,
            name,
            title,
            intent: _,
            status,
            preview,
            diff,
            duration_ms,
            task: _,
        } => crate::ui::toolcell::render(
            &crate::ui::toolcell::ToolCallView {
                name,
                title,
                status: *status,
                preview,
                diff: diff.as_ref(),
                duration_ms: *duration_ms,
                streamed,
            },
            width,
            opts,
            anim_frame,
            expanded,
        ),
        TranscriptKind::Notice { level, text } => {
            let style = match level {
                ToastLevel::Error => return crate::ui::notice::render_error(text, width, opts),
                ToastLevel::Warn => return crate::ui::notice::render_warning(text, width, opts),
                ToastLevel::Success => opts.theme.green,
                ToastLevel::Info => opts.theme.faint,
            };
            let mut out: Vec<Line<'static>> = wrap_text(text, (width as usize).max(1))
                .into_iter()
                .map(|l| Line::from(Span::styled(l, style)))
                .collect();
            out.push(Line::default());
            out
        }
        TranscriptKind::Permission(req) => {
            // The static classifier's risk rides the header as a chip; the
            // title yields width first so the chip can never be cut off.
            let head = format!("{} {} ", opts.glyphs.chevrons, t!("tui-cells-permission"));
            let chip = req.risk.map(|r| {
                (
                    t!("tui-cells-risk", level = risk_label(r)),
                    risk_style(r, opts),
                )
            });
            let chip_w = chip
                .as_ref()
                .map(|(t, _)| display_width(t) + display_width(opts.glyphs.dot_sep) + 2)
                .unwrap_or(0);
            let title_w = (width as usize)
                .saturating_sub(display_width(&head) + chip_w)
                .max(1);
            let mut head_spans = vec![
                Span::styled(head, opts.theme.accent),
                Span::styled(
                    truncate_to_width(&req.title, title_w, true),
                    opts.theme.bold,
                ),
            ];
            if let Some((text, style)) = chip {
                head_spans.push(Span::styled(
                    format!(" {} ", opts.glyphs.dot_sep),
                    opts.theme.faint,
                ));
                head_spans.push(Span::styled(text, style));
            }
            let mut lines = vec![Line::from(head_spans)];
            if !req.detail.is_empty() {
                for dl in req.detail.lines().take(4) {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "    {}",
                            truncate_to_width(dl, (width as usize).saturating_sub(4), true)
                        ),
                        opts.theme.dim,
                    )));
                }
            }
            match perm_explain {
                // `e` pressed — the aux answer is still in flight.
                Some(PermExplain::Requested) => lines.push(Line::from(Span::styled(
                    format!("    {}", t!("tui-cells-explain-requested")),
                    opts.theme.faint,
                ))),
                // The aux model's answer landed — display-only, the verdict
                // keys below stay live while it is read.
                Some(PermExplain::Done { text, level }) => {
                    lines.extend(render_explain_lines(text, *level, width, opts));
                }
                None => {}
            }
            lines.push(Line::from(Span::styled(
                t!("tui-cells-permission-keys"),
                opts.theme.cyan,
            )));
            lines.push(Line::default());
            lines
        }
        TranscriptKind::Question { question, answer } => {
            let mut lines = vec![Line::from(vec![
                Span::styled(format!("{} ", opts.glyphs.chevrons), opts.theme.accent),
                Span::styled(question.header.clone(), opts.theme.selected_bg),
            ])];
            for line in pled_harness_render::wrap_text(&question.question, width as usize) {
                lines.push(Line::from(Span::styled(line, opts.theme.bold)));
            }

            match answer {
                // Unanswered: the picker below is showing the options and the
                // keys, so repeating them here would put the same card on screen
                // twice.
                None => lines.push(Line::from(Span::styled(
                    t!("tui-cells-question-waiting"),
                    opts.theme.faint,
                ))),
                Some(a) if a.cancelled => {
                    lines.push(Line::from(Span::styled(
                        t!("tui-cells-question-dismissed"),
                        opts.theme.faint,
                    )));
                }
                Some(a) => {
                    for (i, option) in question.options.iter().enumerate() {
                        let chosen = a.selected.contains(&i);
                        let marker = if chosen { opts.glyphs.ok } else { " " };
                        let mut label = format!("{}. {}", i + 1, option.label);
                        if option.recommended {
                            label.push_str(&format!(" {}", t!("tui-cells-question-recommended")));
                        }
                        lines.push(Line::from(vec![
                            Span::styled(format!("{marker} "), opts.theme.green),
                            Span::styled(
                                truncate_to_width(&label, (width as usize).saturating_sub(3), true),
                                if chosen {
                                    opts.theme.bold
                                } else {
                                    opts.theme.dim
                                },
                            ),
                        ]));
                        // The chosen option keeps its description on record —
                        // the picker's "what this means" is part of the answer.
                        if chosen && !option.description.is_empty() {
                            for dl in wrap_text(
                                &option.description,
                                (width as usize).saturating_sub(4).max(1),
                            ) {
                                lines.push(Line::from(Span::styled(
                                    format!("    {dl}"),
                                    opts.theme.dim,
                                )));
                            }
                        }
                    }
                    if let Some(text) = a.free_text.as_ref().filter(|t| !t.trim().is_empty()) {
                        for (j, tl) in wrap_text(text, (width as usize).saturating_sub(2).max(1))
                            .into_iter()
                            .enumerate()
                        {
                            let prefix = if j == 0 { "> " } else { "  " };
                            lines.push(Line::from(Span::styled(
                                format!("{prefix}{tl}"),
                                opts.theme.faint,
                            )));
                        }
                    }
                }
            }
            lines.push(Line::default());
            lines
        }
        TranscriptKind::BashCommand {
            command,
            output,
            exit_code,
            truncated,
        } => bash_command(
            BashResult {
                command,
                output,
                exit_code: *exit_code,
                truncated: *truncated,
            },
            opts,
            anim_frame,
            expanded,
        ),
        TranscriptKind::AgentMessage {
            subagent: _,
            subagent_name,
            direction,
            text,
            reply,
        } => crate::ui::agent_message::render(
            &crate::ui::agent_message::AgentMessageView {
                subagent_name,
                direction: *direction,
                text,
                reply: reply.as_ref(),
            },
            opts,
            expanded,
        ),
    }
}

/// The fields of a `!cmd` result the cell reads.
struct BashResult<'a> {
    command: &'a str,
    output: &'a str,
    exit_code: Option<i32>,
    truncated: bool,
}

/// The user's own `!cmd` drawn as a bash tool call: the same badge, the same
/// fold with its `ctrl+o` expansion, the command cut to the header and spelled
/// out whole when expanded — and a capped output says so.
fn bash_command(
    run: BashResult<'_>,
    opts: &RenderOptions,
    anim_frame: u64,
    expanded: bool,
) -> Vec<Line<'static>> {
    // A tool title is `<name> <arg>`; the cell strips the name back off.
    let title = format!("bash {}", run.command);
    let mut preview = run.output.to_string();
    if run.truncated {
        if !preview.is_empty() && !preview.ends_with('\n') {
            preview.push('\n');
        }
        preview.push_str(&format!(
            "{} {}",
            opts.glyphs.ellipsis,
            t!("tui-cells-output-truncated")
        ));
    }
    if let Some(code) = run.exit_code {
        preview.push_str(&format!("\n[exit code {code}]"));
    }
    let status = match run.exit_code {
        Some(code) if code != 0 => ToolStatus::Error,
        Some(_) | None => ToolStatus::Ok,
    };
    crate::ui::toolcell::render(
        &crate::ui::toolcell::ToolCallView {
            name: "bash",
            title: &title,
            status,
            preview: &preview,
            diff: None,
            duration_ms: None,
            streamed: None,
        },
        opts.width,
        opts,
        anim_frame,
        expanded,
    )
}

/// The `e`-key answer under a pending permission: `explain · <level>:` in
/// the rating's colour, then the aux model's text dim-wrapped beneath it.
/// `level: None` is the daemon's honest-failure path — the label drops the
/// rating word and the text says what went wrong. Capped at a few lines: the
/// daemon already caps the answer at ~2k chars, but a narrow pane must not
/// let it push the verdict hints off the bottom of the cell.
fn render_explain_lines(
    text: &str,
    level: Option<ExplainLevel>,
    width: u16,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    /// The most wrapped lines a permission explanation may occupy.
    const EXPLAIN_MAX_LINES: usize = 8;
    let indent = "    ";
    let mut label = vec![Span::styled(
        format!("{indent}{}", t!("tui-cells-explain-label")),
        opts.theme.faint,
    )];
    if let Some(lv) = level {
        label.push(Span::styled(
            opts.glyphs.dot_sep.to_string(),
            opts.theme.faint,
        ));
        label.push(Span::styled(
            explain_level_label(lv),
            explain_level_style(lv, opts),
        ));
    }
    label.push(Span::styled(": ".to_string(), opts.theme.faint));
    let label_w: usize = label.iter().map(|s| display_width(&s.content)).sum();
    let text_w = (width as usize).saturating_sub(label_w).max(1);
    let wrapped = wrap_text(text, text_w);

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut first = label;
    if let Some(head) = wrapped.first() {
        first.push(Span::styled(head.clone(), opts.theme.dim));
    }
    out.push(Line::from(first));
    for wl in wrapped.iter().skip(1).take(EXPLAIN_MAX_LINES - 1) {
        out.push(Line::from(Span::styled(
            format!("{indent}{wl}"),
            opts.theme.dim,
        )));
    }
    let hidden = wrapped.len().saturating_sub(EXPLAIN_MAX_LINES);
    if hidden > 0 {
        out.push(Line::from(Span::styled(
            format!(
                "{indent}{} {}",
                opts.glyphs.ellipsis,
                t!("tui-cells-explain-more", count = hidden)
            ),
            opts.theme.faint,
        )));
    }
    out
}

fn explain_level_label(level: ExplainLevel) -> String {
    match level {
        ExplainLevel::None => t!("tui-cells-explain-none"),
        ExplainLevel::Low => t!("tui-cells-explain-low"),
        ExplainLevel::Medium => t!("tui-cells-explain-medium"),
        ExplainLevel::High => t!("tui-cells-explain-high"),
        ExplainLevel::Catastrophic => t!("tui-cells-explain-catastrophic"),
    }
}

/// Colour for the aux model's danger rating: `none` stays quiet, `low` is
/// fine, `medium` asks attention, `high` is red, `catastrophic` shouts.
fn explain_level_style(level: ExplainLevel, opts: &RenderOptions) -> ratatui::style::Style {
    match level {
        ExplainLevel::None => opts.theme.faint,
        ExplainLevel::Low => opts.theme.green,
        ExplainLevel::Medium => opts.theme.yellow,
        ExplainLevel::High => opts.theme.red,
        ExplainLevel::Catastrophic => opts.theme.red.add_modifier(ratatui::style::Modifier::BOLD),
    }
}

/// The `risk: <word>` chip on a permission header — the static classifier's
/// vocabulary (`pled-harness-risk`), kept lowercase like the explain rating.
fn risk_label(risk: RiskLevel) -> String {
    match risk {
        RiskLevel::Safe => t!("tui-cells-risk-safe"),
        RiskLevel::Low => t!("tui-cells-risk-low"),
        RiskLevel::Confirm => t!("tui-cells-risk-confirm"),
        RiskLevel::Catastrophic => t!("tui-cells-risk-catastrophic"),
    }
}

/// Same colour ladder as [`explain_level_style`], mapped onto the static
/// risk classes: `safe` is quiet, `low` fine, `confirm` needs a look, and
/// `catastrophic` shouts.
fn risk_style(risk: RiskLevel, opts: &RenderOptions) -> ratatui::style::Style {
    match risk {
        RiskLevel::Safe => opts.theme.faint,
        RiskLevel::Low => opts.theme.green,
        RiskLevel::Confirm => opts.theme.yellow,
        RiskLevel::Catastrophic => opts.theme.red.add_modifier(ratatui::style::Modifier::BOLD),
    }
}
