use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
use tokio::time::timeout;

use super::relay::relay;

#[tokio::test]
async fn stalled_write_releases_both_ends_even_after_reverse_eof() {
    let (mut client, a) = duplex(16);
    let (b, mut peer) = duplex(1);
    client.write_all(b"ab").await.unwrap();
    peer.shutdown().await.unwrap();
    timeout(
        Duration::from_secs(2),
        relay(a, b, Duration::from_millis(50)),
    )
    .await
    .expect("non-reading peer held the relay open");
    let mut received = Vec::new();
    peer.read_to_end(&mut received).await.unwrap();
    assert_eq!(received, b"a");
    assert!(client.write_all(b"x").await.is_err());
}

#[tokio::test]
async fn half_close_allows_a_reply_after_the_request_eof() {
    let (mut client, a) = duplex(8);
    let (b, mut peer) = duplex(8);
    let task = tokio::spawn(relay(a, b, Duration::from_secs(2)));
    client.write_all(b"request").await.unwrap();
    client.shutdown().await.unwrap();
    let mut buf = Vec::new();
    peer.read_to_end(&mut buf).await.unwrap();
    assert_eq!(buf, b"request");
    peer.write_all(b"reply").await.unwrap();
    peer.shutdown().await.unwrap();
    buf.clear();
    client.read_to_end(&mut buf).await.unwrap();
    assert_eq!(buf, b"reply");
    timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
}
