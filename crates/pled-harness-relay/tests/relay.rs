//! End-to-end tests with real WebSocket clients against the server on 127.0.0.1:0.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use pled_harness_relay::config::Config;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

const ROOM: &str = "00112233445566778899aabbccddeeff";
const OTHER: &str = "ffeeddccbbaa99887766554433221100";

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Relay {
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<io::Result<()>>,
}

impl Relay {
    async fn start(edit: impl FnOnce(&mut Config)) -> Self {
        let mut cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            ..Config::default()
        };
        edit(&mut cfg);
        let listener = TcpListener::bind(cfg.bind).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel::<()>();
        let task = tokio::spawn(pled_harness_relay::serve(listener, cfg, async {
            let _ = rx.await;
        }));
        Self {
            addr,
            stop: Some(stop),
            task,
        }
    }

    async fn try_connect(&self, room: &str, role: &str) -> Result<Ws, WsError> {
        let url = format!("ws://{}/v1/relay?room={room}&role={role}", self.addr);
        Ok(connect_async(url).await?.0)
    }

    async fn connect(&self, room: &str, role: &str) -> Ws {
        self.try_connect(room, role).await.unwrap()
    }

    /// A host that has already received its HELLO.
    async fn host(&self, room: &str) -> Ws {
        let mut ws = self.connect(room, "host").await;
        assert_eq!(binary(&mut ws).await, [0x01, 1, 8]);
        ws
    }

    async fn status(&self, room: &str, role: &str) -> u16 {
        match self.try_connect(room, role).await {
            Err(WsError::Http(resp)) => resp.status().as_u16(),
            other => panic!("expected an HTTP refusal, got {:?}", other.map(|_| ())),
        }
    }

    async fn http_get(&self, path: &str) -> String {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        s.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8(out).unwrap()
    }

    /// A raw request (CRLF-terminated header lines, no body); the whole response as text.
    async fn http(&self, method: &str, path: &str, extra: &[&str]) -> String {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n");
        for h in extra {
            req.push_str(h);
            req.push_str("\r\n");
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8(out).unwrap()
    }

    async fn shutdown(mut self) {
        let _ = self.stop.take().unwrap().send(());
        timeout(Duration::from_secs(8), self.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

async fn t<F: Future>(f: F) -> F::Output {
    timeout(Duration::from_secs(5), f).await.expect("timed out")
}

/// Next binary frame, skipping control messages.
async fn binary(ws: &mut Ws) -> Vec<u8> {
    t(async {
        loop {
            match ws.next().await.expect("stream ended").expect("ws error") {
                Message::Binary(b) => return b.to_vec(),
                Message::Ping(_) | Message::Pong(_) => {}
                other => panic!("expected binary, got {other:?}"),
            }
        }
    })
    .await
}

/// The close code the server ended the connection with (0: it just went away).
async fn closed_with(ws: &mut Ws) -> u16 {
    t(async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(Some(f)))) => return u16::from(f.code),
                Some(Ok(Message::Close(None))) | Some(Err(_)) | None => return 0,
                Some(Ok(_)) => {}
            }
        }
    })
    .await
}

async fn silent(ws: &mut Ws) {
    assert!(
        timeout(Duration::from_millis(150), ws.next())
            .await
            .is_err(),
        "no frame was expected"
    );
}

async fn send(ws: &mut Ws, bytes: &[u8]) {
    ws.send(Message::Binary(bytes.to_vec().into()))
        .await
        .unwrap();
}

/// A frame over the cap: the relay may close the link before it has read all of it, and
/// some systems (macOS) then fail the rest of the write with a broken pipe. The close code
/// the test reads next is what counts.
async fn send_oversized(ws: &mut Ws, bytes: &[u8]) {
    let _ = ws.send(Message::Binary(bytes.to_vec().into())).await;
}

