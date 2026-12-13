//! The rail's AGENTS zone (`mockMain` rows 7-11): the head with the number
//! of subagents, then each one as its glyph (a braille spinner while it
//! works) and name with the elapsed time flush right, and a faint second line
//! of model and activity. Too many for two lines each, they take one; too
//! many for that, the last row says how many more. Picking an agent
//! (`Focus::SelectAgent`, the rail overlay) lists the main agent first and
//! opens the selected one into a three-line card.

use std::ops::Range;
use std::time::Instant;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use pled_harness_i18n::t;
use pled_harness_render::{RenderOptions, truncate_to_width};
use pled_harness_types::AgentInfo;
use pled_harness_types::state::AgentStatus;
use pled_harness_types::time::{format_tokens, now_ms};

use super::{PreparedRail, head, split_row};
use crate::state::AppState;
use crate::ui::chrome::{model_tag, short_duration};
use crate::ui::overlays::selected_row;

/// Which of `count` agents fit in `room` rows, one row each at the least:
/// all of them, or as many as leave a row for the `and N more` line.
pub(super) fn fit(room: usize, count: usize) -> Range<usize> {
    if count <= room {
        0..count
    } else {
        0..room.saturating_sub(1)
    }
}

/// Glyph and style of an agent's mark. A live agent spins (the spinner
/// turns with the frame clock the caller passes), one blocked on the
/// orchestrator asks in the attention tone, a finished one keeps its outcome.
pub(super) fn agent_dot(
    agent: &AgentInfo,
    lit: bool,
    frame: u64,
    opts: &RenderOptions,
) -> (&'static str, Style) {
    match agent.status {
        AgentStatus::Failed => (opts.glyphs.fail, opts.theme.red),
        AgentStatus::Finished => (opts.glyphs.ok, opts.theme.green),
        AgentStatus::Stopped => (opts.glyphs.agent_dot, opts.theme.dim),
        AgentStatus::WaitingParent => (
            "?",
            crate::ui::anim::pulse(&opts.theme, opts.theme.yellow, lit),
        ),
        AgentStatus::Idle
        | AgentStatus::Thinking
        | AgentStatus::RunningTool
        | AgentStatus::WaitingApproval => (opts.glyphs.spinner(frame), opts.theme.accent),
    }
}

pub(super) fn draw(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    opts: &RenderOptions,
    prepared: &PreparedRail,
) {
    let subagents: Vec<&AgentInfo> = state
        .rail
        .agents
        .iter()
        .filter(|a| !a.id.is_main())
        .collect();
    // Too short to list them (the picker needs its head, main and a card).
    let lines = if area.height == 1 || (prepared.select_mode && area.height < 4) {
        let text = format!(
            "{} {}",
            t!("tui-rail-agents-compact", count = subagents.len()),
            opts.glyphs.arrow_down
        );
        vec![Line::from(Span::styled(text, opts.theme.dim))]
    } else if prepared.select_mode {
        select_lines(area, state, opts, prepared, &subagents)
    } else {
        list_lines(area, state, opts, &subagents)
    };
    frame.render_widget(Paragraph::new(lines), area);
}

/// The ordinary zone: head, then the subagents.
fn list_lines(
    area: Rect,
    state: &AppState,
    opts: &RenderOptions,
    subagents: &[&AgentInfo],
) -> Vec<Line<'static>> {
    let mut lines = vec![head(
        &t!("tui-rail-agents"),
        &subagents.len().to_string(),
        area.width,
        opts,
    )];
    let room = (area.height as usize).saturating_sub(1);
    let shown = fit(room, subagents.len());
    let two_lines = subagents.len() * 2 <= room;
    let lit = state.pulse_lit(Instant::now());
    let now = now_ms();
    for agent in &subagents[shown.clone()] {
        let elapsed = agent.duration_ms(now);
        // The 1 s tick advances the elapsed time when the fast tick sleeps,
        // so a working agent's spinner never stops while it is drawn.
        let spin = state.anim_frame.wrapping_add(elapsed / 1000);
        let (dot, dot_style) = agent_dot(agent, lit, spin, opts);
        lines.push(split_row(
            vec![
                Span::styled(format!("{dot} "), dot_style),
                Span::styled(agent.name.clone(), opts.theme.fg),
            ],
            vec![Span::styled(short_duration(elapsed), opts.theme.faint)],
            area.width,
            opts,
        ));
        if two_lines {
            let mut detail = model_tag(&agent.model);
            if let Some(activity) = agent.activity.as_deref().filter(|a| !a.is_empty()) {
                detail.push_str(opts.glyphs.dot_sep);
                detail.push_str(activity);
            }
            let room = (area.width as usize).saturating_sub(2);
            lines.push(Line::from(Span::styled(
                format!("  {}", truncate_to_width(&detail, room, true)),
                opts.theme.faint,
            )));
        }
    }
    let hidden = subagents.len() - shown.len();
    if hidden > 0 {
        lines.push(Line::from(Span::styled(
            format!(
                "  {}",
                t!("tui-rail-agents-more", count = hidden, key = "alt+↓")
            ),
            opts.theme.faint,
        )));
    }
    lines
}

