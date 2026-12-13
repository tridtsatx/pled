use std::io::ErrorKind;

use super::*;

#[test]
fn protected_connect_preserves_legacy_identity_when_the_vault_is_locked() {
    struct LockedVault;

    impl IdentityCipher for LockedVault {
        fn seal(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("SECRET provider detail".into())
        }

        fn open(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("SECRET provider detail".into())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = identity_path(dir.path());
    let legacy = br#"{"name":"phone","relay_url":"wss://relay.example/v1/relay","host_key":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk","private_key":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"}"#;
    std::fs::write(&path, legacy).unwrap();
    let cipher: &dyn IdentityCipher = &LockedVault;
    // No network driver: a storage failure must return before dialing.
    let result = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(connect_protected(
            dir.path(),
            "test",
            cipher,
            ReadGate::default(),
        ));
    match result {
        Err(RemoteClientError::Remote(RemoteError::Store { reason, .. })) => {
            assert_eq!(reason, "could not seal protected identity");
        }
        _ => panic!("a locked vault must prevent connecting"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), legacy);
}

#[test]
fn only_a_host_refusal_ends_the_retries() {
    let refused = dial_error(RemoteError::Refused("unknown device".into()));
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
    assert_eq!(
        refused.to_string(),
        "the host refused the session: unknown device"
    );

    for transient in [
        RemoteError::Relay("connection refused".into()),
        RemoteError::Timeout("waiting for the host"),
        RemoteError::Closed("the relay closed the connection".into()),
        RemoteError::PairingRefused("no pairing is open".into()),
    ] {
        assert_eq!(dial_error(transient).kind(), ErrorKind::Other);
    }
}

#[test]
fn the_link_is_found_in_what_was_pasted() {
    let link = "pled://pair/1/AbC-d_9xYz0";
    for pasted in [
        link.to_owned(),
        format!("  {link}\n"),
        format!("Open {link} on your phone, it expires soon."),
        format!("{link}."),
        format!("({link}),"),
        format!("Скопируй:\n{link}\nспасибо"),
        link.replacen("pled", "Pled", 1),
        link.replacen("pled", "PLED", 1),
    ] {
        assert_eq!(code_in(&pasted), link, "{pasted:?}");
    }
}

#[test]
fn text_without_a_link_is_left_for_the_parser_to_refuse() {
    for pasted in [
        "",
        "   ",
        "AbCd",
        "pled:/pair/1/AbCd",
        "https://example.com/pair/1/x",
    ] {
        assert_eq!(code_in(pasted), pasted.trim());
    }
    // A link with nothing after it stays a link with nothing after it: the parser says "too short".
    assert_eq!(code_in("pled://pair/1/"), "pled://pair/1/");
}
