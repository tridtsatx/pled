use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::ws::Message;

use super::*;

const ROOM: &str = "00112233445566778899aabbccddeeff";

fn ip(last: u8) -> IpAddr {
    IpAddr::from([10, 0, 0, last])
}

fn hub(edit: impl FnOnce(&mut Config)) -> Arc<Hub> {
    let mut cfg = Config::default();
    edit(&mut cfg);
    Hub::new(Arc::new(cfg))
}

fn binary(m: Message) -> Vec<u8> {
    match m {
        Message::Binary(b) => b.to_vec(),
        other => panic!("expected binary, got {other:?}"),
    }
}

#[test]
fn device_needs_a_host_and_gets_the_lowest_free_slot() {
    let hub = hub(|_| {});
    assert_eq!(
        hub.join(Role::Device, ROOM, ip(1)).err(),
        Some(Refuse::NoRoom)
    );
    let mut host = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    assert_eq!(binary(host.inbox.try_recv().unwrap()), [0x01, 1, 8]);
    let a = hub.join(Role::Device, ROOM, ip(2)).unwrap();
    let b = hub.join(Role::Device, ROOM, ip(3)).unwrap();
    assert_eq!(binary(host.inbox.try_recv().unwrap()), [0x02, 0]);
    assert_eq!(binary(host.inbox.try_recv().unwrap()), [0x02, 1]);
    drop(a);
    assert_eq!(binary(host.inbox.try_recv().unwrap()), [0x03, 0]);
    let c = hub.join(Role::Device, ROOM, ip(4)).unwrap();
    assert_eq!(c.member.slot, 0, "freed slot is reused");
    drop((b, c));
}

#[test]
fn device_capacity_and_room_cap() {
    let hub = hub(|c| {
        c.max_devices = 1;
        c.max_rooms = 1;
    });
    let _host = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    let _d = hub.join(Role::Device, ROOM, ip(2)).unwrap();
    assert_eq!(
        hub.join(Role::Device, ROOM, ip(3)).err(),
        Some(Refuse::RoomFull)
    );
    assert_eq!(
        hub.join(Role::Host, "ffeeddccbbaa99887766554433221100", ip(3))
            .err(),
        Some(Refuse::RoomsFull)
    );
}

#[test]
fn connections_per_address_are_capped_and_released() {
    let hub = hub(|c| c.max_conns_per_ip = 2);
    let _host = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    let d1 = hub.join(Role::Device, ROOM, ip(1)).unwrap();
    assert_eq!(
        hub.join(Role::Device, ROOM, ip(1)).err(),
        Some(Refuse::IpLimit)
    );
    drop(d1);
    assert!(hub.join(Role::Device, ROOM, ip(1)).is_ok());
}

#[test]
fn new_host_replaces_the_old_one_and_its_devices() {
    let hub = hub(|_| {});
    let mut old = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    let mut dev = hub.join(Role::Device, ROOM, ip(2)).unwrap();
    let _new = hub.join(Role::Host, ROOM, ip(3)).unwrap();
    let code = |m: Message| match m {
        Message::Close(Some(f)) => f.code,
        other => panic!("expected close, got {other:?}"),
    };
    // hello, joined, then the close
    old.inbox.try_recv().unwrap();
    old.inbox.try_recv().unwrap();
    assert_eq!(code(old.inbox.try_recv().unwrap()), close::REPLACED);
    assert_eq!(code(dev.inbox.try_recv().unwrap()), close::REPLACED);
    drop(old);
    assert_eq!(
        hub.room_count(),
        1,
        "the stale host's drop must not remove the new room"
    );
}

#[test]
fn host_leaving_closes_the_room() {
    let hub = hub(|_| {});
    let host = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    let mut dev = hub.join(Role::Device, ROOM, ip(2)).unwrap();
    drop(host);
    assert_eq!(hub.room_count(), 0);
    assert!(
        matches!(dev.inbox.try_recv(), Ok(Message::Close(Some(f))) if f.code == close::HOST_GONE)
    );
}

#[tokio::test(start_paused = true)]
async fn a_stalled_peer_is_killed_not_buffered_and_a_slow_one_slows_its_sender() {
    let hub = hub(|_| {});
    let host = hub.join(Role::Host, ROOM, ip(1)).unwrap();
    let mut dev = hub.join(Role::Device, ROOM, ip(2)).unwrap();
    let frame = || HostFrame::Data {
        slot: 0,
        payload: Bytes::from_static(b"x"),
    };
    for _ in 0..QUEUE_DEPTH {
        let delivery = host.member.forward_host(frame()).unwrap();
        delivery.deliver(Duration::from_secs(5)).await;
    }
    assert!(!dev.kill.is_cancelled());
    // The queue is full: the sender waits, and goes on once the device takes a frame.
    let waiting = host.member.forward_host(frame()).unwrap();
    let wait = waiting.deliver(Duration::from_secs(5));
    tokio::pin!(wait);
    assert!(futures::poll!(&mut wait).is_pending());
    tokio::time::advance(Duration::from_millis(50)).await;
    assert!(futures::poll!(&mut wait).is_pending());
    dev.inbox.recv().await.unwrap();
    wait.await;
    assert!(!dev.kill.is_cancelled());
    // Nobody reads: after the stall time the device is dropped, the host is not.
    let stuck = host.member.forward_host(frame()).unwrap();
    stuck.deliver(Duration::from_millis(50)).await;
    assert!(dev.kill.is_cancelled());
    assert!(!host.kill.is_cancelled());
}
