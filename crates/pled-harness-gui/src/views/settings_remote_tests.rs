use pled_harness_types::RemotePairing;

use super::*;

fn offer(code: &str) -> RemotePairing {
    RemotePairing {
        relay_url: "wss://r".into(),
        room_id: "r".into(),
        host_key: "k".into(),
        secret: "s".into(),
        expires_at: 1,
        code: code.into(),
    }
}

#[test]
fn the_qr_is_encoded_once_per_offer_and_dropped_with_it() {
    let mut page = RemotePageState::default();
    page.sync(Some(&offer("pled://pair/1/AAAA")));
    let first = page.qr.clone().expect("an offer gets a code");
    assert!(first.1.is_some());

    page.copied = true;
    page.sync(Some(&offer("pled://pair/1/AAAA")));
    assert!(page.copied, "the same offer keeps the page as it is");

    page.sync(Some(&offer("pled://pair/1/BBBB")));
    assert_ne!(page.qr.as_ref().map(|qr| &qr.0), Some(&first.0));
    assert!(!page.copied, "a new offer has not been copied yet");

    page.sync(None);
    assert!(page.qr.is_none());
}

#[test]
fn a_code_too_long_for_a_qr_leaves_the_text_only() {
    let mut page = RemotePageState::default();
    page.sync(Some(&offer(&"x".repeat(6000))));
    assert!(matches!(page.qr, Some((_, None))));
}
