//! Rail zones: BACKGROUND (`mockMain` rows 13-14) with the SCHEDULE rows it
//! shares, and SESSION (rows 16-20) — the session's totals as key/value
//! rows, keys faint and padded, values dim.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use pled_harness_app::state::stats::session_cost_label;
use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::state::TaskStatus;
use pled_harness_types::time::now_ms;

use crate::state::AppState;
use crate::ui::chrome::short_duration;
use crate::ui::footer_status::{compact_tokens, session_span};
use crate::ui::rail::{head, head_spans, split_row};

/// Width the SESSION keys are padded to.
const KEY_W: usize = 8;

/// The SESSION block's rows: `(key, value)`.
/// `sep` is the glyph table's `dot_sep`.
fn session_rows(state: &AppState, sep: &str) -> Vec<(String, String)> {
    let usage = &state.rail.usage;
    let mut rows = vec![(
        t!("tui-rail-session-tokens"),
        t!(
            "tui-rail-session-tokens-val",
            in_tok = compact_tokens(usage.input),
            sep = sep,
            out_tok = compact_tokens(usage.output)
        ),
    )];
    if let Some(cost) = session_cost_label(usage.cost_usd, usage.unpriced_requests, 2) {
        // Idle keep-warm pings count towards usage, not turns.
        let cost = match usage.warm_pings {
            0 => cost,
            warm => t!(
                "tui-rail-session-cost-warm",
                cost = cost,
                sep = sep,
                count = warm
            ),
        };
        rows.push((t!("tui-rail-session-cost"), cost));
    }
    rows.push((
        t!("tui-rail-session-time"),
        session_span(usage.last_activity_ms.saturating_sub(usage.started_at_ms)),
    ));
    if let Some(meta) = state.meta.as_ref() {
        let mut model = crate::ui::chrome::session_model_tag(meta);
        if state.has_effort_control() {
            model.push_str(&format!("{sep}{}", meta.effort));
        }
        rows.push((t!("tui-rail-session-model"), model));
    }
    rows
}

/// Rows the SESSION block takes: its head and its rows, none before the
/// session has used anything.
pub(crate) fn session_lines(state: &AppState) -> u16 {
    let usage = &state.rail.usage;
    if usage.turns == 0 && usage.input == 0 && usage.unpriced_requests == 0 {
        return 0;
    }
    1 + session_rows(state, state.render_context.glyphs.dot_sep).len() as u16
}

