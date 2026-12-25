use tokio::io::AsyncWriteExt;

use super::*;

#[tokio::test]
async fn round_trips_small_and_max_payload_frames() {
    let (mut client, mut server) = tokio::io::duplex(MAX_PAYLOAD + 128);
    for payload in [
        vec![0x42u8],
        b"hello noise".to_vec(),
        vec![0xab; MAX_PAYLOAD],
    ] {
        let send = payload.clone();
        let writer = tokio::spawn(async move {
            write_frame(&mut client, &send).await.unwrap();
            client
        });
        let got = read_frame(&mut server).await.unwrap();
        assert_eq!(got, payload);
        client = writer.await.unwrap();
    }
}

#[tokio::test]
async fn rejects_zero_length_frame_immediately() {
    let (mut client, mut server) = tokio::io::duplex(64);
    client.write_all(&0u32.to_be_bytes()).await.unwrap();
    let err = read_frame(&mut server).await.unwrap_err();
    assert!(matches!(err, RemoteError::Protocol(_)), "{err}");

    let err = write_frame(&mut client, &[]).await.unwrap_err();
    assert!(matches!(err, RemoteError::Protocol(_)), "{err}");
}

#[tokio::test]
async fn rejects_oversized_frame_without_allocating_payload() {
    let (mut client, mut server) = tokio::io::duplex(64);
    let oversized = (MAX_PAYLOAD as u32) + 1;
    client.write_all(&oversized.to_be_bytes()).await.unwrap();
    let err = read_frame(&mut server).await.unwrap_err();
    assert!(matches!(err, RemoteError::Protocol(_)), "{err}");

    let big = vec![0u8; MAX_PAYLOAD + 1];
    let err = write_frame(&mut client, &big).await.unwrap_err();
    assert!(matches!(err, RemoteError::Protocol(_)), "{err}");
}

#[tokio::test]
async fn reports_clean_eof_and_truncated_payload() {
    let (client, mut server) = tokio::io::duplex(64);
    drop(client);
    let err = read_frame(&mut server).await.unwrap_err();
    assert!(matches!(err, RemoteError::Closed(_)), "{err}");

    let (mut client, mut server) = tokio::io::duplex(64);
    client.write_all(&10u32.to_be_bytes()).await.unwrap();
    client.write_all(&[1, 2, 3]).await.unwrap();
    drop(client);
    let err = read_frame(&mut server).await.unwrap_err();
    assert!(matches!(err, RemoteError::Io { .. }), "{err}");
}