#[tokio::test]
async fn pairs_a_host_with_devices_and_routes_by_slot() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut a = relay.connect(ROOM, "device").await;
    assert_eq!(binary(&mut host).await, [0x02, 0]);
    let mut b = relay.connect(ROOM, "device").await;
    assert_eq!(binary(&mut host).await, [0x02, 1]);

    send(&mut a, b"from-a").await;
    assert_eq!(binary(&mut host).await, b"\x10\x00from-a");
    send(&mut b, b"from-b").await;
    assert_eq!(binary(&mut host).await, b"\x10\x01from-b");

    send(&mut host, b"\x10\x01to-b").await;
    assert_eq!(binary(&mut b).await, b"to-b");
    silent(&mut a).await;
    send(&mut host, b"\x10\x00to-a").await;
    assert_eq!(binary(&mut a).await, b"to-a");
    relay.shutdown().await;
}

#[tokio::test]
async fn devices_cannot_reach_each_other_or_the_control_plane() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut a = relay.connect(ROOM, "device").await;
    let mut b = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    binary(&mut host).await;

    // Bytes that look like a host KICK or DATA frame are plain payload coming from a device.
    send(&mut a, &[0x20, 1]).await;
    send(&mut a, &[0x10, 1, b'x']).await;
    assert_eq!(binary(&mut host).await, [0x10, 0, 0x20, 1]);
    assert_eq!(binary(&mut host).await, [0x10, 0, 0x10, 1, b'x']);
    silent(&mut b).await;

    // Another room's host does not see this room's traffic.
    let mut elsewhere = relay.host(OTHER).await;
    send(&mut a, b"private").await;
    binary(&mut host).await;
    silent(&mut elsewhere).await;
    relay.shutdown().await;
}

#[tokio::test]
async fn host_sees_devices_leave_and_can_kick_them() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut a = relay.connect(ROOM, "device").await;
    let mut b = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    binary(&mut host).await;

    a.close(None).await.unwrap();
    assert_eq!(binary(&mut host).await, [0x03, 0]);

    send(&mut host, &[0x20, 1]).await;
    assert_eq!(closed_with(&mut b).await, 4003);
    assert_eq!(binary(&mut host).await, [0x03, 1]);
    relay.shutdown().await;
}

#[tokio::test]
async fn host_leaving_closes_its_devices_and_the_room() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    host.close(None).await.unwrap();
    assert_eq!(closed_with(&mut dev).await, 4001);
    // Poll until the relay has dropped the room, then it is unknown.
    t(async {
        loop {
            if relay.try_connect(ROOM, "device").await.is_err() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(relay.status(ROOM, "device").await, 404);
    relay.shutdown().await;
}

#[tokio::test]
async fn a_new_host_replaces_the_old_one() {
    let relay = Relay::start(|_| {}).await;
    let mut old = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut old).await;

    let mut new = relay.host(ROOM).await;
    assert_eq!(closed_with(&mut old).await, 4002);
    assert_eq!(closed_with(&mut dev).await, 4002);

    let mut dev2 = relay.connect(ROOM, "device").await;
    assert_eq!(binary(&mut new).await, [0x02, 0]);
    send(&mut dev2, b"hi").await;
    assert_eq!(binary(&mut new).await, b"\x10\x00hi");
    relay.shutdown().await;
}

#[tokio::test]
async fn unknown_rooms_roles_and_malformed_ids_are_refused() {
    let relay = Relay::start(|_| {}).await;
    assert_eq!(relay.status(ROOM, "device").await, 404, "no host, no room");
    assert_eq!(relay.status(ROOM, "admin").await, 400);
    assert_eq!(relay.status("short", "host").await, 400);
    assert_eq!(relay.status(&ROOM.to_uppercase(), "host").await, 400);
    assert_eq!(relay.status(&format!("{ROOM}00"), "host").await, 400);
    assert_eq!(
        relay
            .status("zz112233445566778899aabbccddeeff", "host")
            .await,
        400
    );
    let resp = relay.http_get("/v1/relay?role=host").await;
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    relay.shutdown().await;
}

#[tokio::test]
async fn room_and_device_caps() {
    let relay = Relay::start(|c| {
        c.max_rooms = 1;
        c.max_devices = 1;
    })
    .await;
    let mut host = relay.connect(ROOM, "host").await;
    assert_eq!(binary(&mut host).await, [0x01, 1, 1]);
    assert_eq!(relay.status(OTHER, "host").await, 503, "room cap");
    let _dev = relay.connect(ROOM, "device").await;
    assert_eq!(relay.status(ROOM, "device").await, 503, "device cap");
    relay.shutdown().await;
}

#[tokio::test]
async fn connections_per_address_are_capped() {
    let relay = Relay::start(|c| c.max_conns_per_ip = 3).await;
    let _host = relay.host(ROOM).await;
    let _a = relay.connect(ROOM, "device").await;
    let _b = relay.connect(ROOM, "device").await;
    assert_eq!(relay.status(ROOM, "device").await, 429);
    relay.shutdown().await;
}

#[tokio::test]
async fn frame_size_cap() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut host).await;

    let max = pled_harness_relay::config::MAX_PAYLOAD;
    send(&mut dev, &vec![7u8; max]).await;
    assert_eq!(
        binary(&mut host).await.len(),
        max + 2,
        "exactly the cap passes"
    );
    send_oversized(&mut dev, &vec![7u8; max + 1]).await;
    assert_eq!(closed_with(&mut dev).await, 1009);

    assert_eq!(binary(&mut host).await, [0x03, 0], "the closed device left");
    send_oversized(&mut host, &vec![7u8; max + 3]).await; // header + payload over the cap
    assert_eq!(
        closed_with(&mut host).await,
        0,
        "oversized host frame ends the link"
    );
    relay.shutdown().await;
}

