use tokio::net::UdpSocket;

use super::*;

fn txt_response(id: u16, rcode: u8, texts: &[&str]) -> Vec<u8> {
    let mut out = id.to_be_bytes().to_vec();
    out.extend_from_slice(&[0x84, rcode]);
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(texts.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    // The question, as the server echoes it.
    out.extend_from_slice(&build_query(id, "id.server")[12..]);
    for text in texts {
        out.extend_from_slice(&[0xc0, 12]); // name: pointer to the question
        out.extend_from_slice(&TYPE_TXT.to_be_bytes());
        out.extend_from_slice(&CLASS_CH.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&((text.len() + 1) as u16).to_be_bytes());
        out.push(text.len() as u8);
        out.extend_from_slice(text.as_bytes());
    }
    out
}

#[test]
fn the_query_is_a_chaos_txt_question() {
    let q = build_query(0xabcd, "id.server");
    assert_eq!(&q[..2], &[0xab, 0xcd]);
    assert_eq!(&q[4..6], &[0, 1], "one question");
    assert_eq!(&q[12..], b"\x02id\x06server\x00\x00\x10\x00\x03");
}

#[test]
fn parses_text_and_rejects_foreign_datagrams() {
    let ok = txt_response(7, 0, &["fra12"]);
    assert_eq!(
        parse_response(&ok, 7),
        Some(Answer::Text("fra12".to_string()))
    );
    assert_eq!(parse_response(&ok, 8), None, "another id");
    let mut query_not_response = ok.clone();
    query_not_response[2] = 0;
    assert_eq!(parse_response(&query_not_response, 7), None);
    assert_eq!(parse_response(&ok[..5], 7), None, "short");
}

#[test]
fn error_codes_and_empty_answers_name_nothing() {
    assert_eq!(
        parse_response(&txt_response(7, 3, &[]), 7),
        Some(Answer::Empty)
    );
    assert_eq!(
        parse_response(&txt_response(7, 5, &[]), 7),
        Some(Answer::Empty)
    );
    assert_eq!(
        parse_response(&txt_response(7, 2, &[]), 7),
        Some(Answer::Empty)
    );
    assert_eq!(
        parse_response(&txt_response(7, 0, &[]), 7),
        Some(Answer::Empty)
    );
    assert_eq!(
        parse_response(&txt_response(7, 0, &[""]), 7),
        Some(Answer::Empty)
    );
}

#[test]
fn truncated_records_do_not_panic_and_text_is_bounded() {
    let full = txt_response(7, 0, &["res722.fra"]);
    for cut in 12..full.len() {
        let _ = parse_response(&full[..cut], 7);
    }
    let long = "x".repeat(200);
    match parse_response(&txt_response(7, 0, &[&long]), 7) {
        Some(Answer::Text(text)) => assert_eq!(text.chars().count(), MAX_IDENTITY_CHARS),
        other => panic!("{other:?}"),
    }
}

/// A UDP server answering every query with `reply(name_of_query)`.
async fn serve(reply: fn(&[u8]) -> Option<Vec<u8>>) -> SocketAddr {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, peer)) = socket.recv_from(&mut buf).await {
            if let Some(answer) = reply(&buf[..len]) {
                let _ = socket.send_to(&answer, peer).await;
            }
        }
    });
    addr
}

fn query_id(query: &[u8]) -> u16 {
    u16::from_be_bytes([query[0], query[1]])
}

fn is_name(query: &[u8], name: &str) -> bool {
    query[12..].starts_with(&build_query(0, name)[12..build_query(0, name).len() - 4])
}

#[tokio::test]
async fn probe_reads_the_identity_from_either_name() {
    // Quad9 style: both names answer.
    let addr = serve(|q| Some(txt_response(query_id(q), 0, &["res722.fra"]))).await;
    assert_eq!(
        probe_identity(addr).await,
        Identity::Text("res722.fra".to_string())
    );
    // Cloudflare style: only id.server answers, hostname.bind is REFUSED.
    let addr = serve(|q| {
        Some(if is_name(q, "id.server") {
            txt_response(query_id(q), 0, &["fra12"])
        } else {
            txt_response(query_id(q), 5, &[])
        })
    })
    .await;
    assert_eq!(
        probe_identity(addr).await,
        Identity::Text("fra12".to_string())
    );
}

#[tokio::test]
async fn probe_distinguishes_unsupported_from_silent() {
    let addr = serve(|q| Some(txt_response(query_id(q), 3, &[]))).await;
    assert_eq!(probe_identity(addr).await, Identity::Unsupported);

    // Nothing answers: bounded by the probe timeout, not hanging.
    let addr = serve(|_| None).await;
    let started = std::time::Instant::now();
    assert_eq!(probe_identity(addr).await, Identity::NoAnswer);
    assert!(started.elapsed() < IDENTITY_TIMEOUT + Duration::from_secs(1));
}
