//! Unit tests for docking breakpoints, keymap tables, double-Shift / double-Esc detectors,
//! rail card visibility rules, and topbar meter formatting.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Modifiers;
use pled_harness_app::state::{FilesState, RailState};
use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, Effort, ModelRoute, PlanItem, PlanStatus,
    SessionId, SessionMeta, TaskId, TaskInfo, TaskStatus, UsageTotals,
};

use crate::overlays::sessions::SessionStatus;

use super::keymap::{
    DOUBLE_ESC_WINDOW_MS, DOUBLE_SHIFT_WINDOW_MS, DoubleEscDetector, DoubleShiftDetector,
    EscapeOutcome, default_shortcuts,
};
use super::layout::{
    ActiveDrawer, BRANCH_CHIP_PX, BREADCRUMB_PROJECT_PX, CENTER_MIN_W_PX, DockLayout,
    METER_COMPACT_PX, RAIL_DEFAULT_W_PX, RAIL_DETAIL_DEFAULT_W_PX, RAIL_MAX_W_PX, RAIL_MIN_W_PX,
    RAIL_SPLIT_PX, RailCardVisibility, SIDEBAR_DOCK_PX, SIDEBAR_W_PX, clamp_rail_width, rail_room,
};
use super::rail_resize::{detail_width_from_pointer, rail_width_from_pointer};
use super::session_logic::{
    FocusReturnStack, NewSessionAction, decide_new_session_action, resolve_live_session_meta,
};
use super::topbar::{format_meter_summary, format_tokens};

const D: f32 = RAIL_DEFAULT_W_PX;
const DD: f32 = RAIL_DETAIL_DEFAULT_W_PX;

#[test]
fn docking_breakpoints_move_only_sidebar_to_drawer() {
    // Wide desktop: both docked, no ultrawide split.
    let wide = DockLayout::compute(1400.0, true, true, None, true, D, DD);
    assert!(wide.can_dock_sidebar);
    assert!(wide.sidebar_docked);
    assert!(wide.rail_docked);
    assert_eq!(wide.rail_w, D);
    assert!(!wide.rail_split);
    assert!(!wide.sidebar_drawer);
    assert!(!wide.meter_compact);
    assert!(wide.show_project_crumb);
    assert!(wide.show_branch_chip);

    // Below 1180 px: sidebar moves to drawer, rail still docked.
    let mid = DockLayout::compute(
        SIDEBAR_DOCK_PX - 1.0,
        true,
        true,
        Some(ActiveDrawer::Sidebar),
        false,
        D,
        DD,
    );
    assert!(!mid.can_dock_sidebar);
    assert!(!mid.sidebar_docked);
    assert!(mid.sidebar_drawer);
    assert!(mid.rail_docked);
    assert!(mid.meter_compact);

    // Narrow windows keep the rail docked beside the center (never an overlay drawer).
    let narrow = DockLayout::compute(800.0, true, true, None, false, D, DD);
    assert!(!narrow.can_dock_sidebar);
    assert!(!narrow.sidebar_docked);
    assert!(narrow.rail_docked);
    assert_eq!(narrow.rail_w, D);
    assert!(!narrow.show_project_crumb);
    assert!(!narrow.show_branch_chip);

    // Room for the rail beside the center column (what an embedded panel needs to show it).
    assert!(DockLayout::compute(1000.0, true, true, None, false, D, DD).rail_fits);
    assert!(!DockLayout::compute(500.0, true, true, None, false, D, DD).rail_fits);

    // Hidden by preference stays hidden at any width.
    assert!(!DockLayout::compute(800.0, true, false, None, false, D, DD).rail_docked);
    assert!(!DockLayout::compute(1600.0, true, false, None, false, D, DD).rail_docked);

    // Ultrawide >= 1800 px with open rail detail splits into two columns.
    let ultra = DockLayout::compute(RAIL_SPLIT_PX, true, true, None, true, D, DD);
    assert!(ultra.rail_docked);
    assert!(ultra.rail_split);
    // The detail column has its own width; unsplit, it takes the rail's.
    assert_eq!((ultra.rail_w, ultra.rail_detail_w), (D, DD));
    assert_eq!(wide.rail_detail_w, wide.rail_w);
    // Two wide columns never starve the center: the detail takes what the rail leaves.
    let crowded = DockLayout::compute(RAIL_SPLIT_PX, true, true, None, true, RAIL_MAX_W_PX, 5000.0);
    assert!(crowded.rail_split);
    assert_eq!(crowded.rail_w, RAIL_MAX_W_PX);
    assert_eq!(
        crowded.rail_w + crowded.rail_detail_w,
        rail_room(RAIL_SPLIT_PX, true)
    );
    // The detail never gets narrower than the rail's minimum, nor wider than its maximum.
    let narrow_detail = DockLayout::compute(RAIL_SPLIT_PX, true, true, None, true, D, 10.0);
    assert_eq!(narrow_detail.rail_detail_w, RAIL_MIN_W_PX);
    let wide_detail = DockLayout::compute(2400.0, true, true, None, true, D, 5000.0);
    assert_eq!(wide_detail.rail_detail_w, RAIL_MAX_W_PX);

    // Exact boundary checks for responsive topbar items.
    let at = |w: f32| DockLayout::compute(w, true, true, None, false, D, DD);
    assert!(at(METER_COMPACT_PX - 1.0).meter_compact);
    assert!(!at(METER_COMPACT_PX).meter_compact);
    assert!(!at(BREADCRUMB_PROJECT_PX - 1.0).show_project_crumb);
    assert!(!at(BRANCH_CHIP_PX - 1.0).show_branch_chip);
}

