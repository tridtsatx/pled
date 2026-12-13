//! Which session the interactive launch (GUI and TUI) attaches at startup.

use std::path::PathBuf;

use clap::Parser;
use pled_harness_types::{Attach, Effort, Mode, ModelRoute};

use super::super::{Cli, build_attach, override_requests};

/// The attach the no-subcommand launch (the GUI) hands to `prepare_interactive`.
fn gui_attach(argv: &[&str]) -> Attach {
    let cli = Cli::try_parse_from(argv).expect("argv parses");
    build_attach(
        cli.session,
        cli.continue_latest,
        PathBuf::from("/work/proj"),
        Some(ModelRoute::new("prov", "model")),
        Some(Effort::High),
        Some(Mode::Plan),
    )
}

#[test]
fn launch_without_continue_always_starts_a_new_session() {
    assert_eq!(
        gui_attach(&["pled"]),
        Attach::New {
            cwd: PathBuf::from("/work/proj"),
            model: Some(ModelRoute::new("prov", "model")),
            effort: Some(Effort::High),
            mode: Some(Mode::Plan),
        }
    );
}

#[test]
fn launch_with_continue_attaches_the_latest_session_of_the_directory() {
    let expected = Attach::Latest {
        cwd: PathBuf::from("/work/proj"),
    };
    assert_eq!(gui_attach(&["pled", "-c"]), expected);
    assert_eq!(gui_attach(&["pled", "--continue"]), expected);
}

#[test]
fn continue_asks_the_daemon_for_latest_and_never_names_a_remembered_session() {
    // `Latest` is resolved by the daemon: the newest session of the directory, or a
    // new one when there is none. The client holds no session id of its own.
    let attach = gui_attach(&["pled", "-c"]);
    assert!(matches!(attach, Attach::Latest { .. }));
    assert!(
        override_requests(&attach, None, None, None).is_empty(),
        "no flags, nothing to re-apply to the continued session"
    );
}

#[test]
fn an_explicit_session_id_is_still_resumed() {
    assert!(matches!(
        gui_attach(&["pled", "-s", "pled-1234"]),
        Attach::Resume { .. }
    ));
}
