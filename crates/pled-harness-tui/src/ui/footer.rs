//! Footer rows (spec §3) and width degradation (spec §8).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use pled_harness_i18n::{key, t};
use pled_harness_render::{RenderOptions, display_width, truncate_to_width};
use pled_harness_types::time::{format_duration_ms, now_ms};
use pled_harness_types::{Mode, TranscriptKind};

use crate::binding::Action as KeyAction;
use crate::keys::selectable_agents;
use crate::state::transcript::CellKind;
use crate::state::{AppState, Connection, Focus, PanelTarget};

#[cfg(test)]
#[path = "footer_tests.rs"]
mod footer_tests;

/// Slot badges with per-status colors: `NeedsInput` blinks on the shared
/// pulse phase (accent while lit, dimmed otherwise), `Working` is green,
/// `Done` cyan, `Idle` faint. The active slot keeps its `[N]` accent except
/// under `NeedsInput`, where it blinks like the others.
pub fn render_slots_spans(state: &AppState, opts: &RenderOptions) -> Vec<Span<'static>> {
    use pled_harness_types::SessionStatusKind as Kind;
    let lit = state.pulse_lit(std::time::Instant::now());
    let blinking =
        |opts: &RenderOptions| crate::ui::anim::pulse(&opts.theme, opts.theme.accent, lit);
    let mut spans = Vec::with_capacity(9);
    for i in 0..9 {
        let num = i + 1;
        if i == state.active_slot {
            let style = match state.active_slot_status() {
                Kind::NeedsInput => blinking(opts),
                _ => opts.theme.accent,
            };
            spans.push(Span::styled(format!("[{num}]"), style));
        } else if let Some(slot) = &state.slots[i] {
            let style = match slot.status {
                Kind::NeedsInput => blinking(opts),
                Kind::Working => opts.theme.green,
                Kind::Done => opts.theme.cyan,
                Kind::Idle => opts.theme.faint,
            };
            spans.push(Span::styled(format!("{num}"), style));
        } else {
            spans.push(Span::styled("·", opts.theme.faint));
        }
    }
    spans
}

/// The hint row's right side (`mockMain` row 38): the notice lock while it
/// holds anything, the slot digits once another session is open, then the
/// keys of the two pickers — `shift shift search · alt+p models`. Shared by
/// the plain row and every degradation step so all of them stay coloured.
fn hint_spans(state: &AppState, opts: &RenderOptions) -> Vec<Span<'static>> {
    let sep = || Span::styled(opts.glyphs.dot_sep, opts.theme.faint);
    let mut spans = Vec::new();
    // The notice lock leads: a held notice changes what the rows above mean,
    // and it is the only piece here that is not chrome. Empty when the lock is
    // off and nothing is parked, so the ordinary case costs nothing.
    spans.extend(crate::lock::footer_spans(&state.notice_lock, &opts.theme));
    let other_slots = state
        .slots
        .iter()
        .enumerate()
        .any(|(i, slot)| i != state.active_slot && slot.is_some());
    if other_slots {
        if !spans.is_empty() {
            spans.push(sep());
        }
        spans.extend(render_slots_spans(state, opts));
    }
    let hints = [
        search_key(state).map(|key| t!("tui-footer-hint-search", key = key)),
        state
            .keymap
            .hint(KeyAction::ModelPicker)
            .map(|key| t!("tui-footer-hint-models", key = key)),
    ];
    for hint in hints.into_iter().flatten() {
        if !spans.is_empty() {
            spans.push(sep());
        }
        spans.push(Span::styled(hint, opts.theme.faint));
    }
    spans
}

/// What a permission mode lets the agent do, footer row 2, in the language in use.
fn permission_line(mode: Mode) -> String {
    match mode {
        Mode::Build => t!("tui-mode-build"),
        Mode::Auto => t!("tui-mode-auto"),
        Mode::Plan => t!("tui-mode-plan"),
        Mode::Bypass => t!("tui-mode-bypass"),
    }
}

