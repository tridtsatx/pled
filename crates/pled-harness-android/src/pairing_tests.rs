use super::*;

fn code() -> PairingCode {
    PairingCode {
        relay_url: "wss://relay.example/v1/relay".into(),
        host_key: [3; 32],
        secret: [7; 32].into(),
        expires_at: 600,
    }
}

#[test]
fn camera_and_paste_parse_the_host_link_and_expire_at_the_deadline() {
    let link = code().encode();
    for input in [link.clone(), format!("Open: ({link}).\n")] {
        let parsed = parse(&input, 599).unwrap();
        assert_eq!(parsed.host_key, [3; 32]);
        assert_eq!(*parsed.secret, [7; 32]);
        assert_eq!(parsed.relay_url, "wss://relay.example/v1/relay");
        assert!(matches!(parse(&input, 600), Err(PairIssue::Expired)));
    }
    let mut invalid = code();
    invalid.relay_url = "http://relay.example".into();
    for input in ["https://example.org", "pled://pair/1/a", &invalid.encode()] {
        assert!(matches!(parse(input, 0), Err(PairIssue::Invalid)));
    }
}

#[test]
fn spent_or_withdrawn_offer_is_not_a_network_outage() {
    let spent = RemoteError::Refused("no pairing is open".into()).into();
    assert_eq!(issue(&spent), Some(PairIssue::Closed));
    let raced =
        RemoteError::PairingRefused("the host closed the connection: wrong or expired code".into())
            .into();
    assert_eq!(issue(&raced), Some(PairIssue::Closed));
    assert_eq!(
        issue(&RemoteError::Timeout("waiting for the host").into()),
        None
    );
}