#[test]
fn rail_width_clamps_to_bounds_and_center_minimum() {
    let roomy = 10_000.0;
    assert_eq!(clamp_rail_width(100.0, roomy), RAIL_MIN_W_PX);
    assert_eq!(clamp_rail_width(5000.0, roomy), RAIL_MAX_W_PX);
    assert_eq!(clamp_rail_width(412.4, roomy), 412.0);
    assert_eq!(clamp_rail_width(f32::NAN, roomy), RAIL_DEFAULT_W_PX);
    // Room limits the width so the center keeps its minimum...
    assert_eq!(clamp_rail_width(600.0, 300.0), 300.0);
    // ...but the rail never shrinks below its own minimum.
    assert_eq!(clamp_rail_width(600.0, 10.0), RAIL_MIN_W_PX);

    assert_eq!(rail_room(1000.0, false), 1000.0 - CENTER_MIN_W_PX);
    assert_eq!(
        rail_room(1400.0, true),
        1400.0 - SIDEBAR_W_PX - CENTER_MIN_W_PX
    );

    // 700 px window: a 500 px preference is squeezed to leave 360 px for the center.
    let squeezed = DockLayout::compute(700.0, true, true, None, false, 500.0, DD);
    assert_eq!(squeezed.rail_w, 700.0 - CENTER_MIN_W_PX);
    // 450 px window: rail stays at its minimum, docked.
    let tiny = DockLayout::compute(450.0, true, true, None, false, 500.0, DD);
    assert!(tiny.rail_docked);
    assert_eq!(tiny.rail_w, RAIL_MIN_W_PX);
}

#[test]
fn rail_width_follows_pointer_from_right_edge() {
    assert_eq!(rail_width_from_pointer(1200.0, 800.0, None), 400.0);
    // Beside a detail column, the overview is what is left of the span.
    assert_eq!(rail_width_from_pointer(2000.0, 1000.0, Some(440.0)), 560.0);
}

#[test]
fn detail_width_follows_pointer_from_right_edge() {
    assert_eq!(detail_width_from_pointer(2000.0, 1500.0), 500.0);
}