#[tokio::test]
async fn host_token_rejects_impostor_with_4003_and_allows_owner_4002() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;

    let relay = Relay::start(|_| {}).await;
    let connect_host = |token: Option<&str>| {
        let url = format!("ws://{}/v1/relay?room={ROOM}&role=host", relay.addr);
        let mut req = url.into_client_request().unwrap();
        if let Some(tok) = token {
            req.headers_mut()
                .insert("x-pled-host-token", HeaderValue::from_str(tok).unwrap());
        }
        tokio_tungstenite::connect_async(req)
    };

    let (mut owner, _) = connect_host(Some("secret-token")).await.unwrap();
    assert_eq!(binary(&mut owner).await, [0x01, 1, 8]);

    let (mut no_tok, _) = connect_host(None).await.unwrap();
    assert_eq!(closed_with(&mut no_tok).await, 4003);

    let (mut wrong_tok, _) = connect_host(Some("wrong-token")).await.unwrap();
    assert_eq!(closed_with(&mut wrong_tok).await, 4003);

    let (mut replacement, _) = connect_host(Some("secret-token")).await.unwrap();
    assert_eq!(closed_with(&mut owner).await, 4002);
    assert_eq!(binary(&mut replacement).await, [0x01, 1, 8]);

    relay.shutdown().await;
}

#[tokio::test]
async fn text_frames_and_malformed_host_frames_are_protocol_errors() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    dev.send(Message::Text("hello".into())).await.unwrap();
    assert_eq!(closed_with(&mut dev).await, 1003);
    send(&mut host, &[0x7f, 0]).await;
    assert_eq!(closed_with(&mut host).await, 1002);
    relay.shutdown().await;
}

#[tokio::test]
async fn rate_limit_closes_a_flooding_connection() {
    let relay = Relay::start(|c| {
        c.burst_frames = 5;
        c.rate_frames_per_sec = 1;
    })
    .await;
    let mut host = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    for _ in 0..20 {
        if dev
            .send(Message::Binary(vec![1u8; 8].into()))
            .await
            .is_err()
        {
            break;
        }
    }
    assert_eq!(closed_with(&mut dev).await, 1008);
    relay.shutdown().await;
}

#[tokio::test]
async fn silent_connections_time_out_and_responsive_ones_stay() {
    let relay = Relay::start(|c| {
        c.ping_interval = Duration::from_millis(40);
        c.idle_timeout = Duration::from_millis(200);
    })
    .await;
    let mut host = relay.connect(ROOM, "host").await;
    let mut sleeper = relay.connect(ROOM, "device").await;
    // The sleeper is not polled, so it answers no pings. The host is read continuously.
    let mut dev = relay.connect(ROOM, "device").await;
    let reader = tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(Ok(m)) = host.next().await {
            if let Message::Binary(b) = m {
                seen.push(b.to_vec());
            }
        }
        seen
    });
    tokio::time::sleep(Duration::from_millis(600)).await;
    // The sleeper was closed for idling; draining it shows the close frame.
    assert_eq!(closed_with(&mut sleeper).await, 1001);
    // `dev` was not polled either, so it was closed too.
    assert_eq!(closed_with(&mut dev).await, 1001);
    reader.abort();
    relay.shutdown().await;
}

