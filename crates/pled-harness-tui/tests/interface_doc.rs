//! Drift checks for the `pled://docs/interface` doc (served by `read` from
//! `pled-harness-tools`): the slash commands it names are the built-in ones, and
//! every key chord it lists is a default binding of the action named on the
//! same line.

use pled_harness_tui::binding::{Action, Keymap, parse_binding};
use pled_harness_tui::commands::COMMANDS;

const DOC: &str = include_str!("../../pled-harness-tools/src/docs/interface.md");

/// Chords hard-wired in `keys.rs` rather than keymap actions.
const NOT_REBINDABLE: &[&str] = &["ctrl+c", "ctrl+d"];

/// The single-line backticked spans of `line`.
fn spans(line: &str) -> Vec<&str> {
    line.split('`').skip(1).step_by(2).collect()
}

/// Every `/name` in the doc that starts a word (not a path segment or a URL).
fn slash_commands(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices('/') {
        let before = text[..at].chars().next_back();
        if !before.is_none_or(|c| c.is_whitespace() || matches!(c, '`' | '(')) {
            continue;
        }
        let rest = &text[at + 1..];
        let end = rest
            .find(|c: char| {
                !(c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
            })
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if name.starts_with(|c: char| c.is_ascii_lowercase()) {
            out.push(name);
        }
    }
    out
}

fn action_named(name: &str) -> Option<Action> {
    Keymap::action_names()
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, action)| *action)
}

fn looks_like_chord(span: &str) -> bool {
    ["ctrl+", "alt+", "shift+", "super+"]
        .iter()
        .any(|m| span.starts_with(m))
}

#[test]
fn every_slash_command_is_built_in_and_every_built_in_is_listed() {
    let named = slash_commands(DOC);
    for name in &named {
        assert!(
            COMMANDS.iter().any(|c| c.name == *name),
            "/{name} is not in COMMANDS"
        );
    }
    for cmd in COMMANDS {
        assert!(
            named.iter().any(|n| *n == cmd.name),
            "/{} is missing from the doc",
            cmd.name
        );
    }
}

#[test]
fn every_listed_chord_is_a_default_of_its_action() {
    let defaults = Keymap::defaults();
    let mut checked = 0;
    for line in DOC.lines() {
        let spans = spans(line);
        let actions: Vec<Action> = spans.iter().filter_map(|s| action_named(s)).collect();
        if actions.is_empty() {
            for span in spans.iter().filter(|s| looks_like_chord(s)) {
                assert!(
                    NOT_REBINDABLE.contains(span),
                    "`{span}` names no action on its line: {line}"
                );
            }
            continue;
        }
        for span in spans.iter().filter(|s| action_named(s).is_none()) {
            let binding = parse_binding(span)
                .unwrap_or_else(|e| panic!("`{span}` is not a key chord ({e}): {line}"));
            assert!(
                actions
                    .iter()
                    .any(|a| defaults.bindings_for(*a).contains(&binding)),
                "`{span}` is not a default of {actions:?}: {line}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 10, "only {checked} chords checked");
}

#[test]
fn the_checks_catch_drift() {
    assert_eq!(
        slash_commands("run `/model`, (/keys) or /nope; not pled://docs/mode or a/b"),
        ["model", "keys", "nope"]
    );
    let defaults = Keymap::defaults();
    let wrong = parse_binding("alt+b").expect("chord");
    assert!(!defaults.bindings_for(Action::FilesOverlay).contains(&wrong));
}
