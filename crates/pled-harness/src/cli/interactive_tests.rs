//! Which session the desktop app attaches at startup.

use std::path::PathBuf;

use clap::Parser;
use pled_harness_types::{Attach, Effort, Mode, ModelRoute};

use super::super::{Cli, build_attach, override_requests};

#[test]
fn desktop_options_forward_the_prompt_and_apply_mode_to_resumed_sessions() {
    use pled_harness_config::Paths;
    use pled_harness_types::{Config, Request};

    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    for (flags, attach) in [
        (
            &["-c"][..],
            Attach::Latest {
                cwd: std::env::current_dir().unwrap(),
            },
        ),
        (
            &["-s", "ses-1"],
            Attach::Resume {
                session: "ses-1".into(),
            },
        ),
    ] {
        let cli =
            Cli::try_parse_from(["pled", "--mode", "plan", "hello"].iter().chain(flags)).unwrap();
        let opts = super::local_options(cli, paths.clone(), Config::default(), paths.socket_path())
            .unwrap();
        assert_eq!(opts.initial_prompt.as_deref(), Some("hello"));
        assert_eq!(opts.attach, attach);
        assert_eq!(
            opts.attach_overrides,
            [Request::SetMode { mode: Mode::Plan }]
        );
    }
}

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
            profile: None,
            max_turns: None,
            max_budget_usd: None,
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