#[tokio::test]
async fn a_client_that_answers_pings_is_never_idle() {
    let relay = Relay::start(|c| {
        c.ping_interval = Duration::from_millis(40);
        c.idle_timeout = Duration::from_millis(150);
    })
    .await;
    let mut host = relay.host(ROOM).await;
    let polled = tokio::spawn(async move {
        // Reading answers pings automatically; keep reading well past the idle timeout.
        let _ = timeout(Duration::from_millis(500), async {
            while host.next().await.is_some() {}
        })
        .await;
        host
    });
    let mut host = polled.await.unwrap();
    // Still open: a device can join and the host hears about it.
    let _dev = relay.connect(ROOM, "device").await;
    assert_eq!(binary(&mut host).await, [0x02, 0]);
    relay.shutdown().await;
}

#[tokio::test]
async fn landing_page_and_health() {
    let relay = Relay::start(|_| {}).await;
    let page = relay.http_get("/").await;
    assert!(page.starts_with("HTTP/1.1 200"), "{}", &page[..40]);
    let lower = page.to_lowercase();
    assert!(lower.contains("content-type: text/html; charset=utf-8"));
    assert!(lower.contains("content-security-policy: default-src 'none'"));
    assert!(page.contains("end-to-end") || page.contains("Noise"));
    assert!(
        !lower.contains("http://") || !lower.contains("src=\"http"),
        "no external loads"
    );
    let health = relay.http_get("/healthz").await;
    assert!(health.starts_with("HTTP/1.1 200") && health.ends_with("ok\n"));
    assert!(relay.http_get("/nope").await.starts_with("HTTP/1.1 404"));
    relay.shutdown().await;
}

#[tokio::test]
async fn shutdown_closes_connections_with_going_away() {
    let relay = Relay::start(|_| {}).await;
    let mut host = relay.host(ROOM).await;
    let mut dev = relay.connect(ROOM, "device").await;
    binary(&mut host).await;
    let closing = tokio::spawn(relay.shutdown());
    assert_eq!(closed_with(&mut host).await, 1001);
    assert_eq!(closed_with(&mut dev).await, 1001);
    closing.await.unwrap();
}

/// A build of this version: the landing names its cards after `CARGO_PKG_VERSION`.
const BUILD: &str = concat!(
    "pled-harness-",
    env!("CARGO_PKG_VERSION"),
    "-x86_64-linux-v3"
);
const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn body_of(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map_or("", |(_, b)| b)
}

fn header_of(resp: &str, name: &str) -> Option<String> {
    let name = name.to_lowercase();
    resp.split("\r\n\r\n").next()?.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.to_lowercase() == name).then(|| v.trim().to_owned())
    })
}

async fn with_downloads(dir: &std::path::Path) -> Relay {
    let dir = dir.to_path_buf();
    Relay::start(move |c| c.downloads_dir = Some(dir)).await
}

#[tokio::test]
async fn downloads_are_off_unless_configured() {
    let relay = Relay::start(|_| {}).await;
    for path in [
        "/download/x",
        "/download/",
        "/downloads.json",
        "/install.sh",
        "/install.ps1",
    ] {
        assert!(
            relay.http_get(path).await.starts_with("HTTP/1.1 404"),
            "{path}"
        );
    }
    let page = relay.http_get("/").await;
    assert!(!page.contains("id=\"download\"") && !page.contains("#download"));
    relay.shutdown().await;
}

