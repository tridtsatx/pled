use pled_harness_render::RenderOptions;
use pled_harness_types::Config;
use pled_harness_types::model::{Effort, ModelRoute};
use pled_harness_types::state::{AgentKind, AgentStatus};
use pled_harness_types::{AgentId, AgentInfo};

use super::*;
use crate::state::AppState;

fn test_meta() -> pled_harness_types::SessionMeta {
    pled_harness_types::SessionMeta {
        effort: Effort::High,
        mode: pled_harness_types::state::Mode::Build,
        ..pled_harness_types::SessionMeta::new(
            pled_harness_types::SessionId::new("ses_footer"),
            "/repo".into(),
            ModelRoute::new("anthropic", "claude-sonnet-4-5"),
        )
    }
}

/// An attached session: the status row only speaks for a session it knows.
fn make_test_state() -> AppState {
    let config = Config::default();
    let mut state = AppState::new(config, "0.1.0".into(), 120, 34);
    state.meta = Some(test_meta());
    state
}

fn render_row1(width: usize, state: &AppState, opts: &RenderOptions) -> Line<'static> {
    crate::ui::footer_status::render(width, state, opts)
}

fn line_text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// B10: with no session attached the row used to read a hardcoded
/// "Gemini 3.8 Flash" plus the default mode and effort.
#[test]
fn no_session_shows_no_model_mode_or_effort() {
    let mut state = make_test_state();
    state.meta = None;
    let opts = RenderOptions::new(120, false);
    let row1 = line_text(&render_row1(120, &state, &opts));
    assert_eq!(row1, crate::ui::footer_status::no_session());
    let row2 = line_text(&render_row2(120, &state, &opts));
    assert!(!row2.contains("ask before edits"), "row2 was: {row2}");
    assert!(!row2.contains("to cycle"), "row2 was: {row2}");
    // Said once, on row 1.
    assert!(
        !row2.contains(&crate::ui::footer_status::no_session()),
        "row2 was: {row2}"
    );
}

/// Row 1 under the default RGB theme.
fn opts_truecolor(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(
        width,
        false,
        pled_harness_render::Theme::truecolor(),
        pled_harness_render::ColorMode::Truecolor,
    )
}

/// Row 1 under ANSI-16.
fn opts_ansi(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(
        width,
        false,
        pled_harness_render::Theme::ansi(),
        pled_harness_render::ColorMode::Ansi,
    )
}

fn opts_mono(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(
        width,
        false,
        pled_harness_render::Theme::mono(),
        pled_harness_render::ColorMode::Mono,
    )
}

fn all_looks(width: u16) -> [RenderOptions; 3] {
    [opts_truecolor(width), opts_ansi(width), opts_mono(width)]
}

/// A state with every row-1 piece present (`mockMain` row 37's values).
fn full_state() -> AppState {
    let mut state = make_test_state();
    state.meta.as_mut().unwrap().git_branch = Some("dev".into());
    let usage = &mut state.rail.usage;
    usage.context_tokens = 420_000;
    usage.context_window = Some(1_000_000);
    usage.cost_usd = Some(0.84);
    usage.input = 182_000;
    usage.turns = 3;
    usage.started_at_ms = 0;
    usage.last_activity_ms = 14 * 60_000;
    state.plugin_status = Some(("git".into(), "git-sync".into()));
    state
}

/// The status row's model: the short tag (`sonnet-4.5`).
fn model_name() -> String {
    crate::ui::chrome::model_tag(&test_meta().model)
}

/// The model name is the part that yields, with a visible `…`, and the
/// effort after it survives whole.
#[test]
fn a_narrow_status_row_cuts_the_model_not_the_effort() {
    let state = full_state();
    for opts in all_looks(12) {
        let text = line_text(&render_row1(12, &state, &opts));
        assert_eq!(pled_harness_render::display_width(&text), 12, "{text}");
        assert!(text.ends_with(" ◒ high"), "{text}");
        assert!(text.contains('…'), "{text}");
    }
}

