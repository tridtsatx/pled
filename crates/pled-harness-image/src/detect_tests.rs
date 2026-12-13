use std::collections::HashMap;

use super::*;

fn make_env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = vars
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    move |k| map.get(k).cloned()
}

#[test]
fn test_detect_kitty_term() {
    let env = make_env(&[("TERM", "xterm-kitty")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
}

#[test]
fn test_detect_kitty_window_id() {
    let env = make_env(&[("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "1")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
}

#[test]
fn test_detect_ghostty() {
    let env = make_env(&[("TERM_PROGRAM", "ghostty")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
}

/// WezTerm has kitty graphics but no Unicode placeholders: the transcript
/// takes its iTerm2 protocol instead.
#[test]
fn test_detect_wezterm_takes_iterm2() {
    let env = make_env(&[("TERM_PROGRAM", "WezTerm")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Iterm2);
    let env = make_env(&[("TERM", "xterm-256color"), ("WEZTERM_PANE", "0")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Iterm2);
}

#[test]
fn test_detect_ghostty_by_resources_or_term() {
    let env = make_env(&[("GHOSTTY_RESOURCES_DIR", "/usr/share/ghostty")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
    let env = make_env(&[("TERM", "xterm-ghostty")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
}

/// The user's terminal: foot, no multiplexer.
#[test]
fn test_detect_foot_is_sixel() {
    let env = make_env(&[("TERM", "foot"), ("COLORTERM", "truecolor")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Sixel);
}

/// Inside tmux/screen/zellij the outer terminal's variables leak in, but the
/// escapes would not reach it: half blocks, whatever the outer terminal is.
#[test]
fn test_multiplexers_fall_back_to_half_blocks() {
    for (var, value) in [
        ("TMUX", "/tmp/tmux-1000/default,1,0"),
        ("STY", "1.pts"),
        ("ZELLIJ", "0"),
    ] {
        let vars = [("TERM", "foot"), ("KITTY_WINDOW_ID", "1"), (var, value)];
        let env = make_env(&vars);
        assert_eq!(detect_from(&env), GraphicsProtocol::HalfBlocks, "{var}");
    }
    let empty_tmux = make_env(&[("TERM", "foot"), ("TMUX", "")]);
    assert_eq!(detect_from(&empty_tmux), GraphicsProtocol::Sixel);
}

#[test]
fn test_setting_overrides_detection() {
    let detected = GraphicsProtocol::Sixel;
    assert_eq!(
        GraphicsProtocol::from_setting("auto", detected),
        Some(detected)
    );
    assert_eq!(GraphicsProtocol::from_setting("off", detected), None);
    assert_eq!(
        GraphicsProtocol::from_setting("bogus", detected),
        Some(detected)
    );
    for proto in [
        GraphicsProtocol::Kitty,
        GraphicsProtocol::Iterm2,
        GraphicsProtocol::Sixel,
        GraphicsProtocol::HalfBlocks,
    ] {
        assert_eq!(
            GraphicsProtocol::from_setting(proto.as_str(), detected),
            Some(proto)
        );
    }
}

#[test]
fn test_detect_iterm2() {
    let env = make_env(&[("TERM_PROGRAM", "iTerm.app")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Iterm2);
}

#[test]
fn test_detect_sixel_foot() {
    let env = make_env(&[("TERM", "foot")]);
    assert!(is_sixel_env(&env));
    assert_eq!(detect_from(&env), GraphicsProtocol::Sixel);

    let env_extra = make_env(&[("TERM", "foot-extra")]);
    assert!(is_sixel_env(&env_extra));
    assert_eq!(detect_from(&env_extra), GraphicsProtocol::Sixel);
}

#[test]
fn test_detect_sixel_mlterm() {
    let env = make_env(&[("TERM", "mlterm")]);
    assert!(is_sixel_env(&env));
    assert_eq!(detect_from(&env), GraphicsProtocol::Sixel);
}

#[test]
fn test_detect_sixel_xterm_colorterm_sixel() {
    let env = make_env(&[("TERM", "xterm-256color"), ("COLORTERM", "sixel")]);
    assert!(is_sixel_env(&env));
    assert_eq!(detect_from(&env), GraphicsProtocol::Sixel);

    // xterm without COLORTERM=sixel is not sixel
    let env_no_sixel = make_env(&[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")]);
    assert!(!is_sixel_env(&env_no_sixel));
    assert_eq!(detect_from(&env_no_sixel), GraphicsProtocol::HalfBlocks);
}

#[test]
fn test_detect_fallback_halfblocks() {
    let empty_env = make_env(&[]);
    assert_eq!(detect_from(&empty_env), GraphicsProtocol::HalfBlocks);

    let alacritty_env = make_env(&[("TERM", "alacritty")]);
    assert_eq!(detect_from(&alacritty_env), GraphicsProtocol::HalfBlocks);

    let dumb_env = make_env(&[("TERM", "dumb")]);
    assert_eq!(detect_from(&dumb_env), GraphicsProtocol::HalfBlocks);
}

#[test]
fn test_priority_order() {
    // Kitty takes priority over sixel or iterm
    let env = make_env(&[("TERM", "xterm-kitty"), ("TERM_PROGRAM", "iTerm.app")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);

    // foot started from a Ghostty shell: TERM is foot's own, TERM_PROGRAM
    // was inherited.
    let env_ghostty_foot = make_env(&[("TERM_PROGRAM", "ghostty"), ("TERM", "foot")]);
    assert_eq!(detect_from(&env_ghostty_foot), GraphicsProtocol::Sixel);
}

/// The terminal's own TERM wins over the program variables every child shell
/// inherits: foot launched from kitty or WezTerm must not get kitty
/// placeholders (missing-glyph boxes) or iTerm2 escapes (nothing at all).
#[test]
fn test_an_unambiguous_term_beats_inherited_variables() {
    for (var, value) in [
        ("KITTY_WINDOW_ID", "1"),
        ("GHOSTTY_RESOURCES_DIR", "/usr/share/ghostty"),
        ("WEZTERM_PANE", "0"),
        ("ITERM_SESSION_ID", "w0t0p0"),
        ("TERM_PROGRAM", "WezTerm"),
        ("TERM_PROGRAM", "iTerm.app"),
    ] {
        let vars = [("TERM", "foot"), (var, value)];
        let env = make_env(&vars);
        assert_eq!(detect_from(&env), GraphicsProtocol::Sixel, "foot + {var}");
        let vars = [("TERM", "mlterm"), (var, value)];
        let env = make_env(&vars);
        assert_eq!(detect_from(&env), GraphicsProtocol::Sixel, "mlterm + {var}");
    }
    // kitty started from a WezTerm shell.
    let env = make_env(&[("TERM", "xterm-kitty"), ("WEZTERM_PANE", "0")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
    let env = make_env(&[("TERM", "xterm-ghostty"), ("TERM_PROGRAM", "WezTerm")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
    // An ambiguous TERM falls through to the program variables.
    let env = make_env(&[("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "1")]);
    assert_eq!(detect_from(&env), GraphicsProtocol::Kitty);
}

#[test]
fn test_multiplexer_detection() {
    assert!(in_multiplexer_from(&make_env(&[("TMUX", "/tmp/t,1,0")])));
    assert!(in_multiplexer_from(&make_env(&[("ZELLIJ", "0")])));
    assert!(!in_multiplexer_from(&make_env(&[("TMUX", "")])));
    assert!(!in_multiplexer_from(&make_env(&[("TERM", "foot")])));
}
