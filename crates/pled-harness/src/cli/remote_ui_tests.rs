use clap::Parser;
use pled_harness_config::Paths;
use pled_harness_types::{Attach, Config};

#[cfg(feature = "gui")]
use super::gui_options;
use super::{RemoteArgs, remote_attach};
use crate::cli::Cli;

fn args(name: Option<&str>, session: Option<&str>) -> RemoteArgs {
    RemoteArgs {
        name: name.map(str::to_owned),
        session: session.map(str::to_owned),
        prompt: None,
        force_tui: false,
        pair_code: None,
    }
}

#[test]
fn the_flag_takes_an_optional_name() {
    let bare = Cli::try_parse_from(["pled", "--remote"]).unwrap();
    assert_eq!(bare.remote, Some(None));
    let named = Cli::try_parse_from(["pled", "--remote", "vps"]).unwrap();
    assert_eq!(named.remote, Some(Some("vps".to_owned())));
    let with_session = Cli::try_parse_from(["pled", "--remote=vps", "-s", "ses-1"]).unwrap();
    assert_eq!(with_session.remote, Some(Some("vps".to_owned())));
    assert_eq!(with_session.session.as_deref(), Some("ses-1"));
    assert_eq!(Cli::try_parse_from(["pled"]).unwrap().remote, None);
    // Local-only choices do not go with it.
    for local in [
        ["pled", "--remote", "-C", "/tmp"].as_slice(),
        &["pled", "--remote", "--socket", "/tmp/s"],
        &["pled", "--remote", "--model", "a/b"],
        &["pled", "--remote", "-c"],
    ] {
        assert!(Cli::try_parse_from(local).is_err(), "{local:?}");
    }
}

#[test]
fn the_tui_subcommand_takes_the_same_remote_flag() {
    let bare = Cli::try_parse_from(["pled", "tui", "--remote"]).unwrap();
    let Some(crate::cli::Command::Tui { remote, .. }) = bare.command else {
        panic!("expected Tui");
    };
    assert_eq!(remote, Some(None));
    let named = Cli::try_parse_from(["pled", "tui", "--remote", "vps", "-s", "ses-1"]).unwrap();
    let Some(crate::cli::Command::Tui {
        remote, session, ..
    }) = named.command
    else {
        panic!("expected Tui");
    };
    assert_eq!(remote, Some(Some("vps".to_owned())));
    assert_eq!(session.as_deref(), Some("ses-1"));
    // The local-only flags conflict here too.
    assert!(Cli::try_parse_from(["pled", "tui", "--remote", "--socket", "/tmp/s"]).is_err());
    assert!(Cli::try_parse_from(["pled", "tui", "--remote", "-c"]).is_err());
}

#[test]
fn a_remote_ui_opens_the_hosts_session_not_a_local_folder() {
    // No session named: the host's newest (`Latest` on the host's own list).
    assert!(matches!(remote_attach(None), Attach::Latest { .. }));
    assert!(matches!(
        remote_attach(Some("ses-9".to_owned())),
        Attach::Resume { session } if session.as_str() == "ses-9"
    ));
}

#[cfg(feature = "gui")]
#[test]
fn a_remote_window_starts_nothing_here_and_opens_the_hosts_session() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path());

    let fresh = gui_options(args(None, None), paths.clone(), Config::default()).unwrap();
    let host = fresh.remote.as_ref().expect("a remote window");
    assert_eq!(host.name(), pled_harness_gui::remote::DEFAULT_NAME);
    assert!(!fresh.client.spawn_daemon);
    assert!(!fresh.client.replace_outdated_daemon);
    // The client keeps this computer's paths; the host's state is under its own directory.
    assert_eq!(fresh.client.paths, paths);
    assert!(host.dir().starts_with(&paths.state_dir));
    // No folder of this computer is sent: `Latest` is resolved on the host.
    assert!(matches!(fresh.attach, Attach::Latest { .. }));

    let resumed = gui_options(
        args(Some("vps"), Some("ses-9")),
        paths.clone(),
        Config::default(),
    )
    .unwrap();
    assert_eq!(resumed.remote.as_ref().map(|h| h.name()), Some("vps"));
    assert!(matches!(
        &resumed.attach,
        Attach::Resume { session } if session.as_str() == "ses-9"
    ));

    assert!(gui_options(args(Some("../x"), None), paths, Config::default()).is_err());
}