/// The permission mode lives on row 2 alone.
#[test]
fn row_1_has_no_mode_badge() {
    use pled_harness_types::state::Mode;
    let mut state = full_state();
    for mode in [Mode::Build, Mode::Auto, Mode::Plan, Mode::Bypass] {
        state.meta.as_mut().unwrap().mode = mode;
        for opts in all_looks(120) {
            let text = line_text(&render_row1(120, &state, &opts));
            let label = mode.label().to_uppercase();
            assert!(!text.contains(&label), "{mode:?}: {text}");
            assert!(text.starts_with(&model_name()), "{text}");
        }
    }
}

/// `mockMain` row 37: segments joined by `  │  `, the session's age and
/// input flush right.
#[test]
fn the_status_row_is_the_mockup_segments() {
    let state = full_state();
    let opts = opts_truecolor(120);
    let text = line_text(&render_row1(120, &state, &opts));
    let left = format!(
        "{} ◒ high  │  dev  │  ctx ▰▰▰▰▱▱▱▱▱▱ 42% of 1M  │  $0.84  │  git-sync",
        model_name()
    );
    assert!(text.starts_with(&left), "{text}");
    assert!(text.ends_with("14m · 182k tok"), "{text}");
    assert_eq!(pled_harness_render::display_width(&text), 120);
}

/// Plain text on the terminal's background in every look; the colours are
/// the roles the mockup names.
#[test]
fn the_status_row_has_no_background() {
    let mut state = full_state();
    state.config.ui.vim = true;
    for opts in all_looks(120) {
        let row1 = render_row1(120, &state, &opts);
        assert!(row1.spans.iter().all(|s| s.style.bg.is_none()), "{row1:?}");
        assert!(
            line_text(&row1).starts_with("NOR  │  "),
            "{}",
            line_text(&row1)
        );
    }
    let opts = opts_truecolor(120);
    let row1 = render_row1(120, &state, &opts);
    let style = |content: &str| {
        row1.spans
            .iter()
            .find(|s| s.content == content)
            .map(|s| s.style)
            .unwrap_or_else(|| panic!("no span {content:?} in {row1:?}"))
    };
    let theme = &opts.theme;
    assert_eq!(style(&model_name()), theme.bold);
    assert_eq!(style(" ◒ high"), theme.accent);
    assert_eq!(style("  │  "), theme.faint);
    assert_eq!(style("dev"), theme.green);
    assert_eq!(style("▰▰▰▰"), theme.cyan);
    assert_eq!(style("▱▱▱▱▱▱"), theme.faint);
    assert_eq!(style(" 42% of 1M"), theme.dim);
    assert_eq!(style("$0.84"), theme.fg);
    assert_eq!(style("14m · 182k tok"), theme.faint);
}

/// The branch carries a mark only once the worktree's state is known: a
/// session's own edits say nothing about git (they may be committed, the
/// tree may have been dirty before).
#[test]
fn the_branch_is_marked_only_from_a_known_worktree_state() {
    use crate::ui::footer_status::branch_span;
    let mut state = full_state();
    let opts = opts_truecolor(120);
    state
        .files
        .observe_tool_item("edit", &serde_json::json!({ "path": "src/x.rs" }), 0);
    let row1 = render_row1(120, &state, &opts);
    let branch = row1
        .spans
        .iter()
        .find(|s| s.content.starts_with("dev"))
        .unwrap();
    assert_eq!(branch.content, "dev", "no guessed mark");

    // The daemon's probe decides the mark.
    for (dirty, text, style) in [
        (false, "dev ✓", opts.theme.green),
        (true, "dev ±", opts.theme.yellow),
    ] {
        state.meta.as_mut().unwrap().git_dirty = Some(dirty);
        let row1 = render_row1(120, &state, &opts);
        let branch = row1
            .spans
            .iter()
            .find(|s| s.content.starts_with("dev"))
            .unwrap();
        assert_eq!(branch.content, text);
        assert_eq!(branch.style, style);
    }

    let clean = branch_span("dev", Some(false), &opts);
    assert_eq!(clean.content, "dev ✓");
    assert_eq!(clean.style, opts.theme.green);
    let dirty = branch_span("dev", Some(true), &opts);
    assert_eq!(dirty.content, "dev ±");
    assert_eq!(dirty.style, opts.theme.yellow);
}

