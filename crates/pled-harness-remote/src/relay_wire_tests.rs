use super::*;
use crate::keys::KeyPair;

#[test]
fn the_endpoint_names_the_room_and_the_role() {
    let host = KeyPair::generate().unwrap();
    let url = endpoint("wss://relay.example/v1/relay", host.public(), Role::Device);
    assert!(
        url.starts_with("wss://relay.example/v1/relay?room="),
        "{url}"
    );
    assert!(url.ends_with("&role=device"), "{url}");
    assert!(url.contains(&room_id_hex(host.public())));
}

#[test]
fn the_host_speaks_the_relays_frames() {
    use bytes::Bytes;
    let data = HostFrame::Data {
        slot: 3,
        payload: Bytes::from_static(&[9, 8]),
    };
    assert_eq!(data.encode().as_ref(), [0x10, 3, 9, 8]);
    assert_eq!(HostFrame::Kick { slot: 5 }.encode().as_ref(), [0x20, 5]);
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x01, 1, 8])),
        Ok(RelayFrame::Hello {
            version: 1,
            max_devices: 8
        })
    );
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x02, 7])),
        Ok(RelayFrame::Joined { slot: 7 })
    );
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x03, 7])),
        Ok(RelayFrame::Left { slot: 7 })
    );
}
