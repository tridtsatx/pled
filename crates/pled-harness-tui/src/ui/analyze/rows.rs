//! The rows the `/analyze` page draws.
//!
//! Every line is built to fit the width it is given and then clipped with
//! [`truncate_spans`], so a long tool name or a six-digit token count can
//! never wrap a row into two ragged halves. Nothing here reads a global: the
//! page is a pure function of the report plus the render options.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use pled_harness_i18n::t;
use pled_harness_render::RenderOptions;
use pled_harness_types::metrics::HistogramSnapshot;
use pled_harness_types::time::{format_duration_ms, format_tokens};
use pled_harness_types::{
    AnalyzeReport, ContextQualityReport, REQUEST_RECORD_CAP, TOOL_NAME_CAP, TokenCategory,
};

/// Label column, so the five category bars start at the same cell.
const LABEL_W: usize = 14;
/// Bar column, in glyph cells.
const BAR_CELLS: usize = 10;
/// Right-aligned token column.
const VALUE_W: usize = 9;
/// Right-aligned share column, `nnn%` at its widest.
/// Tool rows shown before the rest is left to the scrollback. A session with
/// 64 tool names is pathological; showing all of them would bury every other
/// section under a wall of names.
const MAX_TOOL_ROWS: usize = 20;

/// The whole page, in order.
pub(crate) fn build(
    report: &AnalyzeReport,
    width: usize,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    spend(report, width, opts, &mut lines);
    lines.push(blank());
    tools(report, width, opts, &mut lines);
    lines.push(blank());
    latency(report, width, opts, &mut lines);
    lines.push(blank());
    quality(report, width, opts, &mut lines);
    lines.push(blank());
    coverage(report, width, opts, &mut lines);
    // The width invariant is enforced here rather than in each section: a
    // header, a blank row and whatever the next section adds are all clipped by
    // the same pass, so "no row is wider than the page" cannot be broken by the
    // next person to push a row without `fit`.
    lines
        .into_iter()
        .map(|line| fit(line.spans, width, opts))
        .collect()
}

fn spend(report: &AnalyzeReport, width: usize, opts: &RenderOptions, out: &mut Vec<Line<'static>>) {
    out.push(section(&t!("tui-analyze-spend-title"), opts));
    // The caveat rides with the numbers, not in a footnote: four of these five
    // rows are chars/4, and a reader who misses the label reads them as
    // measured.
    out.push(fit(
        vec![Span::styled(
            t!("tui-analyze-spend-caveat"),
            opts.theme.faint,
        )],
        width,
        opts,
    ));
    out.push(fit(
        vec![
            Span::styled(
                format!("{}  ", t!("tui-analyze-provider-reported")),
                opts.theme.dim,
            ),
            Span::raw(t!(
                "tui-analyze-provider-counts",
                input = format_tokens(report.reported_input),
                output = format_tokens(report.reported_output),
                cache = format_tokens(report.cache_read),
            )),
        ],
        width,
        opts,
    ));
    out.push(blank());

    if report.requests_seen() == 0 {
        out.push(fit(
            vec![Span::styled(t!("tui-analyze-no-requests"), opts.theme.dim)],
            width,
            opts,
        ));
        return;
    }

    let total = report.categories.total();
    for (category, tokens) in report.categories.rows() {
        let share = share_of(tokens, total);
        out.push(fit(
            vec![
                Span::styled(pad(&category_label(category), LABEL_W), opts.theme.dim),
                Span::styled(bar(share, opts), bar_style(category, opts)),
                // A space between the count and its share: right-aligned next
                // to each other they read as one number, and `550.1` followed by
                // `83.9%` is not a number anyone can read.
                Span::raw(format!("{:>VALUE_W$} ", format_tokens(tokens))),
                Span::styled(
                    // One decimal: the share of a 30k-token request is not
                    // known to thirteen places, and printing it that way
                    // buries the number that is.
                    format!("{share:.1}%"),
                    opts.theme.faint.patch(if share >= 50.0 {
                        opts.theme.yellow
                    } else {
                        Style::default()
                    }),
                ),
            ],
            width,
            opts,
        ));
    }
    out.push(fit(
        vec![
            Span::styled(pad(&t!("tui-analyze-total"), LABEL_W), opts.theme.bold),
            Span::raw(format_tokens(total)),
            Span::styled(
                format!(
                    " {}",
                    t!("tui-analyze-over-requests", count = report.requests_seen())
                ),
                opts.theme.faint,
            ),
        ],
        width,
        opts,
    ));
}

fn category_label(category: TokenCategory) -> String {
    match category {
        TokenCategory::Instructions => t!("tui-analyze-cat-instructions"),
        TokenCategory::ToolDefs => t!("tui-analyze-cat-tool-defs"),
        TokenCategory::History => t!("tui-analyze-cat-history"),
        TokenCategory::ToolResults => t!("tui-analyze-cat-tool-results"),
        TokenCategory::Reply => t!("tui-analyze-cat-reply"),
    }
}