/// Every width, every look: never wider than the row, and the pieces drop
/// in the ladder's order — the right side, the plugin status, the cost, the
/// branch, the context.
#[test]
fn the_status_row_degrades_without_overflowing() {
    let state = full_state();
    for width in 0..=120usize {
        for opts in all_looks(width as u16) {
            let text = line_text(&render_row1(width, &state, &opts));
            assert!(
                pled_harness_render::display_width(&text) <= width,
                "{width}: {text}"
            );
            let has = |piece: &str| text.contains(piece);
            let ladder = [
                has("182k tok"),
                has("git-sync"),
                has("$0.84"),
                has("  dev  "),
                has("ctx"),
            ];
            for pair in ladder.windows(2) {
                assert!(!pair[0] || pair[1], "{width}: {text}");
            }
            if width >= 110 {
                assert_eq!(ladder, [true; 5], "{width}: {text}");
            }
        }
    }
}

#[test]
fn compact_counts_and_spans_read_at_a_glance() {
    use crate::ui::footer_status::{compact_tokens, session_span};
    assert_eq!(compact_tokens(842), "842");
    assert_eq!(compact_tokens(9_000), "9k");
    assert_eq!(compact_tokens(9_140), "9.1k");
    assert_eq!(compact_tokens(182_400), "182k");
    assert_eq!(compact_tokens(1_000_000), "1M");
    assert_eq!(compact_tokens(1_250_000), "1.2M");
    assert_eq!(session_span(42_000), "42s");
    assert_eq!(session_span(14 * 60_000 + 30_000), "14m");
    assert_eq!(session_span(2 * 3_600_000 + 5 * 60_000), "2h05m");
}

/// B27: the hints used to spell the default keys whatever `/keys` said. The
/// hint row's right side is `<search key> search · <picker key> models`.
#[test]
fn hints_follow_the_keymap() {
    use crate::binding::{Action, parse_binding};
    let mut state = make_test_state();
    let opts = RenderOptions::new(160, false);
    state
        .keymap
        .set_binding(Action::CycleMode, parse_binding("alt+m").unwrap());
    state
        .keymap
        .set_binding(Action::Menu, parse_binding("ctrl+o").unwrap());
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(row2.contains("(alt+m to cycle)"), "row2 was: {row2}");
    assert!(!row2.contains("shift+tab"), "row2 was: {row2}");
    assert!(
        row2.ends_with("ctrl+o search · alt+p models"),
        "row2 was: {row2}"
    );
    // The picker's chord is the keymap's too, and drops out when unbound.
    state
        .keymap
        .set_binding(Action::ModelPicker, parse_binding("alt+o").unwrap());
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(row2.ends_with("search · alt+o models"), "row2 was: {row2}");
    state.keymap.set_bindings(Action::ModelPicker, Vec::new());
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(row2.ends_with("ctrl+o search"), "row2 was: {row2}");

    // An unbound action drops out instead of naming a dead key.
    state.keymap.set_bindings(Action::CycleMode, Vec::new());
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(!row2.contains("to cycle"), "row2 was: {row2}");

    state
        .keymap
        .set_binding(Action::FollowAgent, parse_binding("alt+y").unwrap());
    state.keymap.set_bindings(Action::Submit, Vec::new());
    assert_eq!(
        key_hints(
            &state,
            &[
                (
                    Action::Submit,
                    pled_harness_i18n::key!("tui-footer-verb-open")
                ),
                (
                    Action::FollowAgent,
                    pled_harness_i18n::key!("tui-footer-verb-follow")
                ),
                (
                    Action::Cancel,
                    pled_harness_i18n::key!("tui-footer-verb-clear")
                ),
            ]
        ),
        "alt+y follow · esc clear"
    );
}