pub fn draw_session(frame: &mut Frame, area: Rect, state: &AppState, opts: &RenderOptions) {
    if area.height == 0 {
        return;
    }
    let mut lines = vec![head(&t!("tui-rail-session"), "", area.width, opts)];
    for (mut key, value) in session_rows(state, opts.glyphs.dot_sep) {
        let key_width = display_width(&key);
        // A long translated key can abut '$', but not a word like "unpriced".
        let padding = KEY_W
            .saturating_sub(key_width)
            .max(usize::from(value.starts_with(char::is_alphanumeric)));
        key.extend(std::iter::repeat_n(' ', padding));
        let value_w = (area.width as usize).saturating_sub(key_width + padding);
        lines.push(Line::from(vec![
            Span::styled(key, opts.theme.faint),
            Span::styled(truncate_to_width(&value, value_w, true), opts.theme.dim),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn draw_background(frame: &mut Frame, area: Rect, state: &AppState, opts: &RenderOptions) {
    if area.height == 0 {
        return;
    }
    let mut lines = Vec::new();
    let running = state.rail.running_task_count();
    let failed_unacked = state.rail.failed_unacked_count();

    // The running glyph breathes in its own hue: violet means "in progress"
    // everywhere in the rail, so the pulse dims it instead of borrowing green
    // (which already means "done").
    let lit = state.pulse_lit(std::time::Instant::now());

    // The counter only speaks when there is something to watch: what still
    // runs, and the failures nobody has looked at yet.
    let mut right = Vec::new();
    if running > 0 {
        right.push(Span::styled(running.to_string(), opts.theme.faint));
    }
    if failed_unacked > 0 {
        if !right.is_empty() {
            right.push(Span::raw(" "));
        }
        right.push(Span::styled(
            format!("{failed_unacked} {}", opts.glyphs.fail),
            opts.theme.bold.patch(opts.theme.red),
        ));
    }

    let tasks: Vec<_> = state.rail.background_tasks().collect();
    // With nothing running, the zone belongs to the schedule rows alone and the
    // BACKGROUND header would name an empty list.
    if !tasks.is_empty() {
        lines.push(head_spans(
            &t!("tui-rail-background"),
            right,
            area.width,
            opts,
        ));
    }

    let now = now_ms();
    let fit = background_fit(
        area.height as usize,
        tasks.len(),
        state.rail.schedule_row_count(),
    );
    for t in tasks.iter().take(fit.tasks_shown) {
        lines.push(render_task_line(t, area.width, opts, now, lit));
    }
    if fit.tasks_more {
        let more = tasks.len() - fit.tasks_shown;
        lines.push(Line::from(Span::styled(
            format!("  {}", t!("tui-rail-and-more", count = more)),
            opts.theme.faint,
        )));
    }

    // The schedule rows share this zone: a cron job or a monitor is background
    // work the reader watches the same way, and giving it its own zone would cost
    // a rail block that most sessions never use.
    if let Some(shown) = fit.schedule_shown {
        lines.extend(schedule_lines(state, area.width, opts, now, shown));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

/// What the background zone fits: how many task rows (and whether an
/// `and N more` line follows them), then how many SCHEDULE rows under the
/// SCHEDULE header (`None`: no SCHEDULE block).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackgroundFit {
    pub(crate) tasks_shown: usize,
    pub(crate) tasks_more: bool,
    pub(crate) schedule_shown: Option<usize>,
}

pub(crate) fn background_fit(height: usize, tasks: usize, schedule_rows: usize) -> BackgroundFit {
    let header = usize::from(tasks > 0);
    let rem = height.saturating_sub(1);
    let (tasks_shown, tasks_more) = if tasks <= rem {
        (tasks, false)
    } else if rem > 1 {
        (rem - 1, true)
    } else {
        (0, false)
    };
    let used = header + tasks_shown + usize::from(tasks_more);
    let left = height.saturating_sub(used);
    // The header row, then every row when they fit; otherwise one row gives
    // way to an `and N more` line (the task list's rule). Reserving that line
    // unconditionally hid the last job of a zone sized exactly for its rows.
    let schedule_shown = (left > 1 && schedule_rows > 0).then(|| {
        if schedule_rows < left {
            schedule_rows
        } else {
            left - 2
        }
    });
    BackgroundFit {
        tasks_shown,
        tasks_more,
        schedule_shown,
    }
}

/// `SCHEDULE` header plus one row per enabled job and live monitor, newest last.
fn schedule_lines(
    state: &AppState,
    width: u16,
    opts: &RenderOptions,
    now: u64,
    shown: usize,
) -> Vec<Line<'static>> {
    let mut out = vec![head(&t!("tui-rail-schedule"), "", width, opts)];
    let mut rows = Vec::new();

    for job in state.rail.cron_jobs.iter().filter(|j| j.enabled) {
        let due = job
            .next_run_ms
            .and_then(|at| next_run_label(at, now, &chrono::Local))
            .unwrap_or_else(|| t!("tui-rail-schedule-paused"));
        rows.push((opts.glyphs.running, opts.theme.cyan, job.name.clone(), due));
    }
    for monitor in state.rail.monitors.iter().filter(|m| m.status.is_live()) {
        rows.push((
            opts.glyphs.running,
            opts.theme.violet,
            monitor.label.clone(),
            t!("tui-rail-schedule-watching"),
        ));
    }

    for (sym, style, label, tail) in rows.iter().take(shown) {
        out.push(split_row(
            vec![
                Span::styled(format!("{sym} "), *style),
                Span::styled(label.clone(), opts.theme.dim),
            ],
            vec![Span::styled(tail.clone(), opts.theme.faint)],
            width,
            opts,
        ));
    }
    if rows.len() > shown {
        let more = rows.len() - shown;
        out.push(Line::from(Span::styled(
            format!("  {}", t!("tui-rail-and-more", count = more)),
            opts.theme.faint,
        )));
    }
    out
}

/// The next run as an absolute local time: `at 14:05` today, `Fri 09:00`
/// within six days, `Oct 17` further out. A countdown (`in 4m59s`) would go stale
/// on an idle screen unless a timer redrew it; a wall-clock time never does.
pub(crate) fn next_run_label<Tz: chrono::TimeZone>(
    at_ms: u64,
    now_ms: u64,
    tz: &Tz,
) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let local = |ms: u64| tz.timestamp_millis_opt(i64::try_from(ms).ok()?).single();
    let (at, now) = (local(at_ms)?, local(now_ms)?);
    let days = (at.date_naive() - now.date_naive()).num_days();
    if days == 0 {
        return Some(t!(
            "tui-rail-schedule-at-time",
            time = at.format("%H:%M").to_string()
        ));
    }
    let fmt = match days {
        -6..=6 => "%a %H:%M",
        _ => "%b %-d",
    };
    Some(at.format(fmt).to_string())
}

/// Cells of the percent bar in a task row.
const TASK_BAR_CELLS: usize = 5;
/// The narrowest row that still has room for the bar next to a label.
const TASK_BAR_MIN_WIDTH: u16 = 34;

/// The state of a running task row: `▰▰▰▱▱ 45%` when a percent is known and the
/// row has the room, else the short label (`45%`, `214/380`, a measured
/// `≈ 42 MB/s`), else how long it has run. Nothing here moves.
pub(crate) fn running_tail(
    task: &pled_harness_types::TaskInfo,
    duration: String,
    width: u16,
    glyphs: &pled_harness_render::Glyphs,
) -> String {
    let Some(progress) = task.progress.as_ref() else {
        return duration;
    };
    let Some(label) = progress.short_label() else {
        return duration;
    };
    match progress.percent_known() {
        Some(percent) if width >= TASK_BAR_MIN_WIDTH => {
            let bar = glyphs.progress_bar(percent.round() as u8, TASK_BAR_CELLS);
            format!("{bar} {label}")
        }
        Some(_) | None => label,
    }
}

/// `✓ cargo check -p tui ... ok`: the outcome's glyph, the label dim, the
/// state flush right — progress or the time while it runs, `ok` in green
/// once done, the error count in red on a failure.
fn render_task_line(
    task: &pled_harness_types::TaskInfo,
    width: u16,
    opts: &RenderOptions,
    now: u64,
    lit: bool,
) -> Line<'static> {
    let dur = short_duration(task.duration_ms(now));
    let (sym, sym_style) = match task.status {
        TaskStatus::Running => (
            opts.glyphs.running,
            crate::ui::anim::pulse(&opts.theme, opts.theme.violet, lit),
        ),
        TaskStatus::Completed => (opts.glyphs.ok, opts.theme.green),
        TaskStatus::Failed | TaskStatus::Killed => (opts.glyphs.fail, opts.theme.red),
    };

    let (tail, tail_style) = match task.status {
        TaskStatus::Running => (
            running_tail(task, dur, width, &opts.glyphs),
            opts.theme.faint,
        ),
        TaskStatus::Completed => (t!("tui-rail-task-ok"), opts.theme.green),
        TaskStatus::Failed => (
            if task.errors > 0 {
                t!("tui-rail-task-err", count = task.errors)
            } else {
                t!("tui-rail-task-failed")
            },
            opts.theme.red,
        ),
        TaskStatus::Killed => (t!("tui-rail-task-killed"), opts.theme.faint),
    };

    split_row(
        vec![
            Span::styled(format!("{sym} "), sym_style),
            Span::styled(task.label.clone(), opts.theme.dim),
        ],
        vec![Span::styled(tail, tail_style)],
        width,
        opts,
    )
}

#[cfg(test)]
#[path = "rail_session_tests.rs"]
mod rail_session_tests;
