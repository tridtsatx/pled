use std::time::Instant;

use pled_harness_types::config::{Config, NotifyMode, UiConfig};
use pled_harness_types::{AgentId, Event, ProviderWait, TurnStop};

use super::*;
use crate::state::activity::Phase;

fn ui(notify: NotifyMode) -> UiConfig {
    UiConfig {
        notify,
        terminal_title: false,
        ..UiConfig::default()
    }
}

fn away() -> Attention {
    let mut attention = Attention::default();
    attention.set_focused(false);
    attention
}

fn text(bytes: Option<Vec<u8>>) -> String {
    String::from_utf8(bytes.unwrap_or_default()).expect("utf-8")
}

#[test]
fn a_focused_window_is_never_rung() {
    let mut attention = Attention::default();
    attention.alert(AlertKind::TurnEnded, "Turn finished");
    assert!(!attention.has_pending());
    assert_eq!(
        attention.take_output(&ui(NotifyMode::Osc777), None, "t"),
        None
    );
}

#[test]
fn each_kind_rings_once_until_the_user_comes_back() {
    let mut attention = away();
    attention.alert(AlertKind::Permission, "Permission needed: a");
    attention.alert(AlertKind::Permission, "Permission needed: b");
    attention.alert(AlertKind::Question, "Question: q");
    let out = text(attention.take_output(&ui(NotifyMode::Bell), None, "t"));
    assert_eq!(out, "\x07\x07", "one bell per kind, not per prompt");

    attention.alert(AlertKind::Permission, "Permission needed: c");
    assert!(!attention.has_pending(), "still away: already rung");

    attention.set_focused(true);
    attention.set_focused(false);
    attention.alert(AlertKind::Permission, "Permission needed: d");
    assert!(attention.has_pending(), "re-armed by the visit");
}

#[test]
fn modes_pick_their_escape_and_always_ring_the_bell() {
    let cases = [
        (
            NotifyMode::Osc777,
            "\x1b]777;notify;pled · fix, login;Turn finished\x1b\\\x07",
        ),
        (
            NotifyMode::Osc9,
            "\x1b]9;pled · fix; login: Turn finished\x1b\\\x07",
        ),
        (NotifyMode::Bell, "\x07"),
        (NotifyMode::Off, ""),
    ];
    for (mode, expected) in cases {
        let mut attention = away();
        attention.alert(AlertKind::TurnEnded, "Turn finished");
        let out = text(attention.take_output(&ui(mode), Some("fix; login"), "t"));
        assert_eq!(out, expected, "{mode:?}");
    }
}

#[test]
fn auto_follows_the_terminal_and_kitty_gets_its_own_protocol() {
    let mut attention = away();
    attention.identity.auto = Some(Osc::Osc99);
    attention.alert(AlertKind::Question, "Question: which?");
    let out = text(attention.take_output(&ui(NotifyMode::Auto), None, "t"));
    assert_eq!(
        out,
        "\x1b]99;i=pled:d=0;pled\x1b\\\x1b]99;i=pled:p=body;Question: which?\x1b\\\x07"
    );

    // An unknown terminal under auto: the bell alone.
    let mut attention = away();
    attention.alert(AlertKind::Question, "Question: which?");
    assert_eq!(
        text(attention.take_output(&ui(NotifyMode::Auto), None, "t")),
        "\x07"
    );
}

#[test]
fn inside_tmux_the_notification_is_wrapped_and_the_bell_is_not() {
    let mut attention = away();
    attention.identity.tmux = true;
    attention.alert(AlertKind::TurnEnded, "done");
    let out = text(attention.take_output(&ui(NotifyMode::Osc9), None, "t"));
    assert_eq!(out, "\x1bPtmux;\x1b\x1b]9;pled: done\x1b\x1b\\\x1b\\\x07");
}

#[test]
fn text_cannot_break_out_of_the_escape() {
    let mut attention = away();
    attention.alert(AlertKind::Permission, "Bash: echo \x1b]2;pwned\x07 done\n");
    let out = text(attention.take_output(&ui(NotifyMode::Osc9), Some("a\x1bb"), "t"));
    assert_eq!(
        out,
        "\x1b]9;pled · a b: Bash: echo  ]2;pwned  done \x1b\\\x07"
    );
}

#[test]
fn the_title_is_written_on_change_only() {
    let config = UiConfig::default();
    let mut attention = Attention::default();
    assert_eq!(
        text(attention.take_output(&config, None, "pled · x · ●")),
        "\x1b]2;pled · x · ●\x1b\\"
    );
    assert_eq!(attention.take_output(&config, None, "pled · x · ●"), None);
    assert!(
        attention
            .take_output(&config, None, "pled · x · ✓")
            .is_some()
    );

    // Off writes nothing; back on, the title is sent again at once.
    let off = UiConfig {
        terminal_title: false,
        ..UiConfig::default()
    };
    assert_eq!(attention.take_output(&off, None, "pled · x · ✓"), None);
    assert!(
        attention
            .take_output(&config, None, "pled · x · ✓")
            .is_some()
    );
}