/// The slot digits only show once another session is open.
#[test]
fn the_hint_row_lists_slots_only_beside_another_session() {
    let mut state = make_test_state();
    let opts = RenderOptions::new(160, false);
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(!row2.contains("[1]"), "row2 was: {row2}");
    state.slots[1] = Some(crate::state::SessionSlot {
        id: pled_harness_types::SessionId::new("ses_other"),
        title: "other".to_string(),
        turns: 0,
        context_tokens: 0,
        agents_count: 0,
        tasks_count: 0,
        status: pled_harness_types::SessionStatusKind::Idle,
    });
    let row2 = line_text(&render_row2(160, &state, &opts));
    assert!(row2.contains("[1]2"), "row2 was: {row2}");
}

#[test]
fn test_footer_render_plugin_status() {
    let mut state = make_test_state();
    let opts = RenderOptions::new(120, false);

    // 1. Without plugin_status
    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(!row1_text.contains("git-sync"));

    let row2 = render_row2(120, &state, &opts);
    let row2_text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(!row2_text.contains("git-sync"));

    // 2. With plugin_status
    state.plugin_status = Some(("git".into(), "git-sync: rebasing".into()));

    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    // The plugin status is the left group's last segment.
    assert!(
        row1_text.contains("git-sync: rebasing"),
        "row1_text was: {row1_text}"
    );
    assert!(!row1_text.contains("BUILD"), "row1_text was: {row1_text}");

    let row2 = render_row2(120, &state, &opts);
    let row2_text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    // Chevrons + permission line followed by " · git-sync: rebasing"
    assert!(
        row2_text.contains(" · git-sync: rebasing"),
        "row2_text was: {row2_text}"
    );
    assert!(row2_text.contains("ask before edits and commands"));
}

#[test]
fn test_footer_select_agent_shows_main_and_subagents() {
    let mut state = make_test_state();
    let opts = RenderOptions::new(120, false);
    let main_agent = AgentInfo {
        id: AgentId::main(),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Thinking,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    };
    let sub1 = AgentInfo {
        id: AgentId::new("sub_1"),
        name: "waiter-1".into(),
        kind: AgentKind::Sub,
        status: AgentStatus::RunningTool,
        activity: None,
        started_at_ms: 1000,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    };
    let sub2 = AgentInfo {
        id: AgentId::new("sub_2"),
        name: "waiter-2".into(),
        kind: AgentKind::Sub,
        status: AgentStatus::RunningTool,
        activity: None,
        started_at_ms: 2000,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    };
    state.rail.upsert_agent(main_agent);
    state.rail.upsert_agent(sub1);
    state.rail.upsert_agent(sub2);

    // 1. Select main (index 0)
    state.focus = Focus::SelectAgent { index: 0 };
    let row2 = render_row2(120, &state, &opts);
    let text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(text.contains("main 1/3"), "text was: {text}");
    assert!(
        text.contains("enter open · alt+b follow · esc clear"),
        "text was: {text}"
    );

    // 2. Select waiter-1 (index 1)
    state.focus = Focus::SelectAgent { index: 1 };
    let row2 = render_row2(120, &state, &opts);
    let text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(text.contains("waiter-1 2/3"), "text was: {text}");
    assert!(
        text.contains("enter open · alt+b follow · esc clear"),
        "text was: {text}"
    );

    // 3. Panel with follow = true: hint shows alt+b release
    state.focus = Focus::Panel {
        target: PanelTarget::Agent(AgentId::new("sub_1")),
        follow: true,
        follow_paused: false,
    };
    let row2 = render_row2(120, &state, &opts);
    let text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(
        text.contains("pgup pause · alt+b release"),
        "text was: {text}"
    );

    // 4. Panel with follow = false: hint shows alt+b follow
    state.focus = Focus::Panel {
        target: PanelTarget::Agent(AgentId::new("sub_1")),
        follow: false,
        follow_paused: false,
    };
    let row2 = render_row2(120, &state, &opts);
    let text: String = row2.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(
        text.contains("esc back · alt+b follow · s stop"),
        "text was: {text}"
    );
}