#[test]
fn double_shift_detector_requires_two_clean_isolated_taps_within_window() {
    let mut det = DoubleShiftDetector::default();
    let t0 = Instant::now();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let none = Modifiers::default();

    // First tap: press + release.
    assert!(!det.on_modifiers_changed(shift, t0, DOUBLE_SHIFT_WINDOW_MS));
    assert!(!det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(40),
        DOUBLE_SHIFT_WINDOW_MS
    ));

    // Second tap within 400 ms triggers.
    assert!(!det.on_modifiers_changed(
        shift,
        t0 + Duration::from_millis(160),
        DOUBLE_SHIFT_WINDOW_MS
    ));
    assert!(det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(200),
        DOUBLE_SHIFT_WINDOW_MS
    ));

    // Tap after window expires does not trigger.
    assert!(!det.on_modifiers_changed(shift, t0 + Duration::from_secs(1), DOUBLE_SHIFT_WINDOW_MS));
    assert!(!det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(1040),
        DOUBLE_SHIFT_WINDOW_MS
    ));
    assert!(!det.on_modifiers_changed(
        shift,
        t0 + Duration::from_millis(1600),
        DOUBLE_SHIFT_WINDOW_MS
    ));
    assert!(!det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(1650),
        DOUBLE_SHIFT_WINDOW_MS
    ));

    // Intervening key (e.g. Shift+Tab or typing an uppercase letter) cancels the gesture.
    assert!(!det.on_modifiers_changed(shift, t0 + Duration::from_secs(3), DOUBLE_SHIFT_WINDOW_MS));
    det.on_other_key();
    assert!(!det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(3040),
        DOUBLE_SHIFT_WINDOW_MS
    ));
    assert!(!det.on_modifiers_changed(
        shift,
        t0 + Duration::from_millis(3100),
        DOUBLE_SHIFT_WINDOW_MS
    ));
    assert!(!det.on_modifiers_changed(
        none,
        t0 + Duration::from_millis(3150),
        DOUBLE_SHIFT_WINDOW_MS
    ));
}

#[test]
fn double_esc_detector_stops_only_on_two_presses_while_running() {
    let mut det = DoubleEscDetector::default();
    let t0 = Instant::now();

    assert_eq!(det.on_escape(false, t0), EscapeOutcome::Ignored);
    assert_eq!(det.on_escape(true, t0), EscapeOutcome::Armed);
    assert_eq!(
        det.on_escape(true, t0 + Duration::from_millis(250)),
        EscapeOutcome::StopTurn
    );

    // Expired arm re-arms instead of stopping immediately.
    assert_eq!(
        det.on_escape(true, t0 + Duration::from_secs(2)),
        EscapeOutcome::Armed
    );
    assert_eq!(
        det.on_escape(
            true,
            t0 + Duration::from_secs(2) + Duration::from_millis(DOUBLE_ESC_WINDOW_MS + 50)
        ),
        EscapeOutcome::Armed
    );
}

#[test]
fn keymap_table_contains_all_required_desktop_bindings() {
    let entries = default_shortcuts();
    assert!(!entries.is_empty());

    let has_chord = |target: &[&str]| {
        entries.iter().any(|entry| {
            entry.chords.iter().any(|chord| {
                chord.len() == target.len()
                    && chord
                        .iter()
                        .zip(target.iter())
                        .all(|(a, b)| a.as_ref() == *b)
            })
        })
    };

    assert!(has_chord(&["Ctrl", "K"]));
    assert!(has_chord(&["Shift", "Shift"]));
    assert!(has_chord(&["Alt", "M"]));
    assert!(has_chord(&["Ctrl", "N"]));
    assert!(has_chord(&["Esc", "Esc"]));
    assert!(has_chord(&["Shift", "Tab"]));
    assert!(has_chord(&["?"]));
    // Ctrl+O opens a folder; the last-tool toggle moved to Ctrl+Shift+O.
    assert!(has_chord(&["Ctrl", "O"]));
    assert!(has_chord(&["Ctrl", "Shift", "O"]));
    // "Ctrl" is the neutral label for the `secondary-` modifier (Cmd on macOS).
    assert!(has_chord(&["Ctrl", "Q"]));
}

#[test]
fn every_shortcut_chord_is_unique() {
    let mut seen = std::collections::HashSet::new();
    for entry in default_shortcuts() {
        for chord in &entry.chords {
            let key: Vec<String> = chord.iter().map(|k| k.to_string()).collect();
            assert!(seen.insert(key.clone()), "{key:?} is bound twice");
        }
    }
}

