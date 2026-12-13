use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn origins_keep_scheme_host_and_port_only() {
    assert_eq!(
        origin_of("https://api.example.com/v1/chat").as_deref(),
        Some("https://api.example.com/")
    );
    assert_eq!(
        origin_of("http://127.0.0.1:11434/v1").as_deref(),
        Some("http://127.0.0.1:11434/")
    );
    assert_eq!(
        origin_of("https://[2001:db8::1]:8443/x").as_deref(),
        Some("https://[2001:db8::1]:8443/")
    );
    assert_eq!(origin_of("ftp://example.com/"), None);
    assert_eq!(origin_of("not a url"), None);
}

#[test]
fn a_remembered_host_gets_the_http1_twin() {
    let client = HttpClient::build(&ProxySetting::Disabled, |b| b).unwrap();
    let primary: *const reqwest::Client = client.for_url("https://twin-a.example/v1");
    crate::http1_hosts::note_http2_stall("twin-b.example");
    let twin: *const reqwest::Client = client.for_url("https://twin-b.example/v1");
    assert!(!std::ptr::eq(primary, twin));
    // The twin is built once and reused.
    assert!(std::ptr::eq(
        twin,
        client.for_url("https://twin-b.example/other")
    ));
    assert!(std::ptr::eq(
        primary,
        client.for_url("https://twin-a.example/")
    ));

    // A wrapped foreign client has no twin: it always answers.
    let plain = HttpClient::from_client(reqwest::Client::new());
    let only: *const reqwest::Client = plain.for_url("https://twin-b.example/");
    assert!(std::ptr::eq(only, plain.for_url("https://twin-a.example/")));
}

#[tokio::test]
async fn prewarm_sends_one_credential_free_head_per_origin() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(std::sync::Mutex::new(String::new()));
    let (count, text) = (Arc::clone(&requests), Arc::clone(&seen));
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (count, text) = (Arc::clone(&count), Arc::clone(&text));
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                while let Ok(n) = socket.read(&mut buf).await {
                    if n == 0 {
                        return;
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                    text.lock()
                        .unwrap()
                        .push_str(&String::from_utf8_lossy(&buf[..n]));
                    let _ = socket
                        .write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                        .await;
                }
            });
        }
    });

    set_prewarm_enabled(true);
    let client = HttpClient::build(&ProxySetting::Disabled, |b| b).unwrap();
    let base = format!("http://{addr}/v1/chat");
    client.prewarm(&base).await;
    client.prewarm(&base).await;
    assert_eq!(
        requests.load(Ordering::SeqCst),
        1,
        "the second warm-up is skipped"
    );
    let request = seen.lock().unwrap().clone();
    assert!(request.starts_with("HEAD / HTTP/1.1"), "{request}");
    assert!(!request.to_ascii_lowercase().contains("authorization"));
}