#[test]
fn test_footer_vim_mode_badges() {
    let mut state = make_test_state();
    let opts = RenderOptions::new(120, false);

    // With vim = false, no badge is present
    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(!row1_text.contains("NOR"));
    assert!(!row1_text.contains("INS"));
    assert!(!row1_text.contains("VIS"));

    // Enable vim mode
    state.config.ui.vim = true;

    // Normal mode badge
    state.vim.mode = crate::state::vim::VimMode::Normal;
    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(row1_text.contains("NOR"), "row1_text was: {row1_text}");
    assert!(!row1_text.contains("INS"));

    // Insert mode badge
    state.vim.mode = crate::state::vim::VimMode::Insert;
    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(row1_text.contains("INS"), "row1_text was: {row1_text}");
    assert!(!row1_text.contains("NOR"));

    // Visual mode badge
    state.vim.mode = crate::state::vim::VimMode::Visual;
    let row1 = render_row1(120, &state, &opts);
    let row1_text: String = row1.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(row1_text.contains("VIS"), "row1_text was: {row1_text}");
    assert!(!row1_text.contains("NOR"));
}

#[test]
fn task_panel_footer_names_task_actions() {
    let mut state = make_test_state();
    state.focus = Focus::Panel {
        target: PanelTarget::Task(pled_harness_types::TaskId::new("task-1")),
        follow: false,
        follow_paused: false,
    };
    let opts = RenderOptions::new(120, false);
    let text: String = render_row2(120, &state, &opts)
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("esc back · pgup scroll · k kill"), "{text}");
}

#[test]
fn completed_main_agent_is_not_counted_as_a_subagent() {
    let mut state = make_test_state();
    state.rail.show_session_stats = true;
    state.rail.usage.turns = 1;
    state.rail.usage.last_activity_ms = 1;
    state.rail.agents.push(AgentInfo {
        id: AgentId::main(),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Finished,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: Some(1),
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    });
    state.rail.agents.push(AgentInfo {
        id: AgentId::new("sub-1"),
        name: "sub".into(),
        kind: AgentKind::Sub,
        status: AgentStatus::Finished,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: Some(1),
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("p", "m"),
        effort: Effort::High,
        parent: Some(AgentId::main()),
        summary: None,
        error: None,
    });
    let opts = RenderOptions::new(120, false);
    let text: String = render_row2(120, &state, &opts)
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("1 agent done"), "{text}");
    assert!(!text.contains("2 agents done"), "{text}");
}

