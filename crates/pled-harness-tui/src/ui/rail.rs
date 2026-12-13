//! The rail (`mockMain` columns 88-119): PLAN, AGENTS, BACKGROUND and
//! SESSION, each under a dim bold head with a faint counter flush right.
//! Where the session runs (project, branch, id) is the transcript header's.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::AgentId;
use pled_harness_types::state::PlanStatus;

use crate::layout::{RailDemand, RailLayout, compute_rail};
use crate::state::{AppState, Focus, Overlay};

#[path = "rail_agents.rs"]
mod agents;

enum AgentSelection {
    Index(usize),
    Id(AgentId),
}

#[derive(Clone, Copy)]
pub(crate) struct PreparedRail {
    pub(crate) layout: RailLayout,
    pub(crate) select_mode: bool,
    pub(crate) selected_main: bool,
    pub(crate) selected_subagent: Option<usize>,
    pub(crate) agents_scroll: usize,
}

pub(crate) fn resolve(state: &AppState, area: Rect) -> Option<PreparedRail> {
    resolve_from(state, area, state.rail.agents_scroll)
}

pub(crate) fn resolve_from(
    state: &AppState,
    area: Rect,
    stored_scroll: usize,
) -> Option<PreparedRail> {
    if area.width == 0 || area.height == 0 {
        return None;
    }

    let plan_lines = if state.rail.plan.is_empty() {
        0
    } else {
        let count = state.rail.plan.counted().count() as u16;
        let bar_lines = state
            .rail
            .plan
            .active()
            .map_or(0, |active| u16::from(active.progress.is_some()));
        1 + count + bar_lines
    };

    let bg_tasks_count = state.rail.background_tasks().count() as u16;
    let schedule_count = state.rail.schedule_row_count();
    let schedule_lines = if schedule_count > 0 {
        1 + (schedule_count as u16).min(4)
    } else {
        0
    };
    let bg_lines = if bg_tasks_count > 0 {
        1 + bg_tasks_count.min(4) + schedule_lines
    } else {
        schedule_lines
    };

    let selection = match &state.focus {
        Focus::SelectAgent { index } => Some(AgentSelection::Index(*index)),
        Focus::Overlay(Overlay::RailOverlay { selected }) => {
            Some(AgentSelection::Id(selected.clone()))
        }
        Focus::Normal | Focus::Panel { .. } | Focus::Overlay(_) => None,
    };
    let select_mode = selection.is_some();
    let subagent_count = state
        .rail
        .agents
        .iter()
        .filter(|agent| !agent.id.is_main())
        .count();
    let agent_lines = if subagent_count > 0 {
        1 + 2 * subagent_count.min(u16::MAX as usize / 2) as u16
    } else {
        0
    };
    // Picking an agent wants the rows; the totals wait until it is done.
    let session_lines = if select_mode {
        0
    } else {
        crate::ui::rail_session::session_lines(state)
    };
    let layout = compute_rail(
        area,
        RailDemand {
            plan_lines,
            agent_lines,
            background_lines: bg_lines,
            session_lines,
            agent_select_mode: select_mode,
        },
    );
    let (selected_main, selected_subagent) = match &selection {
        Some(selection) => selected_positions(
            &crate::nav::selectable_agents(state),
            selection,
            subagent_count,
        ),
        None => (false, None),
    };
    let mut agents_scroll = stored_scroll;
    if let Some(selected_idx) = selected_subagent
        && layout.agents.height >= 4
    {
        let remaining = (layout.agents.height as usize).saturating_sub(2);
        let selected_height = 3.min(remaining);
        if selected_idx < agents_scroll {
            agents_scroll = selected_idx;
        } else if selected_idx + selected_height > agents_scroll + remaining {
            agents_scroll = selected_idx + selected_height - remaining;
        }
    }

    Some(PreparedRail {
        layout,
        select_mode,
        selected_main,
        selected_subagent,
        agents_scroll,
    })
}

/// The subagent rows `prepared` draws, as indices among the subagents in rail
/// order — the same walk `draw_agents` makes, without drawing. Nothing when
/// the rail is hidden or the zone only counts the agents.
pub(crate) fn drawn_agents(
    state: &AppState,
    prepared: Option<&PreparedRail>,
) -> std::ops::Range<usize> {
    let Some(prepared) = prepared else {
        return 0..0;
    };
    let height = usize::from(prepared.layout.agents.height);
    let count = state
        .rail
        .agents
        .iter()
        .filter(|agent| !agent.id.is_main())
        .count();
    if prepared.select_mode {
        if height < 4 {
            return 0..0;
        }
        // The head and the main agent's row come first.
        let room = height - 2;
        if let Some(selected) = prepared.selected_subagent {
            // From the scroll down: the selected row takes three lines, the rest one.
            let start = prepared.agents_scroll.min(count);
            let mut lines = 0;
            let mut end = start;
            while end < count && lines < room {
                lines += if end == selected { 3 } else { 1 };
                end += 1;
            }
            return start..end;
        }
        return agents::fit(room, count);
    }
    if height < 2 {
        return 0..0;
    }
    agents::fit(height - 1, count)
}

