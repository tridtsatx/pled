use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// Answer one request with `raw` (a complete HTTP response, verbatim), then close.
async fn serve(raw: Vec<u8>) -> reqwest::Response {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        let _ = socket.write_all(&raw).await;
        let _ = socket.shutdown().await;
    });
    // `no_proxy`: the proxy tests set `*_PROXY` variables for the whole process.
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://{addr}/"))
        .send()
        .await
        .unwrap()
}

/// A response with `Content-Length: declared` followed by `body` (which may be shorter).
fn with_length(declared: usize, body: &[u8]) -> Vec<u8> {
    let mut raw = format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\n\r\n").into_bytes();
    raw.extend_from_slice(body);
    raw
}

/// A chunked response with no `Content-Length`, one chunk per slice.
fn chunked(chunks: &[&[u8]]) -> Vec<u8> {
    let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for chunk in chunks {
        raw.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        raw.extend_from_slice(chunk);
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(b"0\r\n\r\n");
    raw
}

#[tokio::test]
async fn a_body_under_the_cap_is_returned_whole() {
    let mut response = serve(with_length(5, b"hello")).await;
    assert_eq!(read_body_capped(&mut response, 10).await.unwrap(), b"hello");
}

#[tokio::test]
async fn a_body_exactly_at_the_cap_is_returned_whole() {
    let mut response = serve(with_length(10, b"0123456789")).await;
    assert_eq!(
        read_body_capped(&mut response, 10).await.unwrap(),
        b"0123456789"
    );
}

#[tokio::test]
async fn a_declared_length_over_the_cap_fails() {
    let mut response = serve(with_length(11, b"0123456789a")).await;
    assert!(matches!(
        read_body_capped(&mut response, 10).await,
        Err(ClientError::BodyTooLarge { limit: 10 })
    ));
}

#[tokio::test]
async fn a_chunked_body_without_length_is_capped_while_streaming() {
    let mut over = serve(chunked(&[b"123456", b"789012"])).await;
    assert!(over.content_length().is_none());
    assert!(matches!(
        read_body_capped(&mut over, 10).await,
        Err(ClientError::BodyTooLarge { limit: 10 })
    ));

    let mut at_cap = serve(chunked(&[b"12345", b"67890"])).await;
    assert_eq!(
        read_body_capped(&mut at_cap, 10).await.unwrap(),
        b"1234567890"
    );
}

#[tokio::test]
async fn a_broken_transfer_is_a_read_error() {
    let mut response = serve(with_length(100, b"only ten b")).await;
    assert!(matches!(
        read_body_capped(&mut response, 1000).await,
        Err(ClientError::BodyRead(_))
    ));
}

#[tokio::test]
async fn error_text_under_and_at_the_cap_is_not_marked() {
    let mut under = serve(with_length(5, b"hello")).await;
    assert_eq!(read_error_text(&mut under, 10).await, "hello");
    let mut at_cap = serve(chunked(&[b"12345", b"67890"])).await;
    assert_eq!(read_error_text(&mut at_cap, 10).await, "1234567890");
}

#[tokio::test]
async fn error_text_over_the_cap_is_cut_and_marked() {
    let mut response = serve(chunked(&[b"123456", b"789012"])).await;
    assert_eq!(
        read_error_text(&mut response, 10).await,
        "1234567890 … [truncated at 10 bytes]"
    );
}

#[tokio::test]
async fn an_unreadable_error_body_is_visible_text() {
    let mut response = serve(with_length(100, b"partial")).await;
    let text = read_error_text(&mut response, 1000).await;
    assert!(text.starts_with("partial <body unreadable: "), "{text}");
    assert!(text.ends_with('>'), "{text}");
}
