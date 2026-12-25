//! Bug-report and feedback HTTP endpoints end to end against a local relay.

use std::net::SocketAddr;
use std::path::PathBuf;

use pled_harness_relay::config::Config;
use pled_harness_telemetry_wire::{
    App, BUG_REPORT_SCHEMA, BugCategory, BugReport, FEEDBACK_SCHEMA, FeedbackCategory,
    FeedbackReport, ReportReceipt, ReportSource, System,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

struct Relay {
    addr: SocketAddr,
    dir: TempDir,
    _stop: oneshot::Sender<()>,
}

impl Relay {
    async fn start(enabled: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            telemetry_dir: enabled.then(|| dir.path().join("telemetry")),
            ..Config::default()
        };
        let listener = TcpListener::bind(cfg.bind).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel::<()>();
        tokio::spawn(pled_harness_relay::serve(listener, cfg, async {
            let _ = rx.await;
        }));
        Self {
            addr,
            dir,
            _stop: stop,
        }
    }

    fn reports_dir(&self) -> PathBuf {
        self.dir.path().join("telemetry").join("reports")
    }

    async fn post_json(&self, path: &str, body: &[u8]) -> (u16, String) {
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(body).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8_lossy(&out).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (status, body.to_owned())
    }
}

fn bug(id: &str, desc: &str) -> BugReport {
    BugReport {
        schema: BUG_REPORT_SCHEMA,
        report_id: id.into(),
        source: ReportSource::SlashCommand,
        category: BugCategory::Ui,
        title: "Dialog alignment".into(),
        description: desc.into(),
        app: App {
            version: "1.2.1".into(),
            commit: "abc1234".into(),
            variant: "dev".into(),
            frontends: vec!["gui".into()],
        },
        system: System {
            os: "linux".into(),
            kernel: "6.8.0".into(),
            distro: None,
            libc: "glibc".into(),
            libc_version: None,
            display: "wayland".into(),
            cpu_level: "x86-64-v3".into(),
            cpu_features: vec![],
            cores: 4,
            ram_gib: 8,
        },
        diagnostics: None,
    }
}

#[tokio::test]
async fn stores_valid_bug_report_and_feedback_without_ip() {
    let relay = Relay::start(true).await;
    let id = "0123456789abcdef".repeat(2);
    let body = serde_json::to_vec(&bug(&id, "Buttons overlap on narrow view.")).unwrap();
    let (status, resp) = relay.post_json("/v1/bugreport", &body).await;
    assert_eq!(status, 201, "{resp}");
    let receipt: ReportReceipt = serde_json::from_str(&resp).unwrap();
    assert_eq!(receipt.id, id);

    let saved = std::fs::read_to_string(relay.reports_dir().join("bugreports.jsonl")).unwrap();
    assert!(saved.contains(&id));
    assert!(!saved.contains("127.0.0.1"));

    let fb = FeedbackReport {
        schema: FEEDBACK_SCHEMA,
        report_id: "fedcba9876543210".repeat(2),
        source: ReportSource::Cli,
        category: FeedbackCategory::Feature,
        message: "Please add export filters.".into(),
        app: App {
            version: "1.2.1".into(),
            commit: "abc1234".into(),
            variant: "dev".into(),
            frontends: vec!["gui".into()],
        },
        os: "linux".into(),
    };
    let (fb_status, fb_resp) = relay
        .post_json("/v1/feedback", &serde_json::to_vec(&fb).unwrap())
        .await;
    assert_eq!(fb_status, 201, "{fb_resp}");
    let fb_saved = std::fs::read_to_string(relay.reports_dir().join("feedback.jsonl")).unwrap();
    assert!(fb_saved.contains("export filters"));
}

#[tokio::test]
async fn rejects_secret_payload_and_disabled_store() {
    let relay = Relay::start(true).await;
    let id = "0123456789abcdef".repeat(2);
    let leaky = serde_json::to_vec(&bug(&id, "oops leaked sk-ant-api03-secret12")).unwrap();
    let (status, resp) = relay.post_json("/v1/bugreport", &leaky).await;
    assert_eq!(status, 422, "{resp}");

    let off = Relay::start(false).await;
    let ok = serde_json::to_vec(&bug(&id, "Clean description text here.")).unwrap();
    let (off_status, _) = off.post_json("/v1/bugreport", &ok).await;
    assert_eq!(off_status, 404);
}