#[test]
fn a_short_or_stopped_turn_does_not_notify() {
    assert_eq!(turn_alert(&TurnStop::Completed, Some(3_000), 10), None);
    assert_eq!(
        turn_alert(&TurnStop::Completed, Some(10_000), 10).as_deref(),
        Some("Turn finished")
    );
    assert_eq!(
        turn_alert(&TurnStop::Completed, None, 10).as_deref(),
        Some("Turn finished"),
        "attached mid-turn: length unknown"
    );
    assert_eq!(turn_alert(&TurnStop::Interrupted, Some(60_000), 10), None);
    assert_eq!(
        turn_alert(
            &TurnStop::Failed {
                message: "boom".into()
            },
            Some(60_000),
            0
        )
        .as_deref(),
        Some("Turn failed: boom")
    );
}

#[test]
fn terminals_are_recognised_from_their_environment() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        TermIdentity::from_env(move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        })
    };
    assert_eq!(env(&[("TERM", "foot")]).auto, Some(Osc::Osc777));
    assert_eq!(env(&[("TERM", "foot-extra")]).auto, Some(Osc::Osc777));
    assert_eq!(env(&[("TERM", "xterm-kitty")]).auto, Some(Osc::Osc99));
    assert_eq!(env(&[("TERM_PROGRAM", "iTerm.app")]).auto, Some(Osc::Osc9));
    assert_eq!(env(&[("TERM", "xterm-256color")]).auto, None);
    let tmux = env(&[("TERM", "tmux-256color"), ("TMUX", "/tmp/tmux-1/default")]);
    assert!(tmux.tmux);
}

#[test]
fn the_window_title_follows_the_session_state() {
    let mut state = crate::state::AppState::new(Config::default(), "1".into(), 80, 24);
    assert_eq!(window_title(&state), "pled · ✓");
    state.turn_active = true;
    assert!(window_title(&state).ends_with(" · ●"));
    state.apply_event(
        1,
        Event::PermissionRequested(pled_harness_types::PermissionRequest {
            id: pled_harness_types::PermissionId::new("perm_1"),
            agent: AgentId::main(),
            agent_name: "main".into(),
            call_id: pled_harness_types::CallId::new("call_1"),
            tool: "bash".into(),
            title: "Bash: ls".into(),
            detail: String::new(),
            risk: None,
            created_at_ms: 1,
            project_rule: None,
        }),
        Instant::now(),
    );
    assert!(
        window_title(&state).ends_with(" · ?"),
        "{}",
        window_title(&state)
    );
}

#[test]
fn a_permission_while_away_rings_through_the_event_fold() {
    let mut state = crate::state::AppState::new(Config::default(), "1".into(), 80, 24);
    state.config.ui.notify = NotifyMode::Bell;
    state.attention.set_focused(false);
    state.apply_event(
        1,
        Event::PermissionRequested(pled_harness_types::PermissionRequest {
            id: pled_harness_types::PermissionId::new("perm_1"),
            agent: AgentId::main(),
            agent_name: "main".into(),
            call_id: pled_harness_types::CallId::new("call_1"),
            tool: "bash".into(),
            title: "Bash: ls".into(),
            detail: String::new(),
            risk: None,
            created_at_ms: 1,
            project_rule: None,
        }),
        Instant::now(),
    );
    let out = state
        .attention
        .take_output(&ui(NotifyMode::Bell), None, "t")
        .expect("rung");
    assert_eq!(out, b"\x07");
}

#[test]
fn a_provider_wait_takes_the_activity_line_until_it_clears() {
    let mut state = crate::state::AppState::new(Config::default(), "1".into(), 80, 24);
    state.turn_active = true;
    assert_eq!(state.current_phase(), Some(Phase::Thinking));
    let until = pled_harness_types::time::now_ms() + 12_000;
    state.apply_event(
        1,
        Event::ProviderWait {
            agent: AgentId::main(),
            wait: Some(ProviderWait::Retrying {
                attempt: 2,
                max: 5,
                until_ms: until,
                reason: "429".into(),
            }),
        },
        Instant::now(),
    );
    let Some(Phase::Waiting(wait)) = state.current_phase() else {
        panic!("expected a wait, got {:?}", state.current_phase());
    };
    let glyphs = pled_harness_render::Glyphs::new(false);
    let label = Phase::Waiting(wait.clone()).label(0, &glyphs);
    assert!(
        label == "retrying in 12s · attempt 2/5 (429)"
            || label == "retrying in 11s · attempt 2/5 (429)",
        "{label}"
    );
    // The phase's own age counts it down; past the deadline it says now.
    assert_eq!(
        Phase::Waiting(wait).label(20_000, &glyphs),
        "retrying now · attempt 2/5 (429)"
    );

    // A subagent's wait does not touch the main line.
    state.apply_event(
        2,
        Event::ProviderWait {
            agent: AgentId::new("agt_sub"),
            wait: None,
        },
        Instant::now(),
    );
    assert!(matches!(state.current_phase(), Some(Phase::Waiting(_))));

    state.apply_event(
        3,
        Event::ProviderWait {
            agent: AgentId::main(),
            wait: Some(ProviderWait::Queued),
        },
        Instant::now(),
    );
    assert_eq!(
        state
            .current_phase()
            .map(|phase| phase.label(0, &glyphs))
            .as_deref(),
        Some("waiting for provider slot")
    );

    state.apply_event(
        4,
        Event::ProviderWait {
            agent: AgentId::main(),
            wait: None,
        },
        Instant::now(),
    );
    assert_eq!(state.current_phase(), Some(Phase::Thinking));
}