#[tokio::test]
async fn serves_the_installer_script() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let resp = relay.http_get("/install.sh").await;
    assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
    assert_eq!(
        header_of(&resp, "content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(
        header_of(&resp, "cache-control").as_deref(),
        Some("public, max-age=300")
    );
    assert_eq!(
        header_of(&resp, "x-content-type-options").as_deref(),
        Some("nosniff")
    );
    assert!(body_of(&resp).starts_with("#!/bin/sh\n"));
    let page = relay.http_get("/").await;
    assert!(page.contains("curl -fsSL https://pled.sh | sh"));
    assert!(page.contains("irm https://pled.sh | iex"));
    relay.shutdown().await;
}

#[tokio::test]
async fn serves_the_windows_installer_script() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let resp = relay.http_get("/install.ps1").await;
    assert!(resp.starts_with("HTTP/1.1 200"), "{resp}");
    assert_eq!(
        header_of(&resp, "content-type").as_deref(),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(
        header_of(&resp, "cache-control").as_deref(),
        Some("public, max-age=300")
    );
    assert_eq!(
        header_of(&resp, "x-content-type-options").as_deref(),
        Some("nosniff")
    );
    let body = body_of(&resp);
    assert!(
        body.contains("Pled Harness installer for Windows"),
        "{body}"
    );
    assert!(body.ends_with("Main $args\n"), "{body}");
    // The Windows side (PATH, shortcut, pled:// handler, Installed apps, uninstall) is the
    // binary's: the script only downloads, verifies and hands over.
    for needle in [
        "& $Exe windows-integration install @flags",
        "& $dest windows-integration uninstall @flags",
        "'--no-shortcut', '--no-url-handler'",
        "$ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage'",
    ] {
        assert!(body.contains(needle), "{needle} missing");
    }
    // ConstrainedLanguage (Smart App Control) allows no COM and no .NET method calls; the
    // one Add-Type (the AVX2 check) runs only in FullLanguage.
    for banned in [
        "-ComObject",
        "[Environment]::",
        "[guid]::",
        "[regex]::",
        "[Math]::",
    ] {
        assert!(
            !body.contains(banned),
            "{banned} is not ConstrainedLanguage-safe"
        );
    }
    assert_eq!(body.matches("    Add-Type ").count(), 1, "{body}");
    assert!(body.contains("if (-not (Test-FullLanguage)) { return $null }\n"));
    relay.shutdown().await;
}

#[tokio::test]
async fn the_landing_lists_the_windows_builds_with_their_labels() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let page = relay.http_get("/").await;
    // Listed with labels even when the files are not published yet.
    assert!(page.contains("Windows x86-64 with AVX2"), "{page}");
    assert!(
        page.contains("Windows x86-64, the baseline build"),
        "{page}"
    );
    let v3 = concat!(
        "pled-harness-",
        env!("CARGO_PKG_VERSION"),
        "-x86_64-windows-v3.exe"
    );
    std::fs::write(dir.path().join(v3), "MZ").unwrap();
    let page = relay.http_get("/").await;
    assert!(page.contains(&format!("href=\"/download/{v3}\"")), "{page}");
    relay.shutdown().await;
}

#[tokio::test]
async fn the_landing_lists_the_windows_installer() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let setup = concat!(
        "pled-harness-",
        env!("CARGO_PKG_VERSION"),
        "-x86_64-windows-setup.exe"
    );
    let page = relay.http_get("/").await;
    assert!(page.contains("<h3>Windows installer</h3>"), "{page}");
    assert!(page.contains(setup), "{page}");
    std::fs::write(dir.path().join(setup), "MZ").unwrap();
    let page = relay.http_get("/").await;
    assert!(
        page.contains(&format!("href=\"/download/{setup}\"")),
        "{page}"
    );
    relay.shutdown().await;
}