/// The double-Esc hint (`mockMain` row 38, redesign §9): ` esc ` on-accent ink
/// on yellow, bold, then what the next Esc does in yellow, `   ctrl+c` dim and
/// ` stop all` faint. Mono has no yellow to fill: reversed video is the chip.
fn esc_hint_spans(hint: &str, state: &AppState, opts: &RenderOptions) -> Vec<Span<'static>> {
    let chip = match opts.theme.yellow.fg {
        Some(yellow) => opts.theme.on_accent.bg(yellow).add_modifier(Modifier::BOLD),
        None => Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
    };
    let key = state
        .keymap
        .hint(KeyAction::Cancel)
        .unwrap_or_else(|| "esc".to_string());
    vec![
        Span::styled(format!(" {key} "), chip),
        Span::styled(format!(" {hint}"), opts.theme.yellow),
        Span::styled("   ctrl+c", opts.theme.dim),
        Span::styled(format!(" {}", t!("tui-footer-stop-all")), opts.theme.faint),
    ]
}

/// `key verb · key verb` for the actions that are bound, in the keymap's own
/// spelling — a rebound key shows its new chord, an unbound action drops out
/// rather than advertise a key that does nothing (B27). Each verb is a message key.
pub(crate) fn key_hints(state: &AppState, items: &[(KeyAction, &str)]) -> String {
    items
        .iter()
        .filter_map(|(action, verb)| {
            state
                .keymap
                .hint(*action)
                .map(|key| format!("{key} {}", pled_harness_i18n::tr(verb)))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn draw(frame: &mut Frame, area: Rect, state: &AppState, opts: &RenderOptions) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let row1 = super::footer_status::render(area.width as usize, state, opts);
    let row2 = if area.height > 1 {
        render_row2(area.width as usize, state, opts)
    } else {
        Line::default()
    };

    frame.render_widget(Paragraph::new(vec![row1, row2]), area);
}

fn render_row2_with_right(
    left_spans: Vec<Span<'static>>,
    right_spans: Vec<Span<'static>>,
    width: usize,
) -> Line<'static> {
    let left_len: usize = left_spans.iter().map(|s| display_width(&s.content)).sum();
    let right_len: usize = right_spans.iter().map(|s| display_width(&s.content)).sum();
    let spaces = width.saturating_sub(left_len + right_len);
    let mut out = left_spans;
    out.push(Span::raw(" ".repeat(spaces)));
    out.extend(right_spans);
    Line::from(out)
}

/// The idle row's trailing status: the plugin's, then the sandbox notice
/// (pending consent, degraded OS layer, warnings), each after ` · `.
fn status_suffix(state: &AppState) -> String {
    let sandbox = state.core.sandbox_status.as_deref().and_then(|status| {
        pled_harness_app::sandbox_view::notice_line(status, state.core.sandbox_dismissed.as_deref())
    });
    state
        .plugin_status
        .as_ref()
        .map(|(_, text)| text.clone())
        .into_iter()
        .chain(sandbox)
        .map(|text| format!(" · {text}"))
        .collect()
}

fn render_row2(width: usize, state: &AppState, opts: &RenderOptions) -> Line<'static> {
    if let Some(t) = state.ctrl_c_at
        && std::time::Instant::now().saturating_duration_since(t)
            <= std::time::Duration::from_secs(2)
    {
        let hint = t!("tui-footer-ctrl-c-twice");
        let trunc = truncate_to_width(&hint, width, true);
        return Line::from(Span::styled(trunc, opts.theme.accent));
    }
    if let Some(hint) = state
        .esc_stop
        .and_then(crate::keys_stop::EscStop::hint_key)
        .map(pled_harness_i18n::tr)
    {
        let left = esc_hint_spans(&hint, state, opts);
        let right = hint_spans(state, opts);
        let left_len: usize = left.iter().map(|s| display_width(&s.content)).sum();
        let right_len: usize = right.iter().map(|s| display_width(&s.content)).sum();
        return if left_len + 2 + right_len <= width {
            render_row2_with_right(left, right, width)
        } else {
            Line::from(left)
        };
    }

    let pending_perm = state.transcript.cells.iter().find_map(|c| {
        if let CellKind::Item(TranscriptKind::Permission(ref req)) = c.kind {
            Some(req.clone())
        } else {
            None
        }
    });

    let (left_spans, show_context) = match &state.connection {
        Connection::Connecting => (
            vec![Span::styled(
                format!(
                    "{}{}",
                    t!("tui-footer-connecting"),
                    crate::state::activity::trailing_dots(state.anim_frame, &opts.glyphs)
                ),
                opts.theme.dim,
            )],
            false,
        ),
        Connection::Reconnecting { attempt } => (
            vec![Span::styled(
                format!(
                    "{}{} {}",
                    t!("tui-footer-reconnecting"),
                    crate::state::activity::trailing_dots(state.anim_frame, &opts.glyphs),
                    t!("tui-footer-attempt", attempt = *attempt)
                ),
                opts.theme.red,
            )],
            true,
        ),
        Connection::Disconnected { reason } => (
            vec![Span::styled(
                t!("tui-footer-disconnected", reason = reason),
                opts.theme.red,
            )],
            false,
        ),
        Connection::Connected => {
            if let Some(req) = pending_perm {
                // A pending permission is activity: the chevrons and title
                // pulse accent <-> yellow on the shared blink phase.
                let lit = state.pulse_lit(std::time::Instant::now());
                let pulse = if lit {
                    opts.theme.accent
                } else {
                    opts.theme.yellow
                };
                (
                    vec![
                        Span::styled(
                            format!("{} {} ", opts.glyphs.chevrons, t!("tui-footer-permission")),
                            pulse,
                        ),
                        Span::styled(format!("{} · ", req.title), opts.theme.bold.patch(pulse)),
                        Span::styled(t!("tui-footer-permission-keys"), opts.theme.cyan),
                    ],
                    true,
                )
            } else {
                match &state.focus {
                    Focus::SelectAgent { index } => {
                        let agents = selectable_agents(state);
                        let total = agents.len();
                        let display_idx = index + 1;
                        let name = agents
                            .get(*index)
                            .and_then(|id| {
                                if id.is_main() {
                                    Some(t!("tui-footer-name-main"))
                                } else {
                                    state.rail.agent(id).map(|a| a.name.clone())
                                }
                            })
                            .unwrap_or_else(|| t!("tui-footer-name-agent"));
                        (
                            vec![
                                Span::styled(format!("{} ", opts.glyphs.chevrons), opts.theme.cyan),
                                Span::styled(
                                    format!("{name} {display_idx}/{total} · "),
                                    opts.theme.bold,
                                ),
                                Span::styled(
                                    key_hints(
                                        state,
                                        &[
                                            (KeyAction::Submit, key!("tui-footer-verb-open")),
                                            (
                                                KeyAction::FollowAgent,
                                                key!("tui-footer-verb-follow"),
                                            ),
                                            (KeyAction::Cancel, key!("tui-footer-verb-clear")),
                                        ],
                                    ),
                                    opts.theme.dim,
                                ),
                            ],
                            false,
                        )
                    }
                    Focus::Panel { target, follow, .. } => {
                        let name = match target {
                            PanelTarget::Agent(id) => state
                                .rail
                                .agent(id)
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| t!("tui-footer-name-agent")),
                            PanelTarget::Task(id) => state
                                .rail
                                .task(id)
                                .map(|task| task.label.clone())
                                .unwrap_or_else(|| t!("tui-footer-name-task")),
                            PanelTarget::McpServer(name) => name.clone(),
                            PanelTarget::FileDiff { path } => path.clone(),
                            PanelTarget::CommitDiff { hash } => state
                                .git
                                .commits
                                .iter()
                                .find(|c| c.hash == *hash)
                                .map(|c| c.short.clone())
                                .unwrap_or_else(|| hash.clone()),
                        };
                        if *follow {
                            let main_id = pled_harness_types::AgentId::main();
                            let agent_id = match target {
                                PanelTarget::Agent(id) => id,
                                PanelTarget::Task(_)
                                | PanelTarget::McpServer(_)
                                | PanelTarget::FileDiff { .. }
                                | PanelTarget::CommitDiff { .. } => &main_id,
                            };
                            let dur = state
                                .rail
                                .agent(agent_id)
                                .map(|a| format_duration_ms(a.duration_ms(now_ms())))
                                .unwrap_or_default();
                            (
                                vec![
                                    crate::ui::chrome::badge(
                                        &t!("tui-footer-follow"),
                                        opts.theme.accent,
                                        opts,
                                    ),
                                    Span::raw(" "),
                                    Span::styled(format!("{name} {dur} · "), opts.theme.bold),
                                    Span::styled(
                                        key_hints(
                                            state,
                                            &[
                                                (
                                                    KeyAction::ScrollUp,
                                                    key!("tui-footer-verb-pause"),
                                                ),
                                                (
                                                    KeyAction::FollowAgent,
                                                    key!("tui-footer-verb-release"),
                                                ),
                                            ],
                                        ),
                                        opts.theme.dim,
                                    ),
                                ],
                                false,
                            )
                        } else {
                            // A log view has no agent to follow or stop —
                            // it only scrolls.
                            let items: &[(KeyAction, &str)] = match target {
                                PanelTarget::McpServer(_)
                                | PanelTarget::FileDiff { .. }
                                | PanelTarget::CommitDiff { .. } => &[
                                    (KeyAction::Cancel, key!("tui-footer-verb-back")),
                                    (KeyAction::ScrollUp, key!("tui-footer-verb-scroll")),
                                ],
                                PanelTarget::Agent(_) => &[
                                    (KeyAction::Cancel, key!("tui-footer-verb-back")),
                                    (KeyAction::FollowAgent, key!("tui-footer-verb-follow")),
                                    (KeyAction::StopAgent, key!("tui-footer-verb-stop")),
                                ],
                                PanelTarget::Task(_) => &[
                                    (KeyAction::Cancel, key!("tui-footer-verb-back")),
                                    (KeyAction::ScrollUp, key!("tui-footer-verb-scroll")),
                                    (KeyAction::KillTask, key!("tui-footer-verb-kill")),
                                ],
                            };
                            let hints = key_hints(state, items);
                            (
                                vec![
                                    Span::styled(
                                        format!("{} ", opts.glyphs.chevrons),
                                        opts.theme.cyan,
                                    ),
                                    Span::styled(format!("{name} · "), opts.theme.bold),
                                    Span::styled(hints, opts.theme.dim),
                                ],
                                false,
                            )
                        }
                    }
                    _ => {
                        // Without a session the mode is unknown: saying the
                        // default mode's rules would be a guess (B10). Row 1
                        // already says "no session"; this row keeps only the
                        // slots and the keys.
                        let Some(meta) = state.meta.as_ref() else {
                            return render_row2_with_right(
                                Vec::new(),
                                hint_spans(state, opts),
                                width,
                            );
                        };
                        let perm_line = permission_line(meta.mode);
                        let perm_style = crate::ui::chrome::mode_tone(meta.mode, &opts.theme);
                        let hint = state
                            .keymap
                            .hint(KeyAction::CycleMode)
                            .map(|key| format!(" {}", t!("tui-footer-cycle", key = key)))
                            .unwrap_or_default();

                        let right_spans = hint_spans(state, opts);
                        let right_len: usize =
                            right_spans.iter().map(|s| display_width(&s.content)).sum();

                        let perm_base = format!("{} {perm_line}", opts.glyphs.chevrons);
                        let plugin_status_str = status_suffix(state);
                        let counts_or_idle =
                            if state.rail.show_session_stats && state.rail.usage.turns > 0 {
                                let done_count = state
                                    .rail
                                    .agents
                                    .iter()
                                    .filter(|a| !a.id.is_main() && !a.status.is_live())
                                    .count();
                                let dur = format_duration_ms(
                                    state
                                        .rail
                                        .usage
                                        .last_activity_ms
                                        .saturating_sub(state.rail.usage.started_at_ms),
                                );
                                format!(
                                    " · {} · {dur}",
                                    t!("tui-footer-agents-done", count = done_count)
                                )
                            } else {
                                let agents =
                                    state.rail.agents.iter().filter(|a| !a.id.is_main()).count();
                                let bg = state.rail.running_task_count();
                                let mut parts = Vec::new();
                                if agents > 0 {
                                    parts.push(t!("tui-footer-agents-running", count = agents));
                                }
                                if bg > 0 {
                                    parts.push(t!("tui-footer-background", count = bg));
                                }
                                if parts.is_empty() {
                                    String::new()
                                } else {
                                    let joined = parts.join(" · ");
                                    format!(" · {joined}")
                                }
                            };

                        let perm_base_len = display_width(&perm_base);
                        let status_len = display_width(&plugin_status_str);
                        let hint_len = display_width(&hint);
                        let counts_len = display_width(&counts_or_idle);

                        let make_spans = |with_status: bool, with_hint: bool, with_counts: bool| {
                            let mut spans = vec![
                                Span::styled(format!("{} ", opts.glyphs.chevrons), perm_style),
                                Span::styled(perm_line.clone(), perm_style),
                            ];
                            if with_status && !plugin_status_str.is_empty() {
                                spans.push(Span::styled(plugin_status_str.clone(), opts.theme.dim));
                            }
                            if with_hint {
                                spans.push(Span::styled(hint.clone(), opts.theme.faint));
                            }
                            if with_counts {
                                spans.push(Span::styled(counts_or_idle.clone(), opts.theme.faint));
                            }
                            spans
                        };

                        // Degradation steps:
                        // 1. Full with status + hint + counts + context
                        let full_left_len = perm_base_len + status_len + hint_len + counts_len;
                        if full_left_len + 2 + right_len <= width {
                            return render_row2_with_right(
                                make_spans(true, true, true),
                                right_spans,
                                width,
                            );
                        }

                        // 2. Drop hint (keep status)
                        let no_hint_len = perm_base_len + status_len + counts_len;
                        if no_hint_len + 2 + right_len <= width {
                            return render_row2_with_right(
                                make_spans(true, false, true),
                                right_spans,
                                width,
                            );
                        }

                        // 3. Drop counts (keep status)
                        let base_status_len = perm_base_len + status_len;
                        if base_status_len + 2 + right_len <= width {
                            return render_row2_with_right(
                                make_spans(true, false, false),
                                right_spans,
                                width,
                            );
                        }

                        // 4. Drop context (right)
                        if full_left_len <= width {
                            return Line::from(make_spans(true, true, true));
                        }

                        if no_hint_len <= width {
                            return Line::from(make_spans(true, false, true));
                        }

                        if base_status_len <= width {
                            return Line::from(make_spans(true, false, false));
                        }

                        let plain = format!("{perm_base}{plugin_status_str}");
                        let trunc = truncate_to_width(&plain, width, true);
                        return Line::from(Span::styled(trunc, perm_style));
                    }
                }
            }
        }
    };

    let right_spans = if show_context {
        hint_spans(state, opts)
    } else {
        Vec::new()
    };

    let right_len: usize = right_spans.iter().map(|s| display_width(&s.content)).sum();
    let left_len: usize = left_spans.iter().map(|s| display_width(&s.content)).sum();

    if left_len + 2 + right_len <= width {
        let spaces = width - left_len - right_len;
        let mut out = left_spans;
        out.push(Span::raw(" ".repeat(spaces)));
        out.extend(right_spans);
        Line::from(out)
    } else if left_len <= width {
        Line::from(left_spans)
    } else {
        let plain: String = left_spans.iter().map(|s| s.content.as_ref()).collect();
        let trunc = truncate_to_width(&plain, width, true);
        Line::from(Span::styled(trunc, opts.theme.dim))
    }
}

/// The key that opens the search (§4.2), for the hint row and the search's
/// own title: `shift shift` once the terminal has proven it reports the
/// gesture, else its fallback — the `Menu` binding (`ctrl+,` by default) —
/// while it has not or while the detector is switched off. `None` when
/// neither works.
pub(crate) fn search_key(state: &AppState) -> Option<String> {
    if state.config.keys.double_shift_enabled() && state.double_shift.available() {
        Some("shift shift".to_string())
    } else {
        state.keymap.hint(KeyAction::Menu)
    }
}
