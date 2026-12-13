//! The alive counter end to end: the real server on 127.0.0.1:0 with a temp directory.

use std::net::SocketAddr;
use std::path::PathBuf;

use pled_harness_relay::config::Config;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";

struct Relay {
    addr: SocketAddr,
    dir: TempDir,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

struct Resp {
    status: u16,
    head: String,
    body: String,
}

impl Relay {
    async fn start(on: bool) -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), on).await
    }

    async fn start_in(dir: TempDir, on: bool) -> Self {
        let cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            telemetry_dir: on.then(|| dir.path().join("telemetry")),
            ..Config::default()
        };
        let listener = TcpListener::bind(cfg.bind).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel::<()>();
        let task = tokio::spawn(pled_harness_relay::serve(listener, cfg, async {
            let _ = rx.await;
        }));
        Self {
            addr,
            dir,
            stop: Some(stop),
            task: Some(task),
        }
    }

    /// Stops the server (it saves the snapshot) and hands back the temp dir.
    async fn stop(mut self) -> TempDir {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        self.dir
    }

    async fn req(&self, method: &str, path: &str, headers: &[&str], body: &[u8]) -> Resp {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for h in headers {
            head.push_str(h);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).await.unwrap();
        let _ = s.write_all(body).await;
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out).await;
        let text = String::from_utf8_lossy(&out).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        Resp {
            status,
            head: head.to_owned(),
            body: body.to_owned(),
        }
    }

    async fn ping(&self, token: &str) -> Resp {
        let body = format!(r#"{{"token":"{token}"}}"#);
        self.req(
            "POST",
            "/v1/alive",
            &["Content-Type: application/json"],
            body.as_bytes(),
        )
        .await
    }

    async fn count(&self) -> u64 {
        let resp = self.req("GET", "/v1/alive", &[], b"").await;
        assert_eq!(resp.status, 200, "{}", resp.head);
        let v: serde_json::Value = serde_json::from_str(&resp.body).unwrap();
        v["count"].as_u64().unwrap()
    }

    fn snapshot(dir: &TempDir) -> PathBuf {
        dir.path().join("telemetry").join("alive.bin")
    }
}

#[tokio::test]
async fn off_without_a_directory_everything_404() {
    let relay = Relay::start(false).await;
    assert_eq!(relay.ping(TOKEN).await.status, 404);
    assert_eq!(relay.req("GET", "/v1/alive", &[], b"").await.status, 404);
}

#[tokio::test]
async fn the_count_is_cached_for_a_minute() {
    let relay = Relay::start(true).await;
    assert_eq!(relay.count().await, 0);
    assert_eq!(relay.ping(TOKEN).await.status, 204);
    assert_eq!(relay.ping(TOKEN).await.status, 204);
    assert_eq!(relay.ping(OTHER).await.status, 204);
    // The first count is cached for a minute: it still says 0 here.
    let resp = relay.req("GET", "/v1/alive", &[], b"").await;
    assert!(
        resp.head.to_ascii_lowercase().contains("max-age=60"),
        "{}",
        resp.head
    );
    assert_eq!(resp.body.trim(), r#"{"count":0}"#);
}

#[tokio::test]
async fn a_fresh_relay_counts_what_was_posted() {
    let relay = Relay::start(true).await;
    relay.ping(TOKEN).await;
    relay.ping(OTHER).await;
    relay.ping(OTHER).await;
    assert_eq!(relay.count().await, 2);
}

#[tokio::test]
async fn bad_requests_are_refused() {
    let relay = Relay::start(true).await;
    let json = ["Content-Type: application/json"];
    assert_eq!(relay.ping("short").await.status, 400);
    assert_eq!(relay.ping(&TOKEN.to_uppercase()).await.status, 400);
    assert_eq!(
        relay
            .req("POST", "/v1/alive", &json, b"not json")
            .await
            .status,
        422
    );
    let extra = format!(r#"{{"token":"{TOKEN}","ip":"1.2.3.4"}}"#);
    assert_eq!(
        relay
            .req("POST", "/v1/alive", &json, extra.as_bytes())
            .await
            .status,
        422
    );
    let body = format!(r#"{{"token":"{TOKEN}"}}"#);
    assert_eq!(
        relay
            .req("POST", "/v1/alive", &[], body.as_bytes())
            .await
            .status,
        415
    );
    let big = vec![b' '; 4096];
    assert_eq!(
        relay.req("POST", "/v1/alive", &json, &big).await.status,
        413
    );
    assert_eq!(relay.count().await, 0);
}

#[tokio::test]
async fn the_snapshot_survives_a_restart_and_holds_no_address() {
    let relay = Relay::start(true).await;
    assert_eq!(relay.ping(TOKEN).await.status, 204);
    let dir = relay.stop().await;
    let bytes = std::fs::read(Relay::snapshot(&dir)).unwrap();
    assert_eq!(bytes.len(), 24, "one token and its time, nothing else");
    assert_eq!(
        &bytes[..16],
        &0x0123456789abcdef0123456789abcdefu128.to_be_bytes()
    );

    let again = Relay::start_in(dir, true).await;
    assert_eq!(again.count().await, 1);
}

#[tokio::test]
async fn pings_are_limited_per_address() {
    let relay = Relay::start(true).await;
    let mut limited = false;
    for i in 0..130u32 {
        let token = format!("{i:032x}");
        if relay.ping(&token).await.status == 429 {
            limited = true;
            break;
        }
    }
    assert!(limited, "an address cannot post without bound");
}
