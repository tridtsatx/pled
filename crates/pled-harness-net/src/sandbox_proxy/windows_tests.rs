use std::net::Ipv4Addr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use super::{MAX_DENIALS, ProxyConfig, SandboxProxy};

async fn exchange(proxy: &SandboxProxy, request: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, proxy.port()))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    timeout(Duration::from_secs(2), stream.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    String::from_utf8(response).unwrap()
}

#[tokio::test]
async fn loopback_proxy_denies_hosts_and_ports_and_bounds_the_denial_log() {
    let proxy = SandboxProxy::start(ProxyConfig::new(vec!["*.example.com".into()])).unwrap();
    for request in [
        "CONNECT evil.test:443 HTTP/1.1\r\n\r\n",
        "CONNECT EVIL.test.:443 HTTP/1.1\r\n\r\n",
        "CONNECT api.example.com:22 HTTP/1.1\r\n\r\n",
        "GET http://evil.test/ HTTP/1.1\r\n\r\n",
    ] {
        let response = exchange(&proxy, request).await;
        assert!(response.starts_with("HTTP/1.1 403 Forbidden"), "{response}");
    }
    let denied = proxy.denials().snapshot();
    assert_eq!((denied[0].host.as_str(), denied[0].count), ("evil.test", 2));
    assert_eq!(
        (denied[1].host.as_str(), denied[1].port),
        ("api.example.com", 22)
    );
    for i in 0..MAX_DENIALS {
        let response = exchange(&proxy, &format!("CONNECT h{i}.test:443 HTTP/1.1\r\n\r\n")).await;
        assert!(response.starts_with("HTTP/1.1 403 Forbidden"), "{response}");
    }
    assert_eq!(proxy.denials().snapshot().len(), MAX_DENIALS);
    assert_eq!(proxy.denials().dropped(), 3);
}

#[tokio::test]
async fn loopback_proxy_tunnels_allowed_bytes_and_drop_closes_connections() {
    let upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let mut config = ProxyConfig::new(vec!["127.0.0.1".into()]);
    config.ports = vec![upstream_port];
    config.allow_local_addresses = true;
    let proxy = SandboxProxy::start(config).unwrap();
    let port = proxy.port();
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    client
        .write_all(format!("CONNECT 127.0.0.1:{upstream_port} HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let (mut peer, _) = timeout(Duration::from_secs(2), upstream.accept())
        .await
        .unwrap()
        .unwrap();
    let mut head = [0; 39];
    timeout(Duration::from_secs(2), client.read_exact(&mut head))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&head, b"HTTP/1.1 200 Connection established\r\n\r\n");
    client.write_all(b"ping").await.unwrap();
    let mut bytes = [0; 4];
    timeout(Duration::from_secs(2), peer.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&bytes, b"ping");
    peer.write_all(b"pong").await.unwrap();
    timeout(Duration::from_secs(2), client.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&bytes, b"pong");
    drop(proxy);
    assert_eq!(
        timeout(Duration::from_secs(2), client.read(&mut bytes))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn loopback_proxy_still_refuses_local_upstreams_and_invalid_policy() {
    let error = SandboxProxy::start(ProxyConfig::new(vec!["*.com".into()])).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    let proxy = SandboxProxy::start(ProxyConfig::new(vec!["127.0.0.1".into()])).unwrap();
    let response = exchange(&proxy, "CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n").await;
    assert!(
        response.starts_with("HTTP/1.1 502 Bad Gateway"),
        "{response}"
    );
    assert!(response.contains("local address"), "{response}");
}