#[test]
fn slots_spans_color_by_status() {
    use pled_harness_types::SessionStatusKind as Kind;

    let mut state = make_test_state();
    let opts = RenderOptions::new(120, false);
    let slot = |id: &str, status| crate::state::SessionSlot {
        id: pled_harness_types::SessionId::new(id),
        title: id.to_string(),
        turns: 0,
        context_tokens: 0,
        agents_count: 0,
        tasks_count: 0,
        status,
    };
    state.slots[1] = Some(slot("ses_w", Kind::Working));
    state.slots[2] = Some(slot("ses_n", Kind::NeedsInput));
    state.slots[3] = Some(slot("ses_d", Kind::Done));
    state.slots[4] = Some(slot("ses_i", Kind::Idle));

    // Lit pulse phase (anim_frame 0): NeedsInput reads as accent.
    let spans = render_slots_spans(&state, &opts);
    assert_eq!(spans[0].content, "[1]");
    assert_eq!(spans[0].style, opts.theme.accent, "active slot");
    assert_eq!(spans[1].style, opts.theme.green, "working");
    assert_eq!(spans[2].style, opts.theme.accent, "needs_input lit");
    assert_eq!(spans[3].style, opts.theme.cyan, "done");
    assert_eq!(spans[4].style, opts.theme.faint, "idle");
    assert_eq!(spans[8].content, "·");
    assert_eq!(spans[8].style, opts.theme.faint, "empty");

    // Unlit pulse phase: NeedsInput dims, the rest hold their color.
    state.anim_frame = crate::state::PULSE_FRAMES / 2;
    let spans = render_slots_spans(&state, &opts);
    assert_ne!(spans[2].style, opts.theme.accent, "needs_input dimmed");
    assert_eq!(spans[1].style, opts.theme.green, "working stays put");
    assert_eq!(spans[3].style, opts.theme.cyan, "done stays put");
}

#[test]
fn active_slot_blinks_when_input_is_pending() {
    use pled_harness_types::SessionStatusKind as Kind;

    let mut state = make_test_state();
    let opts = RenderOptions::new(120, false);
    state.turn_active = true;
    let question = pled_harness_types::Question::new(
        pled_harness_types::QuestionId::generate(),
        pled_harness_types::QuestionOrigin::new(
            pled_harness_types::AgentId::main(),
            "main",
            pled_harness_types::CallId::new("call_1"),
        ),
        "pick",
        "which?",
        vec![
            pled_harness_types::QuestionOption::new("a", ""),
            pled_harness_types::QuestionOption::new("b", ""),
        ],
        false,
        1,
    )
    .unwrap();
    state.apply_event(
        1,
        pled_harness_types::Event::QuestionAsked(question),
        std::time::Instant::now(),
    );
    assert_eq!(state.active_slot_status(), Kind::NeedsInput);

    // Lit phase: the active badge takes the blinking accent.
    let spans = render_slots_spans(&state, &opts);
    assert_eq!(spans[0].content, "[1]");
    assert_eq!(spans[0].style, opts.theme.accent);

    // Unlit phase: it dims instead of holding accent.
    state.anim_frame = crate::state::PULSE_FRAMES / 2;
    let spans = render_slots_spans(&state, &opts);
    assert_ne!(spans[0].style, opts.theme.accent);
}

/// A session on `p/<model>` whose catalog entry offers `efforts`.
fn footer_state(model: &str, efforts: &[Effort]) -> AppState {
    let mut state = make_test_state();
    let route = ModelRoute::new("p", model);
    if let Some(meta) = state.meta.as_mut() {
        meta.model = route.clone();
        meta.effort = Effort::High;
    }
    state.models = vec![pled_harness_types::ModelInfo {
        route,
        display_name: model.to_string(),
        context_window: None,
        supports_reasoning: !efforts.is_empty(),
        supports_vision: false,
        supported_efforts: Some(efforts.to_vec()),
        pricing: None,
        ..Default::default()
    }];
    state
}

#[test]
fn footer_hides_the_effort_for_a_model_without_reasoning_control() {
    let opts = RenderOptions::new(120, false);
    let state = footer_state("plain", &[]);
    for width in [120usize, 20] {
        let row1 = line_text(&render_row1(width, &state, &opts));
        assert!(!row1.contains("high"), "row1 was: {row1}");
    }
}

#[test]
fn footer_shows_the_effort_when_the_model_supports_one() {
    let opts = RenderOptions::new(120, false);
    let state = footer_state("thinker", &[Effort::Low, Effort::High]);
    let row1 = line_text(&render_row1(120, &state, &opts));
    assert!(row1.contains("high"), "row1 was: {row1}");
}

