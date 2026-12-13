use clap::Parser;

use super::{is_windowless_start, secret_line};
use crate::cli::Cli;

#[test]
fn secret_input_edits_unicode_and_never_accepts_a_cancelled_or_partial_password() {
    assert_eq!(
        secret_line("aπ\u{7f}é\u{8} b\r".as_bytes())
            .unwrap()
            .as_deref(),
        Some("a b")
    );
    assert_eq!(
        secret_line(" π \n".as_bytes()).unwrap().as_deref(),
        Some(" π ")
    );
    for cancelled in ["partial", "partial\x03", "partial\x04", "partial\x1b"] {
        assert_eq!(secret_line(cancelled.as_bytes()).unwrap(), None);
    }
    assert!(secret_line(&b"bad\xff\n"[..]).is_err());
}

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
        &["pled", "run", "hi"][..],
        &["pled", "sessions", "list"],
        &["pled", "daemon", "status"],
        &["pled", "service", "status"],
    ] {
        assert!(!windowless(args, true), "{args:?}");
    }
}