#[test]
fn rail_card_visibility_hides_cards_without_protocol_data() {
    let mut rail = RailState::default();
    let mut files = FilesState::default();

    let empty = RailCardVisibility::from_state(&rail, &files, &rail.usage, false);
    assert!(!empty.any_visible());

    rail.plan.items.push(PlanItem {
        id: "p1".to_owned(),
        content: "Wire shell".to_owned(),
        status: PlanStatus::Active,
        progress: Some(50),
    });
    rail.agents.push(AgentInfo {
        id: AgentId::new("sub-1"),
        name: "research".to_owned(),
        kind: AgentKind::Sub,
        status: AgentStatus::RunningTool,
        activity: Some("grep".to_owned()),
        started_at_ms: 1000,
        finished_at_ms: None,
        tokens_in: 100,
        tokens_out: 40,
        model: ModelRoute::new("anthropic", "claude-sonnet"),
        effort: Effort::Medium,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    });
    rail.tasks.push(TaskInfo {
        id: TaskId::new("t1"),
        session: SessionId::new("s1"),
        owner: AgentId::main(),
        label: "cargo test".to_owned(),
        command: "cargo test".to_owned(),
        cwd: PathBuf::from("/work"),
        status: TaskStatus::Running,
        backgrounded: true,
        exit_code: None,
        started_at_ms: 1000,
        ended_at_ms: None,
        progress: None,
        warnings: 0,
        errors: 0,
        output_path: PathBuf::from("/tmp/t1.out"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    });
    files.observe_tool_item(
        "edit",
        &serde_json::json!({ "path": "src/main.rs" }),
        &pled_harness_types::CallId::new("t20"),
        1000,
    );
    rail.usage.context_tokens = 12_000;
    rail.usage.context_window = Some(200_000);

    let full = RailCardVisibility::from_state(&rail, &files, &rail.usage, true);
    assert!(full.plan);
    assert!(full.agents);
    assert!(full.background);
    assert!(full.changes);
    assert!(full.context);
}

#[test]
fn topbar_meter_formats_real_usage_totals() {
    let empty = UsageTotals::default();
    assert_eq!(format_meter_summary(&empty, false), None);

    let usage = UsageTotals {
        input: 10_000,
        output: 2_000,
        cache_read: 8_000,
        turns: 2,
        cost_usd: Some(0.14),
        context_tokens: 40_000,
        context_window: Some(200_000),
        ..UsageTotals::default()
    };
    assert_eq!(format_tokens(40_000), "40K");
    assert_eq!(
        format_meter_summary(&usage, false),
        Some("40K / 200K | 80% | $0.14".to_owned())
    );
    assert_eq!(
        format_meter_summary(&usage, true),
        Some("20% | $0.14".to_owned())
    );
}

#[test]
fn focus_return_stack_preserves_underlying_focus_across_overlay_replacement() {
    let mut stack: FocusReturnStack<&'static str> = FocusReturnStack::default();
    assert!(stack.is_empty());
    assert_eq!(stack.pop_close(), None);

    // Opening an overlay captures the composer focus.
    stack.push_open(false, Some("composer"));
    assert_eq!(stack.len(), 1);

    // Replacing an active overlay must keep the original composer focus rather than
    // capturing the outgoing overlay's internal focus handle.
    stack.push_open(true, Some("palette_search"));
    assert_eq!(stack.len(), 1);
    assert_eq!(stack.pop_close(), Some(Some("composer")));
    assert!(stack.is_empty());

    // Opening with no prior focus (`None`) still records a frame so close can restore fallback.
    stack.push_open(false, None);
    assert_eq!(stack.pop_close(), Some(None));
}

#[test]
fn resolve_live_session_meta_syncs_title_and_timestamps_without_lag() {
    let model = ModelRoute::new("anthropic", "claude-sonnet");
    let mut listed = SessionMeta::new(SessionId::new("s1"), PathBuf::from("/work"), model.clone());
    listed.updated_at_ms = 1_000;

    let mut live = SessionMeta::new(SessionId::new("s1"), PathBuf::from("/work"), model);
    live.first_prompt = Some("fix sidebar title sync".to_owned());
    live.name = Some("Sidebar title sync".to_owned());
    live.updated_at_ms = 2_500;

    let merged = resolve_live_session_meta(&listed, Some(&live));
    assert_eq!(merged.title(), "Sidebar title sync");
    assert_eq!(merged.updated_at_ms, 2_500);

    // A different active session must not overwrite another row's metadata.
    let other_row = SessionMeta::new(
        SessionId::new("s2"),
        PathBuf::from("/work"),
        ModelRoute::new("anthropic", "claude-sonnet"),
    );
    let unchanged = resolve_live_session_meta(&other_row, Some(&live));
    assert_eq!(unchanged.title(), "new session");
}

#[test]
fn the_listed_pin_wins_over_the_live_header_of_the_open_session() {
    let model = ModelRoute::new("anthropic", "claude-sonnet");
    let mut listed = SessionMeta::new(SessionId::new("s1"), PathBuf::from("/work"), model.clone());
    listed.pinned = true;
    // The header the daemon sent on attach predates the pin.
    let live = SessionMeta::new(SessionId::new("s1"), PathBuf::from("/work"), model);

    assert!(resolve_live_session_meta(&listed, Some(&live)).pinned);
}

#[test]
fn decide_new_session_action_reuses_current_or_existing_empty_session() {
    let cwd = PathBuf::from("/work/proj");
    let other_cwd = PathBuf::from("/work/other");
    let model = ModelRoute::new("anthropic", "claude-sonnet");

    let empty_cur = SessionMeta::new(SessionId::new("cur"), cwd.clone(), model.clone());
    assert_eq!(
        decide_new_session_action(Some(&empty_cur), true, false, &[], &cwd, |_| {
            SessionStatus::Idle
        }),
        NewSessionAction::StayOnCurrent
    );

    // Non-empty current session should reuse an existing idle empty session in the same cwd.
    let mut active_cur = SessionMeta::new(SessionId::new("active"), cwd.clone(), model.clone());
    active_cur.first_prompt = Some("hello".to_owned());
    let mut old_empty = SessionMeta::new(SessionId::new("old-empty"), cwd.clone(), model.clone());
    old_empty.updated_at_ms = 5_000;
    let mut other_empty = SessionMeta::new(SessionId::new("other-empty"), other_cwd, model.clone());
    other_empty.updated_at_ms = 9_000;

    assert_eq!(
        decide_new_session_action(
            Some(&active_cur),
            false,
            false,
            &[other_empty.clone(), old_empty.clone()],
            &cwd,
            |_| SessionStatus::Idle
        ),
        NewSessionAction::SwitchTo(SessionId::new("old-empty"))
    );

    // Busy empty session is not reused; creates a new session instead.
    assert_eq!(
        decide_new_session_action(
            Some(&active_cur),
            false,
            false,
            &[other_empty, old_empty],
            &cwd,
            |_| SessionStatus::Running
        ),
        NewSessionAction::CreateNew
    );
}

fn agent_with(id: AgentId, status: AgentStatus) -> AgentInfo {
    AgentInfo {
        id,
        name: "agent".to_owned(),
        kind: AgentKind::Sub,
        status,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("anthropic", "claude-sonnet"),
        effort: Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    }
}

#[test]
fn plan_item_animates_only_while_active_in_a_live_turn() {
    use super::rail_cards::plan_item_animates;
    assert!(plan_item_animates(PlanStatus::Active, true));
    assert!(
        !plan_item_animates(PlanStatus::Active, false),
        "an item left in progress after the turn ended must stay still"
    );
    assert!(!plan_item_animates(PlanStatus::Pending, true));
    assert!(!plan_item_animates(PlanStatus::Done, true));
}

#[test]
fn main_agent_works_only_in_a_live_turn_subagents_on_their_status() {
    use crate::overlays::peek::agent_works;
    let main = agent_with(AgentId::main(), AgentStatus::Thinking);
    assert!(agent_works(&main, true));
    assert!(
        !agent_works(&main, false),
        "status left over from a cancelled turn"
    );
    let sub = agent_with(AgentId::new("sub-1"), AgentStatus::RunningTool);
    assert!(agent_works(&sub, false));
    let done = agent_with(AgentId::new("sub-2"), AgentStatus::Finished);
    assert!(!agent_works(&done, true));
}

#[test]
fn double_shift_ignores_synthesized_shift_key_and_rejects_chord() {
    use gpui::Modifiers;
    use std::time::{Duration, Instant};
    let mut det = super::keymap::DoubleShiftDetector::default();
    let t0 = Instant::now();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    let none = Modifiers::none();
    // First clean Shift tap.
    assert!(!det.on_modifiers_changed(shift, t0, 400));
    assert!(!det.on_modifiers_changed(none, t0 + Duration::from_millis(60), 400));
    // Simulated GPUI synthesized `"shift"` keystroke is ignored by Shell's observe_keystrokes;
    // pressing and releasing Shift again fires on the second clean release.
    assert!(!det.on_modifiers_changed(shift, t0 + Duration::from_millis(160), 400));
    assert!(det.on_modifiers_changed(none, t0 + Duration::from_millis(220), 400));
    // Now arm again and taint with a chord.
    assert!(!det.on_modifiers_changed(shift, t0 + Duration::from_millis(260), 400));
    det.on_other_key();
    assert!(!det.on_modifiers_changed(none, t0 + Duration::from_millis(300), 400));
}