#[test]
fn footer_keeps_the_effort_when_the_levels_are_unknown() {
    let opts = RenderOptions::new(120, false);
    let mut state = footer_state("unknown", &[Effort::Low]);
    // Reasoning, levels unknown: every level is selectable, nothing to hide.
    state.models[0].supported_efforts = None;
    let row1 = line_text(&render_row1(120, &state, &opts));
    assert!(row1.contains("high"), "row1 was: {row1}");

    // Reasoning off: no effort, whatever the levels say.
    state.models[0].supports_reasoning = false;
    let row1 = line_text(&render_row1(120, &state, &opts));
    assert!(!row1.contains("high"), "row1 was: {row1}");

    // A route the catalog does not know keeps it.
    state.models.clear();
    let row1 = line_text(&render_row1(120, &state, &opts));
    assert!(row1.contains("high"), "row1 was: {row1}");
}

/// `mockMain` row 38: the double-Esc hint owns the left side; the picker
/// keys stay on the right.
#[test]
fn the_double_esc_hint_is_the_mockup_row() {
    use crate::keys_stop::EscStop;
    let mut state = make_test_state();
    let now = std::time::Instant::now();
    let opts = opts_truecolor(87);
    state.esc_stop = Some(EscStop::Armed { at: now });
    let row = render_row2(87, &state, &opts);
    let text = line_text(&row);
    assert!(
        text.starts_with(" esc  again to stop the turn   ctrl+c stop all"),
        "{text:?}"
    );
    assert!(text.ends_with("models"), "{text:?}");
    assert_eq!(pled_harness_render::display_width(&text), 87);
    let theme = &opts.theme;
    assert_eq!(row.spans[0].style.bg, theme.yellow.fg);
    assert_eq!(row.spans[0].style.fg, theme.on_accent.fg);
    assert!(row.spans[0].style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(row.spans[1].style, theme.yellow);
    assert_eq!(row.spans[2].style, theme.dim);
    assert_eq!(row.spans[3].style, theme.faint);

    // The escalation step says what the next Esc does.
    state.esc_stop = Some(EscStop::ArmedAll { at: now });
    let text = line_text(&render_row2(87, &state, &opts));
    assert!(text.starts_with(" esc  again to stop all"), "{text:?}");

    // After the stop, and with nothing held, the row is the ordinary one.
    for held in [Some(EscStop::Stopped { at: now }), None] {
        state.esc_stop = held;
        let text = line_text(&render_row2(87, &state, &opts));
        assert!(!text.contains("again to stop"), "{text:?}");
    }

    // Mono: no yellow to fill, reversed video carries the chip.
    let mono = opts_mono(87);
    state.esc_stop = Some(EscStop::Armed { at: now });
    let row = render_row2(87, &state, &mono);
    assert!(row.spans[0].style.add_modifier.contains(Modifier::REVERSED));
}

#[test]
fn the_idle_row_carries_the_sandbox_notice_until_the_prompt_is_denied() {
    use pled_harness_types::{NetworkPolicy, SandboxConsentRequest, SandboxMode, SandboxStatus};

    let mut state = make_test_state();
    let opts = RenderOptions::new(200, false);
    let row = |state: &AppState| line_text(&render_row2(200, state, &opts));
    assert!(!row(&state).contains("sandbox"));

    state.core.sandbox_status = Some(Box::new(SandboxStatus {
        mode: SandboxMode::Default,
        network: NetworkPolicy::Full,
        project_root: "/p".into(),
        pending_consent: Some(SandboxConsentRequest {
            project_root: "/p".into(),
            file: "/p/.pled/sandbox.toml".into(),
            sha256: "abc".into(),
            allow_read: vec![],
            allow_write: vec!["/w".into()],
            network_allow: vec![],
        }),
        consent_approved: false,
        degraded: None,
        warnings: vec![],
    }));
    assert!(row(&state).contains("/sandbox approve | /sandbox deny"));

    state.core.sandbox_dismissed = Some("abc".into());
    assert!(!row(&state).contains("sandbox"));
}