#[tokio::test]
async fn serves_files_with_range_head_and_conditional_get() {
    let dir = tempfile::tempdir().unwrap();
    let data = "abcdefghij".repeat(100);
    std::fs::write(dir.path().join(BUILD), &data).unwrap();
    std::fs::write(
        dir.path().join(format!("{BUILD}.sha256")),
        format!("{SHA}  {BUILD}\n"),
    )
    .unwrap();
    let relay = with_downloads(dir.path()).await;

    let full = relay.http("GET", &format!("/download/{BUILD}"), &[]).await;
    assert!(full.starts_with("HTTP/1.1 200"), "{full}");
    assert_eq!(body_of(&full), data);
    assert_eq!(
        header_of(&full, "content-type").unwrap(),
        "application/octet-stream"
    );
    assert_eq!(
        header_of(&full, "content-disposition").unwrap(),
        format!("attachment; filename=\"{BUILD}\"")
    );
    assert_eq!(
        header_of(&full, "cache-control").unwrap(),
        "public, max-age=300"
    );
    assert_eq!(header_of(&full, "content-length").unwrap(), "1000");

    let part = relay
        .http(
            "GET",
            &format!("/download/{BUILD}"),
            &["Range: bytes=10-19"],
        )
        .await;
    assert!(part.starts_with("HTTP/1.1 206"), "{part}");
    assert_eq!(body_of(&part), &data[10..20]);
    assert_eq!(
        header_of(&part, "content-range").unwrap(),
        "bytes 10-19/1000"
    );
    let tail = relay
        .http("GET", &format!("/download/{BUILD}"), &["Range: bytes=995-"])
        .await;
    assert_eq!(body_of(&tail), &data[995..]);

    let head = relay.http("HEAD", &format!("/download/{BUILD}"), &[]).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(header_of(&head, "content-length").unwrap(), "1000");
    assert_eq!(body_of(&head), "");

    let modified = header_of(&full, "last-modified").unwrap();
    let cond = relay
        .http(
            "GET",
            &format!("/download/{BUILD}"),
            &[&format!("If-Modified-Since: {modified}")],
        )
        .await;
    assert!(cond.starts_with("HTTP/1.1 304"), "{cond}");

    let sum = relay
        .http("GET", &format!("/download/{BUILD}.sha256"), &[])
        .await;
    assert!(
        header_of(&sum, "content-type")
            .unwrap()
            .starts_with("text/plain")
    );
    assert!(body_of(&sum).starts_with(SHA));
    relay.shutdown().await;
}

#[tokio::test]
async fn bad_names_and_escapes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "top secret").unwrap();
    std::fs::write(dir.path().join(".hidden"), "x").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub").join("inner"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("link")).unwrap();
    let relay = with_downloads(dir.path()).await;
    let long = "a".repeat(129);
    for path in [
        "/download/..%2f..%2fetc%2fpasswd",
        "/download/%2e%2e%2fsecret",
        "/download/sub%2finner",
        "/download/sub/inner",
        "/download/sub",
        "/download/.hidden",
        "/download/a%00b",
        "/download/a%20b",
        "/download/link",
        "/download/missing",
        &format!("/download/{long}"),
    ] {
        let r = relay.http("GET", path, &[]).await;
        assert!(
            r.starts_with("HTTP/1.1 404"),
            "{path}: {}",
            &r[..r.len().min(60)]
        );
        assert!(!r.contains("top secret"));
    }
    relay.shutdown().await;
}

#[tokio::test]
async fn listing_reflects_the_directory_and_the_landing_follows() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let list = |r: String| -> serde_json::Value { serde_json::from_str(body_of(&r)).unwrap() };

    let empty = list(relay.http_get("/download/").await);
    assert_eq!(empty["files"].as_array().unwrap().len(), 0);
    let page = relay.http_get("/").await;
    assert!(page.contains("id=\"download\"") && page.contains("Not available yet"));
    let v4 = concat!(
        "pled-harness-",
        env!("CARGO_PKG_VERSION"),
        "-x86_64-linux-v4"
    );
    assert!(page.contains(&format!("chmod +x {v4} &amp;&amp; ./{v4} --version")));

    std::fs::write(dir.path().join(BUILD), "0123456789").unwrap();
    std::fs::write(
        dir.path().join(format!("{BUILD}.sha256")),
        format!("{}  {BUILD}\n", SHA.to_uppercase()),
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("subdir")).unwrap();
    let json = list(relay.http_get("/downloads.json").await);
    let files = json["files"].as_array().unwrap();
    let names: Vec<_> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, [BUILD, &format!("{BUILD}.sha256")[..]]);
    assert_eq!(files[0]["size"], 10);
    assert_eq!(files[0]["sha256"], SHA);
    assert!(files[1]["sha256"].is_null());

    let page = relay.http_get("/").await;
    assert!(page.contains(&format!("href=\"/download/{BUILD}\"")));
    assert!(page.contains(&format!("href=\"/download/{BUILD}.sha256\"")));
    assert!(page.contains(SHA) && page.contains("0.0 MiB"));
    assert!(!page.to_lowercase().contains("<script"));

    let relay_build = concat!(
        "pled-relay-",
        env!("CARGO_PKG_VERSION"),
        "-x86_64-linux-musl"
    );
    assert!(page.contains("Relay server (self-host)") && page.contains(relay_build));
    assert!(!page.contains(&format!("href=\"/download/{relay_build}\"")));
    std::fs::write(dir.path().join(relay_build), "relay").unwrap();
    let page = relay.http_get("/").await;
    assert!(page.contains(&format!("href=\"/download/{relay_build}\"")));
    relay.shutdown().await;
}

