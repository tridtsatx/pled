use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::keys::{KeyPair, random_bytes, room_id};
use crate::noise::{device_begin_pair, host_begin_pair};

fn transports() -> (Transport, Transport) {
    let host = KeyPair::generate().unwrap();
    let device = KeyPair::generate().unwrap();
    let secret = random_bytes::<32>().unwrap();
    let room = room_id(host.public());
    let (initiator, msg1) = device_begin_pair(&device, host.public(), &secret, "t").unwrap();
    let (responder, msg2) = host_begin_pair(&host, &room, &msg1).unwrap();
    let (msg3, device_side) = initiator.finish(&msg2).unwrap();
    let (host_side, _) = responder.finish(&msg3, &secret).unwrap();
    (host_side, device_side)
}

struct Wired {
    host_stream: DuplexStream,
    device_stream: DuplexStream,
    host_end: tokio::task::JoinHandle<End>,
    device_end: tokio::task::JoinHandle<End>,
    cancel: CancellationToken,
}

fn wire() -> Wired {
    let (host_t, device_t) = transports();
    let (host_app, host_pump_stream) = tokio::io::duplex(64 * 1024);
    let (device_app, device_pump_stream) = tokio::io::duplex(64 * 1024);
    let (to_device, device_in) = mpsc::channel(16);
    let (to_host, host_in) = mpsc::channel(16);
    let cancel = CancellationToken::new();
    let host_end = tokio::spawn(run(
        host_t,
        host_pump_stream,
        host_in,
        to_device,
        cancel.clone(),
    ));
    let device_end = tokio::spawn(run(
        device_t,
        device_pump_stream,
        device_in,
        to_host,
        CancellationToken::new(),
    ));
    Wired {
        host_stream: host_app,
        device_stream: device_app,
        host_end,
        device_end,
        cancel,
    }
}

#[tokio::test]
async fn bytes_cross_in_both_directions_whatever_their_size() {
    let mut wired = wire();
    let big: Vec<u8> = (0..400_000).map(|i| (i % 249) as u8).collect();
    let to_send = big.clone();
    let (mut device_read, mut device_write) = tokio::io::split(wired.device_stream);
    let writer = tokio::spawn(async move {
        device_write.write_all(&to_send).await.unwrap();
        device_write
    });
    let mut got = vec![0u8; big.len()];
    wired.host_stream.read_exact(&mut got).await.unwrap();
    assert_eq!(got, big);
    let _keep = writer.await.unwrap();

    wired.host_stream.write_all(b"pong\n").await.unwrap();
    let mut back = [0u8; 5];
    device_read.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"pong\n");
}

#[tokio::test]
async fn closing_one_stream_ends_both_pumps_and_the_other_stream_sees_eof() {
    let mut wired = wire();
    drop(wired.device_stream);
    let device_end = tokio::time::timeout(Duration::from_secs(5), wired.device_end)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(device_end, End::StreamClosed), "{device_end}");
    let host_end = tokio::time::timeout(Duration::from_secs(5), wired.host_end)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(host_end, End::PeerClosed(_)), "{host_end}");
    let mut rest = Vec::new();
    wired.host_stream.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty());
}

#[tokio::test]
async fn cancelling_the_host_side_tells_the_device_why() {
    let wired = wire();
    wired.cancel.cancel();
    let host_end = tokio::time::timeout(Duration::from_secs(5), wired.host_end)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(host_end, End::Cancelled));
    let device_end = tokio::time::timeout(Duration::from_secs(5), wired.device_end)
        .await
        .unwrap()
        .unwrap();
    match device_end {
        End::PeerClosed(reason) => assert_eq!(reason, "stopped by the host"),
        other => panic!("{other}"),
    }
}

#[tokio::test]
async fn a_frame_that_does_not_decrypt_ends_the_session() {
    let (host_t, _device_t) = transports();
    let (_app, pump_stream) = tokio::io::duplex(1024);
    let (to_peer, mut peer_in) = mpsc::channel(4);
    let (frames, inbound) = mpsc::channel(4);
    frames.send(vec![0u8; 40]).await.unwrap();
    let end = run(
        host_t,
        pump_stream,
        inbound,
        to_peer,
        CancellationToken::new(),
    )
    .await;
    assert!(matches!(end, End::Failed(_)), "{end}");
    assert!(peer_in.recv().await.is_some(), "a close frame went out");
}
