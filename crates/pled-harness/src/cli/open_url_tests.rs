use clap::Parser;
use pled_harness_config::Paths;
use pled_harness_remote::keys::Secret;
use pled_harness_remote::pairing::PairingCode;
use pled_harness_remote_client::open_url::OpenUrlError;

use super::remote_args;
use crate::cli::{Cli, Command};

fn code() -> String {
    PairingCode {
        relay_url: "wss://relay.example.com/ws".to_owned(),
        host_key: [7; 32],
        secret: Secret::new([9; 32]),
        expires_at: 1_900_000_000,
    }
    .encode()
}

#[test]
fn the_subcommand_takes_the_link_and_is_hidden() {
    let cli = Cli::try_parse_from(["pled", "open-url", "pled://pair/1/abc"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Command::OpenUrl { ref url }) if url == "pled://pair/1/abc"
    ));
    assert!(Cli::try_parse_from(["pled", "open-url"]).is_err());
    let help = <Cli as clap::CommandFactory>::command()
        .render_help()
        .to_string();
    assert!(!help.contains("open-url"));
}

#[test]
fn a_pairing_link_is_the_remote_flow_with_its_code() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path());
    let code = code();
    let args = remote_args(&code, &paths).unwrap();
    assert_eq!(args.pair_code.as_deref(), Some(code.as_str()));
    assert_eq!(args.name.as_deref(), Some("default"));
    assert!(args.session.is_none() && !args.force_tui);
}

#[test]
fn other_links_are_usage_errors() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path());
    for url in [
        "pled://docs/x",
        "pled://file/a.rs",
        "garbage",
        "pled://pair/1/x",
    ] {
        let error = remote_args(url, &paths).err().expect(url);
        assert!(error.downcast_ref::<OpenUrlError>().is_some(), "{url}");
    }
}
