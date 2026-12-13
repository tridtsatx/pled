use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;
use pled_harness_remote::keys::Secret;
use pled_harness_remote::pairing::PairingCode;
use pled_harness_types::{Attach, Config};

use super::dialog_template;
use crate::GuiOptions;

fn options(paths: Paths) -> GuiOptions {
    GuiOptions {
        client: ClientOptions::new(paths, "test"),
        config: Config::default(),
        attach: Attach::Latest { cwd: "/".into() },
        attach_overrides: Vec::new(),
        initial_prompt: None,
        cwd: "/".into(),
        app_version: "test".to_owned(),
        remote: None,
        pair_code: None,
    }
}

#[test]
fn a_pairing_link_becomes_a_dialog_for_a_free_host_with_its_code() {
    let home = tempfile::tempdir().unwrap();
    let opts = options(Paths::under(home.path()));
    let code = PairingCode {
        relay_url: "wss://relay.example.com/ws".to_owned(),
        host_key: [7; 32],
        secret: Secret::new([9; 32]),
        expires_at: 1_900_000_000,
    }
    .encode();

    let template = dialog_template(&opts, &code).unwrap();
    assert_eq!(template.pair_code.as_deref(), Some(code.as_str()));
    assert_eq!(
        template.remote.as_ref().map(|host| host.name()),
        Some("default")
    );
}

#[test]
fn other_links_say_why_instead_of_opening_a_pairing() {
    let home = tempfile::tempdir().unwrap();
    let opts = options(Paths::under(home.path()));
    for url in [
        "pled://docs/start",
        "https://example.com",
        "pled://pair/1/x",
    ] {
        let error = dialog_template(&opts, url).unwrap_err();
        assert!(!error.is_empty(), "{url}");
    }
}