fn tools(report: &AnalyzeReport, width: usize, opts: &RenderOptions, out: &mut Vec<Line<'static>>) {
    out.push(section(&t!("tui-analyze-tools-title"), opts));
    if report.tools.is_empty() {
        out.push(fit(
            vec![Span::styled(t!("tui-analyze-no-tools"), opts.theme.dim)],
            width,
            opts,
        ));
        return;
    }
    // The tool name is the part a user cannot guess, so it gets the room and
    // the number right-aligns.
    let name_w = width.saturating_sub(VALUE_W + 12).max(6);
    for (index, tool) in report.tools.iter().take(MAX_TOOL_ROWS).enumerate() {
        let heavy = index == 0;
        out.push(fit(
            vec![
                Span::styled(
                    format!("  {}", pad(&tool.tool, name_w)),
                    if heavy {
                        opts.theme.bold
                    } else {
                        Style::default()
                    },
                ),
                Span::styled(
                    format!("{:>VALUE_W$}", format_tokens(tool.result_tokens)),
                    if heavy {
                        opts.theme.yellow
                    } else {
                        Style::default()
                    },
                ),
                Span::styled(
                    format!(" {}", t!("tui-analyze-tool-calls", count = tool.calls)),
                    opts.theme.faint,
                ),
            ],
            width,
            opts,
        ));
    }
    let hidden = report.tools.len().saturating_sub(MAX_TOOL_ROWS);
    if hidden > 0 {
        out.push(fit(
            vec![Span::styled(
                format!("  {}", t!("tui-analyze-more-tools", count = hidden)),
                opts.theme.faint,
            )],
            width,
            opts,
        ));
    }
    out.push(fit(
        vec![Span::styled(
            format!(
                "  {}",
                t!(
                    "tui-analyze-tools-total",
                    tokens = format_tokens(report.tool_result_tokens),
                    count = report.tools.len()
                )
            ),
            opts.theme.faint,
        )],
        width,
        opts,
    ));
}

fn latency(
    report: &AnalyzeReport,
    width: usize,
    opts: &RenderOptions,
    out: &mut Vec<Line<'static>>,
) {
    out.push(section(&t!("tui-analyze-latency-title"), opts));
    out.push(fit(
        vec![Span::styled(
            t!("tui-analyze-latency-note"),
            opts.theme.faint,
        )],
        width,
        opts,
    ));
    if report.total_latency.count == 0 {
        out.push(fit(
            vec![Span::styled(t!("tui-analyze-no-latency"), opts.theme.dim)],
            width,
            opts,
        ));
        return;
    }
    let ttft_label = format!("  {}", t!("tui-analyze-latency-ttft"));
    let total_w = pled_harness_render::display_width(&ttft_label)
        .saturating_sub(2)
        .max(10);
    let total_label = format!("  {}", pad(&t!("tui-analyze-latency-total"), total_w));
    out.push(fit(histogram(&ttft_label, &report.ttft, opts), width, opts));
    out.push(fit(
        histogram(&total_label, &report.total_latency, opts),
        width,
        opts,
    ));
}

fn histogram(label: &str, snap: &HistogramSnapshot, opts: &RenderOptions) -> Vec<Span<'static>> {
    vec![
        Span::styled(label.to_string(), opts.theme.dim),
        Span::raw(format!(" n={} ", snap.count)),
        Span::raw(format!("p50 {} · ", ms(snap.quantile_micros(0.50)))),
        Span::raw(format!("p90 {} · ", ms(snap.quantile_micros(0.90)))),
        Span::raw(format!("p99 {}", ms(snap.quantile_micros(0.99)))),
    ]
}

fn quality(
    report: &AnalyzeReport,
    width: usize,
    opts: &RenderOptions,
    out: &mut Vec<Line<'static>>,
) {
    out.push(section(&t!("tui-analyze-quality-title"), opts));
    let ContextQualityReport {
        checkpoints,
        passed,
        ignored,
        wrong,
        lost_to_compaction,
        score,
    } = report.quality;
    if checkpoints == 0 {
        out.push(fit(
            vec![Span::styled(
                t!("tui-analyze-no-checkpoints"),
                opts.theme.dim,
            )],
            width,
            opts,
        ));
        return;
    }
    out.push(fit(
        vec![
            Span::raw(format!(
                "{} · ",
                t!("tui-analyze-checkpoints", count = checkpoints)
            )),
            Span::styled(
                t!("tui-analyze-passed", count = passed),
                opts.theme.green.patch(opts.theme.bold),
            ),
            Span::raw(format!(
                " · {} · ",
                t!(
                    "tui-analyze-ignored-wrong",
                    ignored = ignored,
                    wrong = wrong
                )
            )),
            // Counted on its own, never folded into "wrong": a word compaction
            // removed is not something the model can fail.
            Span::styled(
                t!("tui-analyze-lost-compaction", count = lost_to_compaction),
                opts.theme.dim,
            ),
        ],
        width,
        opts,
    ));
    if report.quality.is_unscored() {
        out.push(fit(
            vec![Span::styled(t!("tui-analyze-unscored"), opts.theme.faint)],
            width,
            opts,
        ));
        return;
    }
    // Points, not a percentage: the score is `passed − 2·ignored − wrong`, so
    // it is negative for a session where the model kept talking and stopped
    // holding on. Printing that as a percentage would clamp every bad run to
    // zero and make them all look identical.
    let points = score.round() as i64;
    out.push(fit(
        vec![
            Span::raw(format!("{} ", t!("tui-analyze-score-label"))),
            Span::styled(
                format!("{points:+}"),
                opts.theme.bold.patch(score_style(score, opts)),
            ),
            Span::styled(
                format!(
                    "  {}",
                    t!(
                        "tui-analyze-score-detail",
                        passed = passed,
                        asked = report.quality.scored_checkpoints()
                    )
                ),
                opts.theme.faint,
            ),
        ],
        width,
        opts,
    ));
}

