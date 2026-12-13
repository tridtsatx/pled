use std::net::TcpListener as StdTcpListener;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener};

use super::*;

#[tokio::test]
async fn relays_tcp_connections_to_the_unix_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("proxy.sock");
    let upstream = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut conn, _) = upstream.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 64];
                let n = conn.read(&mut buf).await.unwrap();
                conn.write_all(b"echo:").await.unwrap();
                conn.write_all(&buf[..n]).await.unwrap();
            });
        }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, socket));

    for round in 0..3 {
        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(format!("hi{round}").as_bytes())
            .await
            .unwrap();
        let mut got = Vec::new();
        client.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, format!("echo:hi{round}").as_bytes());
    }
}

#[test]
fn exits_with_the_commands_status() {
    let socket = Path::new("/nonexistent/proxy.sock");
    let argv = |script: &str| vec!["sh".to_owned(), "-c".to_owned(), script.to_owned()];
    assert_eq!(run(socket, 0, &argv("exit 0")).unwrap(), 0);
    assert_eq!(run(socket, 0, &argv("exit 3")).unwrap(), 3);
    assert_eq!(run(socket, 0, &argv("kill -9 $$")).unwrap(), 128 + 9);
    assert_eq!(
        run(socket, 0, &["/nonexistent/command".to_owned()]).unwrap(),
        127
    );
    assert!(run(socket, 0, &[]).is_err());
}

#[test]
fn returning_from_the_command_releases_the_bridge_port() {
    let held = StdTcpListener::bind("127.0.0.1:0").unwrap();
    let addr = held.local_addr().unwrap();
    drop(held);
    for command in ["true", "/nonexistent/command"] {
        let status = run(
            Path::new("/nonexistent/proxy.sock"),
            addr.port(),
            &[command.into()],
        );
        assert_eq!(status.unwrap(), if command == "true" { 0 } else { 127 });
        StdTcpListener::bind(addr).expect("a completed command left its bridge listening");
    }
}

#[tokio::test]
async fn cancelling_the_bridge_closes_accepted_connections() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("proxy.sock");
    let upstream = UnixListener::bind(&socket).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bridge = tokio::spawn(serve(listener, socket));
    let mut client = TcpStream::connect(addr).await.unwrap();
    let (mut proxy, _) = upstream.accept().await.unwrap();
    bridge.abort();
    assert!(bridge.await.unwrap_err().is_cancelled());
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
        assert_eq!(proxy.read(&mut [0]).await.unwrap(), 0);
    })
    .await
    .expect("bridge left a detached connection");
}

#[test]
fn a_busy_port_fails_instead_of_running_unproxied() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let argv = ["true".to_owned()];
    assert!(run(Path::new("/x"), port, &argv).is_err());
}