pub(crate) fn persist(state: &mut AppState, prepared: &PreparedRail) {
    if prepared.selected_subagent.is_some() && prepared.layout.agents.height >= 4 {
        state.rail.agents_scroll = prepared.agents_scroll;
    }
}

pub(crate) fn draw(
    frame: &mut Frame,
    prepared: &PreparedRail,
    state: &AppState,
    opts: &RenderOptions,
) {
    let layout = prepared.layout;
    draw_plan(frame, layout.plan, state, opts, prepared.select_mode);
    if layout.agents.height > 0 {
        agents::draw(frame, layout.agents, state, opts, prepared);
    }
    if layout.background.height > 0 {
        crate::ui::rail_session::draw_background(frame, layout.background, state, opts);
    }
    if layout.session.height > 0 {
        crate::ui::rail_session::draw_session(frame, layout.session, state, opts);
    }
}

/// A zone's head: `TITLE` dim bold, `right` faint flush right.
pub(crate) fn head(title: &str, right: &str, width: u16, opts: &RenderOptions) -> Line<'static> {
    head_spans(
        title,
        vec![Span::styled(right.to_string(), opts.theme.faint)],
        width,
        opts,
    )
}

/// [`head`] with the right side's spans given.
pub(crate) fn head_spans(
    title: &str,
    right: Vec<Span<'static>>,
    width: u16,
    opts: &RenderOptions,
) -> Line<'static> {
    let right_w: usize = right.iter().map(|s| display_width(&s.content)).sum();
    let pad = (width as usize).saturating_sub(display_width(title) + right_w);
    let mut spans = vec![crate::ui::chrome::section(title, opts)];
    if right_w > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(right);
    }
    Line::from(spans)
}

/// `left` with `right` flush against the zone's right edge; `left` is cut
/// first so `right` stays whole.
pub(crate) fn split_row(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    width: u16,
    opts: &RenderOptions,
) -> Line<'static> {
    let width = width as usize;
    let right_w: usize = right.iter().map(|s| display_width(&s.content)).sum();
    let room = width.saturating_sub(right_w + usize::from(right_w > 0));
    let mut spans = pled_harness_render::truncate_spans(&left, room, opts.glyphs.ellipsis);
    let used: usize = spans.iter().map(|s| display_width(&s.content)).sum();
    if right_w > 0 {
        spans.push(Span::raw(" ".repeat(width.saturating_sub(used + right_w))));
        spans.extend(right);
    }
    Line::from(spans)
}

/// `PLAN  2/5`, then `✓` done (dim), `◐` in progress (fg), `○` to come (dim).
fn draw_plan(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    opts: &RenderOptions,
    select_mode: bool,
) {
    if area.height == 0 {
        return;
    }
    let plan = &state.rail.plan;
    let mut counter = format!("{}/{}", plan.done(), plan.total());
    if select_mode {
        // Folded to its head while an agent is being picked.
        counter.push(' ');
        counter.push_str(opts.glyphs.pointer);
    }
    let mut lines = vec![head(&t!("tui-rail-plan"), &counter, area.width, opts)];

    if !select_mode {
        for item in plan.counted() {
            if lines.len() >= area.height as usize {
                break;
            }
            let (mark, mark_style, text_style) = match item.status {
                PlanStatus::Done => (opts.glyphs.ok, opts.theme.green, opts.theme.dim),
                PlanStatus::Active => (opts.glyphs.plan_active, opts.theme.accent, opts.theme.fg),
                PlanStatus::Pending => (opts.glyphs.plan_pending, opts.theme.faint, opts.theme.dim),
                PlanStatus::Cancelled => continue,
            };
            let avail = (area.width as usize).saturating_sub(display_width(mark) + 1);
            lines.push(Line::from(vec![
                Span::styled(format!("{mark} "), mark_style),
                Span::styled(truncate_to_width(&item.content, avail, true), text_style),
            ]));

            if item.status == PlanStatus::Active
                && let Some(progress) = item.progress
                && lines.len() < area.height as usize
            {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {}", opts.glyphs.progress_bar(progress, 8)),
                        opts.theme.accent,
                    ),
                    Span::styled(format!(" {progress}%"), opts.theme.faint),
                ]));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn selected_positions(
    agents: &[AgentId],
    selection: &AgentSelection,
    subagent_count: usize,
) -> (bool, Option<usize>) {
    match selection {
        AgentSelection::Index(index) => (
            *index == 0,
            index.checked_sub(1).filter(|index| *index < subagent_count),
        ),
        AgentSelection::Id(selected) => {
            let Some(index) = agents.iter().position(|agent| agent == selected) else {
                return (false, None);
            };
            (
                selected.is_main(),
                index.checked_sub(1).filter(|index| *index < subagent_count),
            )
        }
    }
}

#[cfg(test)]
#[path = "rail_tests.rs"]
mod rail_tests;
