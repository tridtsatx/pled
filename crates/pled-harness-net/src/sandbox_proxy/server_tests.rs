use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixStream};

use super::{MAX_DENIALS, ProxyConfig, SandboxProxy};

/// A TCP server that answers every connection with `echo:` + what it read.
async fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut conn, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 256];
                loop {
                    let n = conn.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    let _ = conn.write_all(b"echo:").await;
                    let _ = conn.write_all(&buf[..n]).await;
                }
            });
        }
    });
    port
}

fn config(hosts: &[&str], ports: &[u16]) -> ProxyConfig {
    let mut cfg = ProxyConfig::new(hosts.iter().map(|h| (*h).to_owned()).collect());
    cfg.ports = ports.to_vec();
    cfg.allow_local_addresses = true;
    cfg
}

async fn exchange(socket: &Path, request: &str) -> String {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    if let Err(error) = stream.write_all(request.as_bytes()).await {
        // The proxy can send 400 and close while macOS is still writing the excess bytes.
        assert!(request.len() > super::head::MAX_HEAD_BYTES);
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn connect_to_an_allowed_host_tunnels_bytes() {
    let port = echo_server().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let proxy = SandboxProxy::start(&sock, config(&["localhost"], &[port])).unwrap();

    let mut stream = UnixStream::connect(&sock).await.unwrap();
    stream
        .write_all(format!("CONNECT localhost:{port} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = [0u8; 39];
    stream.read_exact(&mut head).await.unwrap();
    assert_eq!(&head, b"HTTP/1.1 200 Connection established\r\n\r\n");
    stream.write_all(b"ping").await.unwrap();
    let mut reply = [0u8; 9];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"echo:ping");
    assert!(proxy.denials().snapshot().is_empty());
}

#[tokio::test]
async fn connect_to_a_denied_host_or_port_is_refused_and_logged() {
    let port = echo_server().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let proxy = SandboxProxy::start(&sock, config(&["*.example.com"], &[port])).unwrap();

    let denied = exchange(&sock, &format!("CONNECT evil.test:{port} HTTP/1.1\r\n\r\n")).await;
    assert!(denied.starts_with("HTTP/1.1 403"), "{denied}");
    let denied = exchange(&sock, "CONNECT api.example.com:22 HTTP/1.1\r\n\r\n").await;
    assert!(denied.starts_with("HTTP/1.1 403"), "{denied}");
    exchange(
        &sock,
        &format!("CONNECT EVIL.test.:{port} HTTP/1.1\r\n\r\n"),
    )
    .await;

    let log = proxy.denials().snapshot();
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!((log[0].host.as_str(), log[0].count), ("evil.test", 2));
    assert_eq!((log[1].host.as_str(), log[1].port), ("api.example.com", 22));
}

#[tokio::test]
async fn plain_http_is_forwarded_in_origin_form() {
    // A one-shot upstream that replies with the request it saw.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 1024];
        let n = conn.read(&mut buf).await.unwrap();
        let body = String::from_utf8_lossy(&buf[..n]).into_owned();
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        conn.write_all(reply.as_bytes()).await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let _proxy = SandboxProxy::start(&sock, config(&["localhost"], &[port])).unwrap();

    let out = exchange(
        &sock,
        &format!("GET http://localhost:{port}/x?y=1 HTTP/1.1\r\nHost: other\r\nProxy-Connection: keep-alive\r\n\r\n"),
    )
    .await;
    assert!(out.starts_with("HTTP/1.1 200 OK"), "{out}");
    assert!(
        out.contains(&format!(
            "GET /x?y=1 HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close"
        )),
        "{out}"
    );
    assert!(!out.contains("Proxy-Connection"), "{out}");
}

#[tokio::test]
async fn an_allowed_name_may_not_lead_back_to_this_machine() {
    let port = echo_server().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let mut cfg = config(&["localhost", "127.0.0.1"], &[port]);
    cfg.allow_local_addresses = false;
    let _proxy = SandboxProxy::start(&sock, cfg).unwrap();
    for host in ["localhost", "127.0.0.1"] {
        let out = exchange(&sock, &format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n")).await;
        assert!(out.starts_with("HTTP/1.1 502"), "{host}: {out}");
        assert!(out.contains("local address"), "{out}");
    }
}

#[tokio::test]
async fn malformed_and_oversized_heads_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let _proxy = SandboxProxy::start(&sock, config(&["localhost"], &[80])).unwrap();
    let out = exchange(&sock, "GET /relative HTTP/1.1\r\n\r\n").await;
    assert!(out.starts_with("HTTP/1.1 400"), "{out}");
    let huge = format!(
        "GET http://localhost/ HTTP/1.1\r\nX: {}\r\n\r\n",
        "a".repeat(20_000)
    );
    let out = exchange(&sock, &huge).await;
    assert!(out.starts_with("HTTP/1.1 400"), "{out}");
}

#[tokio::test]
async fn head_limit_counts_the_terminator_but_not_the_body() {
    use super::head::MAX_HEAD_BYTES;
    for size in [MAX_HEAD_BYTES - 1, MAX_HEAD_BYTES, MAX_HEAD_BYTES + 1] {
        let mut bytes = b"POST http://localhost/ HTTP/1.1\r\nX: ".to_vec();
        bytes.resize(size - 4, b'a');
        bytes.extend_from_slice(b"\r\n\r\nbody");
        for split in [0, 7, size - 3, size - 2, size - 1] {
            let (a, b) = bytes.split_at(split);
            let mut input = a.chain(b);
            let head = super::server::read_head(&mut input).await.unwrap();
            if size > MAX_HEAD_BYTES {
                assert!(head.is_none(), "accepted {size} at split {split}");
                let mut unread = Vec::new();
                input.read_to_end(&mut unread).await.unwrap();
                assert_eq!(unread, b"\nbody");
            } else {
                let (buf, end) = head.unwrap();
                assert_eq!(end, size);
                assert_eq!(&buf[..end], &bytes[..size]);
                let mut body = buf[end..].to_vec();
                input.read_to_end(&mut body).await.unwrap();
                assert_eq!(body, b"body");
            }
        }
    }
}

#[tokio::test]
async fn startup_rejects_bad_policy_and_reports_bind_errors() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let err = SandboxProxy::start(&sock, config(&["*.com"], &[443])).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(!sock.exists());
    std::fs::write(&sock, b"not a socket").unwrap();
    let err = SandboxProxy::start(&sock, config(&["localhost"], &[443])).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
    assert_eq!(std::fs::read(&sock).unwrap(), b"not a socket");
}

#[tokio::test]
async fn replacing_policy_closes_old_tunnels_and_enforces_the_new_list() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let port = echo_server().await;
    let proxy = SandboxProxy::start(&sock, config(&["localhost"], &[port])).unwrap();
    let mut stream = UnixStream::connect(&sock).await.unwrap();
    let request = format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    stream.read_exact(&mut [0; 39]).await.unwrap();
    drop(proxy);
    let next = SandboxProxy::start(&sock, config(&["other.test"], &[port])).unwrap();
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut [0]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(n, 0);
    assert!(exchange(&sock, &request).await.starts_with("HTTP/1.1 403"));
    drop(next);
    assert!(UnixStream::connect(&sock).await.is_err());
}

#[tokio::test]
async fn connection_cap_answers_503() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let mut cfg = config(&["localhost"], &[80]);
    cfg.max_connections = 1;
    let _proxy = SandboxProxy::start(&sock, cfg).unwrap();
    // The first connection holds the slot: it never finishes its head.
    let mut hold = UnixStream::connect(&sock).await.unwrap();
    hold.write_all(b"CONNECT localhost").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let out = exchange(&sock, "CONNECT localhost:80 HTTP/1.1\r\n\r\n").await;
    assert!(out.starts_with("HTTP/1.1 503"), "{out}");
}

