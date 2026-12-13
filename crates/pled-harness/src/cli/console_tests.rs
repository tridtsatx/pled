use clap::Parser;

use super::is_windowless_start;
use crate::cli::Cli;

fn windowless(args: &[&str], gui_build: bool) -> bool {
    let cli = Cli::try_parse_from(args).expect("args parse");
    is_windowless_start(&cli, gui_build)
}

#[test]
fn the_gui_starts_drop_the_console() {
    assert!(windowless(&["pled"], true));
    assert!(windowless(&["pled", "-s", "abc"], true));
    assert!(windowless(&["pled", "--remote"], true));
    assert!(windowless(&["pled", "open-url", "pled://pair/1/x"], true));
}

#[test]
fn a_build_without_the_gui_keeps_it() {
    assert!(!windowless(&["pled"], false));
    assert!(!windowless(&["pled", "open-url", "pled://pair/1/x"], false));
}

#[test]
fn only_a_detached_serve_drops_it_in_any_build() {
    assert!(windowless(&["pled", "serve", "--detach"], false));
    assert!(windowless(&["pled", "serve", "--detach"], true));
    assert!(!windowless(&["pled", "serve"], true));
}

#[test]
fn terminal_commands_keep_it() {
    for args in [
        &["pled", "tui"][..],
        &["pled", "run", "hi"],
        &["pled", "sessions", "list"],
        &["pled", "daemon", "status"],
        &["pled", "service", "status"],
    ] {
        assert!(!windowless(args, true), "{args:?}");
    }
}