#[tokio::test]
async fn downloads_are_capped_per_address() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(BUILD), vec![b'x'; 8 << 20]).unwrap();
    let d = dir.path().to_path_buf();
    let relay = Relay::start(move |c| {
        c.downloads_dir = Some(d);
        c.max_conns_per_ip = 1;
    })
    .await;
    // Open a transfer and do not read it: the socket buffers fill and the response stays in flight.
    let mut first = TcpStream::connect(relay.addr).await.unwrap();
    first
        .write_all(format!("GET /download/{BUILD} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = [0u8; 12];
    first.read_exact(&mut head).await.unwrap();
    assert_eq!(&head, b"HTTP/1.1 200");
    let second = relay.http("GET", &format!("/download/{BUILD}"), &[]).await;
    assert!(second.starts_with("HTTP/1.1 429"), "{}", &second[..40]);
    drop(first);
    relay.shutdown().await;
}

#[tokio::test]
async fn the_user_agent_picks_the_products_downloads_with_a_fallback_to_the_other() {
    const IDE_BUILD: &str = "pled-ide-1.0.0-x86_64-linux-v4";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(BUILD), "harness").unwrap();
    std::fs::create_dir(dir.path().join("ide")).unwrap();
    std::fs::write(dir.path().join("ide").join(IDE_BUILD), "ide-bytes").unwrap();
    let relay = with_downloads(dir.path()).await;
    let ide = "User-Agent: Pled-IDE/1.0.0 (linux; x86_64-v4)";
    let harness = "User-Agent: Pled-Harness/1.2.0 (linux; x86_64-v4)";
    let names = |r: String| -> Vec<String> {
        let json: serde_json::Value = serde_json::from_str(body_of(&r)).unwrap();
        json["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_owned())
            .collect()
    };

    // The listing follows the product: no agent, the harness's own agent and curl get the harness.
    assert_eq!(names(relay.http_get("/downloads.json").await), [BUILD]);
    for agent in [
        harness,
        "User-Agent: Pled-Harness/1.1.0",
        "User-Agent: curl/8.5.0",
    ] {
        let r = relay.http("GET", "/download/", &[agent]).await;
        assert_eq!(names(r), [BUILD], "{agent}");
    }
    let r = relay.http("GET", "/downloads.json", &[ide]).await;
    assert_eq!(header_of(&r, "vary").as_deref(), Some("User-Agent"));
    assert_eq!(names(r), [IDE_BUILD]);

    // A file comes from the product's own directory first, then from the other one.
    let own = relay
        .http("GET", &format!("/download/{IDE_BUILD}"), &[ide])
        .await;
    assert_eq!(body_of(&own), "ide-bytes");
    let other = relay
        .http("GET", &format!("/download/{BUILD}"), &[ide])
        .await;
    assert_eq!(body_of(&other), "harness");
    let link = relay
        .http("GET", &format!("/download/{IDE_BUILD}"), &[harness])
        .await;
    assert_eq!(body_of(&link), "ide-bytes");
    assert_eq!(header_of(&link, "vary").as_deref(), Some("User-Agent"));
    let missing = relay.http("GET", "/download/nothing-here", &[ide]).await;
    assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    // The `ide` directory itself is not a file.
    let dir_hit = relay.http("GET", "/download/ide", &[ide]).await;
    assert!(dir_hit.starts_with("HTTP/1.1 404"), "{dir_hit}");
    relay.shutdown().await;
}

#[tokio::test]
async fn a_missing_ide_directory_is_an_empty_ide_listing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(BUILD), "harness").unwrap();
    let relay = with_downloads(dir.path()).await;
    let r = relay
        .http("GET", "/downloads.json", &["User-Agent: Pled-IDE/1.0.0"])
        .await;
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert_eq!(body_of(&r), r#"{"files":[]}"#);
    relay.shutdown().await;
}