fn coverage(
    report: &AnalyzeReport,
    width: usize,
    opts: &RenderOptions,
    out: &mut Vec<Line<'static>>,
) {
    out.push(section(&t!("tui-analyze-coverage-title"), opts));
    let detailed = report.requests_detailed();
    if report.dropped_requests > 0 {
        // Visible on purpose. A per-request tail that looked like a whole
        // session would be a number the page cannot defend.
        out.push(fit(
            vec![
                Span::raw(t!(
                    "tui-analyze-coverage-detailed",
                    detailed = detailed,
                    seen = report.requests_seen()
                )),
                Span::styled(
                    format!(
                        " · {}",
                        t!(
                            "tui-analyze-coverage-dropped",
                            dropped = report.dropped_requests,
                            cap = REQUEST_RECORD_CAP
                        )
                    ),
                    opts.theme.yellow,
                ),
            ],
            width,
            opts,
        ));
        out.push(fit(
            vec![Span::styled(
                format!("  {}", t!("tui-analyze-coverage-totals")),
                opts.theme.faint,
            )],
            width,
            opts,
        ));
    } else {
        out.push(fit(
            vec![Span::styled(
                t!("tui-analyze-coverage-all", count = detailed),
                opts.theme.faint,
            )],
            width,
            opts,
        ));
    }
    if report.folded_tools > 0 {
        out.push(fit(
            vec![Span::styled(
                t!(
                    "tui-analyze-coverage-folded",
                    count = report.folded_tools,
                    cap = TOOL_NAME_CAP
                ),
                opts.theme.faint,
            )],
            width,
            opts,
        ));
    }
}

fn share_of(tokens: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        (tokens as f64 / total as f64) * 100.0
    }
}

fn bar(share: f64, opts: &RenderOptions) -> String {
    let filled = (((share / 100.0) * BAR_CELLS as f64).round() as usize).min(BAR_CELLS);
    let mut bar = opts.glyphs.bar_full.repeat(filled);
    bar.push_str(&opts.glyphs.bar_empty.repeat(BAR_CELLS - filled));
    bar
}

fn bar_style(category: TokenCategory, opts: &RenderOptions) -> Style {
    match category {
        TokenCategory::Instructions => opts.theme.accent,
        TokenCategory::ToolDefs => opts.theme.cyan,
        TokenCategory::History => opts.theme.violet,
        // The row this page was written for: the flood, in the warning colour.
        TokenCategory::ToolResults => opts.theme.yellow,
        TokenCategory::Reply => opts.theme.dim,
    }
}

/// Colour by the points: green at zero or better, yellow for a single wrong
/// word, red beyond that. A ratio could not do this — a run that answered
/// every checkpoint and a run that ignored half of them both sat in the middle
/// of the same scale.
fn score_style(points: f64, opts: &RenderOptions) -> Style {
    if points >= 0.0 {
        opts.theme.green
    } else if points >= -1.0 {
        opts.theme.yellow
    } else {
        opts.theme.red
    }
}

fn ms(micros: u64) -> String {
    format_duration_ms(micros / 1_000)
}

fn pad(text: &str, width: usize) -> String {
    let len = pled_harness_render::display_width(text);
    if len >= width {
        return text.to_string();
    }
    format!("{text}{}", " ".repeat(width - len))
}

fn section(title: &str, opts: &RenderOptions) -> Line<'static> {
    Line::from(Span::styled(
        title.to_string(),
        opts.theme.bold.patch(opts.theme.accent),
    ))
}

fn blank() -> Line<'static> {
    Line::default()
}

/// Clip to `width` rather than wrap: a wrapped row breaks the bar column and
/// reads as two rows of data.
fn fit(spans: Vec<Span<'static>>, width: usize, opts: &RenderOptions) -> Line<'static> {
    Line::from(pled_harness_render::truncate_spans(
        &spans,
        width,
        opts.glyphs.ellipsis,
    ))
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod rows_tests;
