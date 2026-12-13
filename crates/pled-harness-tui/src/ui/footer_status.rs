//! Footer row 1 — the session's status line, plain text on the terminal's
//! own background (`mockMain` row 37):
//!
//! ```text
//! opus-5.5 ◒ high  │  dev  │  ctx ▰▰▰▰▱▱▱▱▱▱ 42% of 1M  │  $0.84        14m · 182k tok
//! ```
//!
//! Segments are joined by a faint `  │  `; the right side (session time and
//! input tokens) is flush right and faint. A VIM mode, ZDR and a plugin
//! status are segments of the same plain kind. With no session attached
//! nothing is known, and the row says so rather than showing defaults (B10).
//! Narrow widths drop, in order: the right side, the plugin status, the cost,
//! the branch, the context — then cut the model name. The effort is left out
//! for a model the catalog says has no reasoning control.

use ratatui::text::{Line, Span};

use pled_harness_app::state::stats::session_cost_label;
use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::SessionMeta;
use pled_harness_types::model::Effort;

use crate::state::AppState;

/// What the row shows while no session is attached.
pub fn no_session() -> String {
    pled_harness_i18n::t!("tui-status-no-session")
}

/// Cells of the context gauge.
const GAUGE_CELLS: u64 = 10;

/// One left-side segment and how early it gives way: higher drops first;
/// `0` never drops. `model` marks the segment whose first span, the model
/// name, is cut once nothing else is left to drop.
struct Segment {
    spans: Vec<Span<'static>>,
    drop_rank: u8,
    model: bool,
}

impl Segment {
    fn new(spans: Vec<Span<'static>>, drop_rank: u8) -> Self {
        Self {
            spans,
            drop_rank,
            model: false,
        }
    }
}

pub(super) fn render(width: usize, state: &AppState, opts: &RenderOptions) -> Line<'static> {
    let Some(meta) = state.meta.as_ref() else {
        return Line::from(Span::styled(
            truncate_to_width(&no_session(), width, true),
            opts.theme.faint,
        ));
    };
    let mut segments = left_segments(meta, state, opts);
    let mut right = right_spans(state, opts);
    loop {
        let left = join(&segments, opts);
        let right_w = spans_width(&right);
        let need = spans_width(&left) + if right_w > 0 { right_w + 1 } else { 0 };
        if need <= width {
            return justify(left, right, width);
        }
        if !right.is_empty() {
            right.clear();
            continue;
        }
        let Some(rank) = segments
            .iter()
            .map(|s| s.drop_rank)
            .max()
            .filter(|r| *r > 0)
        else {
            break;
        };
        if let Some(at) = segments.iter().rposition(|s| s.drop_rank == rank) {
            segments.remove(at);
        }
    }
    // Nothing optional left: the model name yields, the effort after it stays.
    let total = spans_width(&join(&segments, opts));
    if let Some(name) = segments
        .iter_mut()
        .find(|s| s.model)
        .and_then(|s| s.spans.first_mut())
    {
        let budget = width.saturating_sub(total - display_width(&name.content));
        name.content = truncate_to_width(&name.content, budget, true).into();
    }
    let left = join(&segments, opts);
    Line::from(pled_harness_render::truncate_spans(
        &left,
        width,
        opts.glyphs.ellipsis,
    ))
}

fn left_segments(meta: &SessionMeta, state: &AppState, opts: &RenderOptions) -> Vec<Segment> {
    let theme = &opts.theme;
    let mut out = Vec::new();
    if state.config.ui.vim {
        let (label, tone) = match state.vim.mode {
            crate::state::vim::VimMode::Normal => ("NOR", theme.cyan),
            crate::state::vim::VimMode::Insert => ("INS", theme.green),
            crate::state::vim::VimMode::Visual => ("VIS", theme.yellow),
        };
        out.push(Segment::new(
            vec![Span::styled(label, theme.bold.patch(tone))],
            0,
        ));
    }
    let mut model = vec![Span::styled(
        crate::ui::chrome::session_model_tag(meta),
        theme.bold,
    )];
    // A model without reasoning control has no effort to show or change.
    if state.has_effort_control() {
        let glyph = effort_glyph(meta.effort, opts);
        let text = if glyph.is_empty() {
            format!(" {}", meta.effort)
        } else {
            format!(" {glyph} {}", meta.effort)
        };
        model.push(Span::styled(text, theme.accent));
    }
    out.push(Segment {
        spans: model,
        drop_rank: 0,
        model: true,
    });
    if state.zdr_active() {
        out.push(Segment::new(vec![Span::styled("zdr", theme.green)], 0));
    }
    if let Some(branch) = meta.git_branch.as_deref().filter(|b| !b.is_empty()) {
        out.push(Segment::new(
            vec![branch_span(branch, meta.git_dirty, opts)],
            2,
        ));
    }
    if let Some(ctx) = context_spans(state, opts) {
        out.push(Segment::new(ctx, 1));
    }
    let usage = &state.rail.usage;
    if let Some(cost) = session_cost_label(usage.cost_usd, usage.unpriced_requests, 2) {
        out.push(Segment::new(vec![Span::styled(cost, theme.fg)], 3));
    }
    if let Some((_, status)) = &state.plugin_status {
        out.push(Segment::new(
            vec![Span::styled(status.clone(), theme.dim)],
            4,
        ));
    }
    out
}