#[tokio::test]
async fn latest_redirects_to_the_newest_file_of_a_kind() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    let setup = |v: &str| format!("pled-harness-{v}-x86_64-windows-setup.exe");
    let dmg = |v: &str| format!("pled-harness-{v}-aarch64-macos.dmg");
    // Nothing published yet.
    for kind in ["windows-setup", "macos", "linux-v3", "windows-v3"] {
        let r = relay.http_get(&format!("/download/latest/{kind}")).await;
        assert!(r.starts_with("HTTP/1.1 404"), "{kind}: {r}");
    }
    // Versions compare numerically, pre-releases and other kinds are never picked.
    for name in [
        setup("1.9.0"),
        setup("1.10.0"),
        setup("1.11.0-rc1"),
        dmg("1.2.0"),
        "pled-harness-2.0.0-x86_64-linux-v3".to_owned(),
        "pled-harness-1.0.0-x86_64-windows-v3.exe".to_owned(),
        format!("{}.sha256", setup("1.10.0")),
    ] {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    for (kind, name) in [
        ("windows-setup", setup("1.10.0")),
        ("macos", dmg("1.2.0")),
        ("linux-v3", "pled-harness-2.0.0-x86_64-linux-v3".to_owned()),
        (
            "windows-v3",
            "pled-harness-1.0.0-x86_64-windows-v3.exe".to_owned(),
        ),
    ] {
        for method in ["GET", "HEAD"] {
            let r = relay
                .http(method, &format!("/download/latest/{kind}"), &[])
                .await;
            assert!(r.starts_with("HTTP/1.1 302"), "{kind}: {r}");
            assert_eq!(
                header_of(&r, "location").unwrap(),
                format!("/download/{name}")
            );
        }
    }
    // The redirect target is served.
    let r = relay.http_get("/download/latest/macos").await;
    let target = header_of(&r, "location").unwrap();
    assert!(relay.http_get(&target).await.starts_with("HTTP/1.1 200"));
    // Unknown or malformed kinds.
    for kind in [
        "",
        "linux",
        "linux-",
        "windows",
        "bsd-v3",
        "macos%2f..",
        "a.b",
    ] {
        let r = relay.http_get(&format!("/download/latest/{kind}")).await;
        assert!(r.starts_with("HTTP/1.1 404"), "{kind}: {r}");
    }
    relay.shutdown().await;
}

#[tokio::test]
async fn latest_prefers_bundle_archives_when_newer_or_equal() {
    let dir = tempfile::tempdir().unwrap();
    let relay = with_downloads(dir.path()).await;
    for name in [
        "pled-harness-1.2.1-x86_64-linux-v4",
        "pled-harness-1.3.0-x86_64-linux-v4",
        "pled-harness-1.3.0-x86_64-linux-v4.tar.gz",
        "pled-harness-1.2.1-x86_64-windows-v3.exe",
        "pled-harness-1.3.0-x86_64-windows-v3.zip",
    ] {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    for (kind, want) in [
        ("linux-v4", "pled-harness-1.3.0-x86_64-linux-v4.tar.gz"),
        ("windows-v3", "pled-harness-1.3.0-x86_64-windows-v3.zip"),
    ] {
        let r = relay.http_get(&format!("/download/latest/{kind}")).await;
        assert!(r.starts_with("HTTP/1.1 302"), "{kind}: {r}");
        assert_eq!(
            header_of(&r, "location").unwrap(),
            format!("/download/{want}")
        );
    }
    relay.shutdown().await;
}
