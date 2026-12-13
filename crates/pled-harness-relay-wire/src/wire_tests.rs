use bytes::Bytes;

use super::*;

#[test]
fn data_round_trips_through_the_host_parser() {
    let frame = data(3, b"cipher");
    assert_eq!(
        parse_host_frame(&frame),
        Ok(HostFrame::Data {
            slot: 3,
            payload: Bytes::from_static(b"cipher")
        })
    );
}

#[test]
fn kick_and_malformed_frames() {
    assert_eq!(
        parse_host_frame(&Bytes::from_static(&[0x20, 1])),
        Ok(HostFrame::Kick { slot: 1 })
    );
    assert_eq!(parse_host_frame(&Bytes::new()), Err(WireError::Empty));
    assert_eq!(
        parse_host_frame(&Bytes::from_static(&[0x10])),
        Err(WireError::Truncated)
    );
    assert_eq!(
        parse_host_frame(&Bytes::from_static(&[0x20, 1, 2])),
        Err(WireError::Trailing)
    );
    // Relay-to-host kinds are not valid from the host.
    assert_eq!(
        parse_host_frame(&Bytes::from_static(&[0x02, 1])),
        Err(WireError::UnknownKind(0x02))
    );
}

#[test]
fn relay_frames_round_trip_through_the_host_parser() {
    assert_eq!(
        parse_relay_frame(&hello(8)),
        Ok(RelayFrame::Hello {
            version: VERSION,
            max_devices: 8
        })
    );
    assert_eq!(
        parse_relay_frame(&joined(2)),
        Ok(RelayFrame::Joined { slot: 2 })
    );
    assert_eq!(
        parse_relay_frame(&left(7)),
        Ok(RelayFrame::Left { slot: 7 })
    );
    assert_eq!(
        parse_relay_frame(&data(3, b"x")),
        Ok(RelayFrame::Data {
            slot: 3,
            payload: Bytes::from_static(b"x")
        })
    );
    assert_eq!(parse_relay_frame(&Bytes::new()), Err(WireError::Empty));
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x02])),
        Err(WireError::Truncated)
    );
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x03, 1, 1])),
        Err(WireError::Trailing)
    );
    // Host-to-relay kinds are not valid from the relay.
    assert_eq!(
        parse_relay_frame(&Bytes::from_static(&[0x20, 1])),
        Err(WireError::UnknownKind(0x20))
    );
}

#[test]
fn host_frames_encode_what_the_relay_parses() {
    for frame in [
        HostFrame::Data {
            slot: 5,
            payload: Bytes::from_static(b"cipher"),
        },
        HostFrame::Kick { slot: 1 },
    ] {
        assert_eq!(parse_host_frame(&frame.encode()), Ok(frame));
    }
}