#[tokio::test]
async fn idle_connections_are_closed() {
    let port = echo_server().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let mut cfg = config(&["localhost"], &[port]);
    cfg.idle_timeout = Duration::from_millis(200);
    let _proxy = SandboxProxy::start(&sock, cfg).unwrap();
    let mut stream = UnixStream::connect(&sock).await.unwrap();
    stream
        .write_all(format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = [0u8; 39];
    stream.read_exact(&mut head).await.unwrap();
    // Nothing is sent: the proxy must hang up by itself.
    let mut rest = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut rest)).await;
    assert!(closed.is_ok(), "idle tunnel stayed open");
}

#[tokio::test]
async fn denial_log_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let proxy = SandboxProxy::start(&sock, config(&["good.test"], &[443])).unwrap();
    for i in 0..MAX_DENIALS + 5 {
        exchange(&sock, &format!("CONNECT h{i}.test:443 HTTP/1.1\r\n\r\n")).await;
    }
    assert_eq!(proxy.denials().snapshot().len(), MAX_DENIALS);
    assert_eq!(proxy.denials().dropped(), 5);
}

#[tokio::test]
async fn dropping_the_proxy_removes_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let proxy = SandboxProxy::start(&sock, config(&["a.test"], &[443])).unwrap();
    assert!(sock.exists());
    drop(proxy);
    assert!(!sock.exists());
}

#[tokio::test]
async fn bridge_and_proxy_work_end_to_end() {
    let port = echo_server().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("p.sock");
    let _proxy = SandboxProxy::start(&sock, config(&["localhost"], &[port])).unwrap();
    let bridge = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bridge_addr = bridge.local_addr().unwrap();
    tokio::spawn(crate::sandbox_bridge::serve(bridge, sock.clone()));

    let mut stream = tokio::net::TcpStream::connect(bridge_addr).await.unwrap();
    stream
        .write_all(format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = [0u8; 39];
    stream.read_exact(&mut head).await.unwrap();
    stream.write_all(b"x").await.unwrap();
    let mut reply = [0u8; 6];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"echo:x");
}
