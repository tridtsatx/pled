use std::task::Poll;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn a_stalled_consumer_stops_reads_but_not_writes_and_drop_resumes_the_reader() {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let gate = ReadGate::default();
            let (client, mut host) = tokio::io::duplex(16);
            let mut stream = gate.wrap(client);
            host.write_all(b"a").await.unwrap();
            let stalled = gate.pause();
            std::future::poll_fn(|cx| {
                let mut byte = [0];
                let mut buf = ReadBuf::new(&mut byte);
                assert!(Pin::new(&mut stream).poll_read(cx, &mut buf).is_pending());
                Poll::Ready(())
            })
            .await;
            stream.write_all(b"b").await.unwrap();
            assert_eq!(host.read_u8().await.unwrap(), b'b');
            drop(stalled);
            assert_eq!(stream.read_u8().await.unwrap(), b'a');
        });
}
