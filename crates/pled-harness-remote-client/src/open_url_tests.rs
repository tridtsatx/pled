use pled_harness_remote::keys::Secret;

use super::*;

fn valid_code() -> String {
    PairingCode {
        relay_url: "wss://relay.example.com/ws".to_owned(),
        host_key: [7; 32],
        secret: Secret::new([9; 32]),
        expires_at: 1_900_000_000,
    }
    .encode()
}

#[test]
fn a_pairing_link_yields_its_code() {
    let code = valid_code();
    assert_eq!(pairing_code(&code).as_deref(), Ok(code.as_str()));
}

#[test]
fn the_link_is_tolerated_in_the_shapes_browsers_hand_over() {
    let code = valid_code();
    let body = code.strip_prefix(CODE_PREFIX).unwrap();
    for link in [
        format!("  {code}\n"),
        format!("{code}/"),
        format!("{code}?utm=1"),
        format!("{code}#frag"),
        format!("PLED://PAIR/1/{body}"),
    ] {
        assert_eq!(pairing_code(&link).as_deref(), Ok(code.as_str()), "{link}");
    }
}

#[test]
fn other_schemes_are_not_pled_links() {
    for link in [
        "",
        "pair/1/abc",
        "https://pled.sh/pair/1/abc",
        "file:///etc/passwd",
        "pled:pair/1/abc",
    ] {
        assert_eq!(pairing_code(link), Err(OpenUrlError::NotPled), "{link:?}");
    }
}

#[test]
fn other_pled_links_are_unsupported_and_named() {
    assert_eq!(
        pairing_code("pled://docs/start"),
        Err(OpenUrlError::Unsupported("docs".to_owned()))
    );
    assert_eq!(
        pairing_code("pled://file/home/me/a.rs:3"),
        Err(OpenUrlError::Unsupported("file".to_owned()))
    );
    assert_eq!(
        pairing_code("pled://"),
        Err(OpenUrlError::Unsupported(String::new()))
    );
    let Err(OpenUrlError::Unsupported(kind)) = pairing_code(&format!("pled://{}", "x".repeat(500)))
    else {
        panic!("expected Unsupported");
    };
    assert_eq!(kind.chars().count(), KIND_ECHO_CHARS);
}

#[test]
fn a_damaged_pairing_link_is_refused_without_echoing_it() {
    for link in [
        "pled://pair",
        "pled://pair/",
        "pled://pair/1/",
        "pled://pair/1/not-a-code",
        "pled://pair/2/abc",
        "pled://pair/abc",
    ] {
        let error = pairing_code(link).unwrap_err();
        assert_eq!(error, OpenUrlError::BadPair, "{link}");
        assert!(!error.to_string().contains("not-a-code"));
    }
}
