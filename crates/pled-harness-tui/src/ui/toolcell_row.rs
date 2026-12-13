//! The pieces of an exploration group's card (`ui::toolgroup`): its title,
//! drawn the way a tool card's title is, and one compact body row per member
//! call — the label and argument a tool title shows, plus a short outcome.

use ratatui::text::{Line, Span};

use pled_harness_i18n::t;
use pled_harness_render::text as rtext;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::transcript::ToolStatus;

use super::{ToolCallView, capitalize, card_body_width, short_arg, strip_ansi, title_parts};
use crate::ui::anim::sweep_spans;

#[cfg(test)]
thread_local! {
    /// How many call outcomes this thread has counted out of a preview: the
    /// group memo test asserts a finished call is counted once, not per frame.
    pub(crate) static OUTCOMES_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `✔ explore  2 reads · 1 search` — a tool title whose name is the group
/// and whose argument is the tally, `running` swept on the right while any
/// member still runs. Returns the title and the meta for `card`.
pub(crate) fn group_title(
    tally: &str,
    running: bool,
    opts: &RenderOptions,
    anim_frame: u64,
) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
    let name = t!("tui-toolcell-explore");
    let title = format!("{name} {tally}");
    let view = ToolCallView {
        name: &name,
        title: &title,
        status: if running {
            ToolStatus::Running
        } else {
            ToolStatus::Ok
        },
        preview: "",
        diff: None,
        duration_ms: None,
        streamed: None,
    };
    title_parts(&view, opts, anim_frame)
}

/// `Read src/main.rs → 120 lines` — one member of a group, a body row of
/// its card: the label and argument its own title would show, then how it
/// came out.
/// The argument is the elastic part; a running call carries the swept
/// `running` in place of the outcome.
pub(crate) fn compact_row(
    call: &ToolCallView<'_>,
    width: usize,
    opts: &RenderOptions,
) -> Line<'static> {
    let body_w = card_body_width(width);
    let label = rtext::tool_label(call.name)
        .map(str::to_string)
        .unwrap_or_else(|| capitalize(call.name));
    let tail = if call.status == ToolStatus::Running {
        sweep_spans(t!("tui-toolcell-running"), opts.theme.accent, opts)
    } else {
        // A lone search hit can be a whole source line: it gets a third of
        // the row, so the argument keeps the rest.
        let outcome = truncate_to_width(&outcome(call), (body_w / 3).max(1), true);
        vec![Span::styled(
            format!("{} {outcome}", opts.glyphs.arrow_right),
            opts.theme.dim,
        )]
    };
    let tail_w: usize = tail.iter().map(|s| display_width(&s.content)).sum();

    let mut spans = Vec::new();
    let label = truncate_to_width(&label, body_w, true);
    let mut used = display_width(&label);
    spans.push(Span::styled(label, opts.theme.cyan));
    let arg = short_arg(call);
    // One cell before the arg and one before the outcome.
    let arg_room = body_w.saturating_sub(used + 2 + tail_w);
    if !arg.is_empty() && arg_room > 0 {
        let shown = truncate_to_width(&arg, arg_room, true);
        used += 1 + display_width(&shown);
        spans.push(Span::raw(" "));
        spans.push(Span::styled(shown, opts.theme.fg));
    }
    if used + 1 + tail_w <= body_w {
        spans.push(Span::raw(" "));
        spans.extend(tail);
    }
    Line::from(spans)
}

/// `… 5 more calls` — the members a long group keeps off screen, above the
/// newest ones it shows.
pub(crate) fn more_row(hidden: usize, opts: &RenderOptions) -> Line<'static> {
    Line::from(Span::styled(
        format!(
            "{} {}",
            opts.glyphs.ellipsis,
            t!("tui-toolcell-more-calls", count = hidden)
        ),
        opts.theme.faint,
    ))
}

/// `120 lines`, `4 matches`, `no hits` — what the call's preview holds,
/// counted in the tool's own unit. The tool's footnotes (`— …`) and the
/// preview cap's marker are not results; a capped preview counts as `N+`.
/// A lone row of a search is shown as itself: it is either the one result
/// or the tool saying it found nothing.
fn outcome(call: &ToolCallView<'_>) -> String {
    #[cfg(test)]
    OUTCOMES_COUNTED.with(|n| n.set(n.get() + 1));
    // Escapes stripped as the full cell strips them: a lone row is shown
    // verbatim, and colour codes would print as text.
    let preview = strip_ansi(call.preview);
    let capped = preview.contains(" characters truncated ...]");
    let rows: Vec<&str> = preview
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty() && !l.starts_with("— ") && !l.ends_with("characters truncated ...]")
        })
        .collect();
    if let [only] = rows.as_slice()
        && call.name != "read"
        && !capped
    {
        return (*only).to_string();
    }
    let n = rows.len();
    let plus = if capped { "+" } else { "" };
    match call.name {
        "read" => t!("tui-toolcell-outcome-lines", count = n, plus = plus),
        "grep" => t!("tui-toolcell-outcome-matches", count = n, plus = plus),
        "glob" => t!("tui-toolcell-outcome-files", count = n, plus = plus),
        "ls" => t!("tui-toolcell-outcome-entries", count = n, plus = plus),
        _ => t!("tui-toolcell-outcome-rows", count = n, plus = plus),
    }
}