/// The effort as a dial: `◔` low … `◉` max. Nothing under `ascii_only`.
pub(crate) fn effort_glyph(effort: Effort, opts: &RenderOptions) -> &'static str {
    if opts.glyphs.ascii {
        return "";
    }
    match effort {
        Effort::Low => "◔",
        Effort::Medium => "◑",
        Effort::High => "◒",
        Effort::XHigh => "◕",
        Effort::Max => "◉",
    }
}

/// The branch, and its mark once the worktree's state is known: `dev ✓` in
/// green on a clean tree, `dev ±` in yellow on a dirty one. `dirty` is `None`
/// while nobody has asked git, and then no mark is drawn — a guessed `✓`
/// would read as "clean".
pub(super) fn branch_span(
    branch: &str,
    dirty: Option<bool>,
    opts: &RenderOptions,
) -> Span<'static> {
    match dirty {
        None => Span::styled(branch.to_string(), opts.theme.green),
        Some(false) => Span::styled(format!("{branch} {}", opts.glyphs.ok), opts.theme.green),
        Some(true) => {
            let mark = if opts.glyphs.ascii { "*" } else { "±" };
            Span::styled(format!("{branch} {mark}"), opts.theme.yellow)
        }
    }
}

/// `ctx ▰▰▰▰▱▱▱▱▱▱ 42% of 1M`, when the window is known.
fn context_spans(state: &AppState, opts: &RenderOptions) -> Option<Vec<Span<'static>>> {
    let usage = &state.rail.usage;
    let window = u64::from(usage.context_window?);
    if window == 0 {
        return None;
    }
    let pct = (u64::from(usage.context_tokens) * 100 / window).min(100);
    let filled = (pct * GAUGE_CELLS / 100) as usize;
    let empty = GAUGE_CELLS as usize - filled;
    Some(vec![
        Span::styled(format!("{} ", t!("tui-status-context")), opts.theme.dim),
        Span::styled(opts.glyphs.bar_full.repeat(filled), opts.theme.cyan),
        Span::styled(opts.glyphs.bar_empty.repeat(empty), opts.theme.faint),
        Span::styled(
            format!(
                " {}",
                t!(
                    "tui-status-context-of",
                    percent = pct,
                    window = compact_tokens(window)
                )
            ),
            opts.theme.dim,
        ),
    ])
}

/// `14m · 182k tok` — how long the session has run and the input it read.
/// Both come from the usage totals, so the row only changes when they do.
fn right_spans(state: &AppState, opts: &RenderOptions) -> Vec<Span<'static>> {
    let usage = &state.rail.usage;
    if usage.turns == 0 && usage.input == 0 {
        return Vec::new();
    }
    let span = session_span(usage.last_activity_ms.saturating_sub(usage.started_at_ms));
    vec![Span::styled(
        format!(
            "{span}{}{} {}",
            opts.glyphs.dot_sep,
            compact_tokens(usage.input),
            t!("tui-status-tokens")
        ),
        opts.theme.faint,
    )]
}

/// A session's age at a glance: `42s`, `14m`, `2h05m`.
pub(crate) fn session_span(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        _ => format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60),
    }
}

/// `842`, `9.1k`, `9k`, `182k`, `1M`, `1.2M` — a count read at a glance.
pub(crate) fn compact_tokens(n: u64) -> String {
    let short = |v: f64, unit: &str| {
        let s = format!("{v:.1}");
        format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
    };
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => short(n as f64 / 1_000.0, "k"),
        10_000..1_000_000 => format!("{}k", n / 1_000),
        _ => short(n as f64 / 1_000_000.0, "M"),
    }
}

/// The segments joined by the faint `  │  `.
fn join(segments: &[Segment], opts: &RenderOptions) -> Vec<Span<'static>> {
    let sep = format!("  {}  ", opts.glyphs.vline);
    let mut out = Vec::new();
    for (i, seg) in segments.iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(sep.clone(), opts.theme.faint));
        }
        out.extend(seg.spans.iter().cloned());
    }
    out
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| display_width(&s.content)).sum()
}

fn justify(mut left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let pad = width.saturating_sub(spans_width(&left) + spans_width(&right));
    if !right.is_empty() {
        left.push(Span::raw(" ".repeat(pad)));
        left.extend(right);
    }
    Line::from(left)
}