/// Picking an agent: head, the main agent, then the subagents from the
/// scroll, the selected one opened into a card.
fn select_lines(
    area: Rect,
    state: &AppState,
    opts: &RenderOptions,
    prepared: &PreparedRail,
    subagents: &[&AgentInfo],
) -> Vec<Line<'static>> {
    let height = area.height as usize;
    let lit = state.pulse_lit(Instant::now());
    let mut lines = vec![head(
        &t!("tui-rail-agents"),
        &state.rail.agents.len().to_string(),
        area.width,
        opts,
    )];

    let main_live = state.turn_active
        || state
            .rail
            .agents
            .iter()
            .any(|a| a.id.is_main() && a.status.is_live());
    let main_dot_style = if main_live {
        crate::ui::anim::pulse(&opts.theme, opts.theme.green, lit)
    } else {
        opts.theme.green
    };
    // The rail says the same thing as the activity line: whatever the main
    // agent is really doing, aged from the same phase start.
    let mut main = vec![
        Span::styled(format!("{} ", opts.glyphs.main_dot), main_dot_style),
        Span::styled(t!("tui-rail-agent-main"), opts.theme.bold),
    ];
    if let Some((phase, _)) = state.phase.as_ref().filter(|_| state.turn_active) {
        let elapsed = state.phase_elapsed_ms;
        let secs = crate::state::activity::format_activity_secs(
            crate::state::activity::displayed_secs(elapsed),
        );
        let label = phase.label(elapsed, &opts.glyphs);
        main.push(Span::styled(
            format!("  {label}{}{secs}", opts.glyphs.dot_sep),
            opts.theme.faint,
        ));
    }
    let main = Line::from(main);
    lines.push(if prepared.selected_main {
        selected_row(main, area.width, opts)
    } else {
        main
    });

    let now = now_ms();
    let room = height.saturating_sub(lines.len());
    let range = match prepared.selected_subagent {
        Some(_) => prepared.agents_scroll.min(subagents.len())..subagents.len(),
        None => fit(room, subagents.len()),
    };
    for (i, agent) in subagents
        .iter()
        .enumerate()
        .take(range.end)
        .skip(range.start)
    {
        if lines.len() >= height {
            break;
        }
        let elapsed = agent.duration_ms(now);
        let spin = state.anim_frame.wrapping_add(elapsed / 1000);
        let (dot, dot_style) = agent_dot(agent, lit, spin, opts);
        if prepared.selected_subagent == Some(i) {
            let width = (area.width as usize).saturating_sub(4);
            let activity = agent
                .activity
                .as_deref()
                .map(str::to_string)
                .unwrap_or_else(|| t!("tui-rail-agent-active"));
            let card = [
                Line::from(vec![
                    Span::styled(format!("{} ", opts.glyphs.pointer), opts.theme.accent),
                    Span::styled(format!("{dot} "), dot_style),
                    Span::styled(agent.name.clone(), opts.theme.selected_bg),
                ]),
                Line::from(Span::styled(
                    format!("    {}", truncate_to_width(&activity, width, true)),
                    opts.theme.faint,
                )),
                Line::from(Span::styled(
                    format!(
                        "    {}{}↓ {}",
                        short_duration(elapsed),
                        opts.glyphs.dot_sep,
                        format_tokens(agent.tokens_in)
                    ),
                    opts.theme.faint,
                )),
            ];
            let left = height - lines.len();
            lines.extend(card.into_iter().take(left));
        } else {
            lines.push(split_row(
                vec![
                    Span::raw("  "),
                    Span::styled(format!("{dot} "), dot_style),
                    Span::styled(agent.name.clone(), opts.theme.fg),
                ],
                vec![Span::styled(short_duration(elapsed), opts.theme.faint)],
                area.width,
                opts,
            ));
        }
    }
    if prepared.selected_subagent.is_none() {
        let hidden = subagents.len() - range.len();
        if hidden > 0 && lines.len() < height {
            lines.push(Line::from(Span::styled(
                format!(
                    "  {}",
                    t!("tui-rail-agents-more", count = hidden, key = "alt+↓")
                ),
                opts.theme.faint,
            )));
        }
    }
    lines
}
