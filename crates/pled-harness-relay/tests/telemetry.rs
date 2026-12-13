//! Telemetry routes end to end: the real server on 127.0.0.1:0 with a temp directory.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pled_harness_relay::config::Config;
use pled_harness_relay::proxy::TrustedProxies;
use pled_harness_telemetry_wire::{Crash, ErrorCount, ModelUse, Report, SCHEMA, ToolUse};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

const ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

struct Relay {
    addr: SocketAddr,
    dir: TempDir,
    _stop: oneshot::Sender<()>,
}

struct Resp {
    status: u16,
    head: String,
    body: String,
}

impl Relay {
    /// `dir_name`: the telemetry directory inside the temp dir (not created by the test).
    async fn start(on: bool, edit: impl FnOnce(&mut Config, &Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let tdir = dir.path().join("telemetry");
        let mut cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            telemetry_dir: on.then(|| tdir.clone()),
            ..Config::default()
        };
        edit(&mut cfg, &tdir);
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

    fn tdir(&self) -> PathBuf {
        self.dir.path().join("telemetry")
    }

    fn file(&self, id: &str) -> PathBuf {
        self.tdir().join(format!("{id}.jsonl"))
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

    async fn post(&self, id: &str, body: &[u8]) -> Resp {
        self.post_as(id, body, &[]).await
    }

    async fn post_as(&self, id: &str, body: &[u8], extra: &[&str]) -> Resp {
        let mut h = vec!["Content-Type: application/json"];
        h.extend_from_slice(extra);
        self.req("POST", &format!("/v1/telemetry/{id}"), &h, body)
            .await
    }

    async fn get(&self, path: &str) -> Resp {
        self.req("GET", path, &[], b"").await
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn report() -> Report {
    let mut r = Report {
        schema: SCHEMA,
        period_start: 1_700_000_000,
        period_end: 1_700_086_400,
        ..Report::default()
    };
    r.app.version = "1.2.3".into();
    r.app.commit = "abc1234".into();
    r.app.variant = "v3".into();
    r.app.frontends = vec!["gui".into()];
    r.system.os = "linux".into();
    r.system.kernel = "6.8.0-45-generic".into();
    r.system.distro = Some("void".into());
    r.system.libc = "glibc".into();
    r.system.libc_version = Some("2.39".into());
    r.system.display = "wayland".into();
    r.system.cpu_level = "x86-64-v3".into();
    r.system.cores = 16;
    r.system.ram_gib = 32;
    r.models = vec![ModelUse {
        provider: "openai".into(),
        model: "gpt-x".into(),
        turns: 40,
        failed_turns: 10,
    }];
    r.tools = vec![ToolUse {
        tool: "read".into(),
        calls: 8,
        failed: 2,
    }];
    r.bash.runs = 5;
    r.bash.failed = 1;
    r.errors = vec![ErrorCount {
        kind: "provider_rate_limited".into(),
        count: 3,
    }];
    r.crashes = vec![Crash {
        at: 1_700_050_000,
        location: "crates/x/src/y.rs:12".into(),
        version: "1.2.3".into(),
    }];
    r
}

fn json(r: &Report) -> Vec<u8> {
    serde_json::to_vec(r).unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    match fs::read_dir(dir) {
        Ok(rd) => rd
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn off_by_default_everything_404() {
    let relay = Relay::start(false, |_, _| {}).await;
    assert_eq!(relay.post(ID, &json(&report())).await.status, 404);
    assert_eq!(relay.get(&format!("/telemetry/{ID}")).await.status, 404);
    assert_eq!(relay.get(&format!("/v1/telemetry/{ID}")).await.status, 404);
    assert_eq!(
        relay
            .req("DELETE", &format!("/v1/telemetry/{ID}"), &[], b"")
            .await
            .status,
        404
    );
    assert_eq!(
        relay
            .req("POST", &format!("/telemetry/{ID}/delete"), &[], b"")
            .await
            .status,
        404
    );
    assert!(!relay.tdir().exists());
}

#[tokio::test]
async fn legacy_frontend_report_is_stored_and_listed() {
    let relay = Relay::start(true, |_, _| {}).await;
    let before = now();
    let mut legacy = report();
    legacy.app.frontends.push("tui".into());
    let resp = relay.post(ID, &json(&legacy)).await;
    assert_eq!(resp.status, 204, "{}", resp.head);
    // The directory did not exist: it was created.
    let stored = lines(&relay.file(ID));
    assert_eq!(stored.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&stored[0]).unwrap();
    assert!(v["received"].as_u64().unwrap() >= before);
    assert_eq!(v["report"]["models"][0]["model"], "gpt-x");
    // No address anywhere in the file.
    assert!(!stored[0].contains("127.0.0.1"));

    let listed = relay.get(&format!("/v1/telemetry/{ID}")).await;
    assert_eq!(listed.status, 200);
    assert!(
        listed
            .head
            .to_ascii_lowercase()
            .contains("application/json")
    );
    let v: serde_json::Value = serde_json::from_str(&listed.body).unwrap();
    assert_eq!(v["reports"].as_array().unwrap().len(), 1);
    assert_eq!(
        v["reports"][0]["report"]["app"]["frontends"],
        serde_json::json!(["gui", "tui"])
    );
    let empty = relay.get(&format!("/v1/telemetry/{OTHER}")).await;
    assert_eq!(empty.status, 200);
    assert_eq!(empty.body.trim(), r#"{"reports":[]}"#);
}

#[tokio::test]
async fn the_product_comes_from_the_user_agent_and_shows_on_the_page() {
    let relay = Relay::start(true, |_, _| {}).await;
    let body = json(&report());
    for agent in [
        "User-Agent: Pled-IDE/1.0.0 (linux; x86_64-v4)",
        "User-Agent: Pled-Harness/1.2.0 (linux; x86_64-v4)",
        "User-Agent: Pled-Harness/1.1.0",
    ] {
        assert_eq!(
            relay.post_as(ID, &body, &[agent]).await.status,
            204,
            "{agent}"
        );
    }
    assert_eq!(relay.post(ID, &body).await.status, 204, "no agent at all");

    let products: Vec<String> = lines(&relay.file(ID))
        .iter()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            v["product"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(products, ["ide", "harness", "harness", "harness"]);

    let listed = relay.get(&format!("/v1/telemetry/{ID}")).await;
    let v: serde_json::Value = serde_json::from_str(&listed.body).unwrap();
    assert_eq!(v["reports"][0]["product"], "ide");

    let page = relay.get(&format!("/telemetry/{ID}")).await;
    assert!(page.body.contains("Pled IDE") && page.body.contains("Pled Harness"));
    assert!(page.body.contains("https://pled.sh/telemetry"));
}

#[tokio::test]
async fn a_line_stored_before_the_product_existed_counts_as_the_harness() {
    let relay = Relay::start(true, |_, _| {}).await;
    let line: serde_json::Value =
        serde_json::json!({"received": now(), "report": serde_json::to_value(report()).unwrap()});
    assert!(line.get("product").is_none());
    fs::create_dir_all(relay.tdir()).unwrap();
    fs::write(relay.file(ID), format!("{line}\n")).unwrap();

    let listed = relay.get(&format!("/v1/telemetry/{ID}")).await;
    let v: serde_json::Value = serde_json::from_str(&listed.body).unwrap();
    assert_eq!(v["reports"][0]["product"], "harness");
}

#[tokio::test]
async fn bad_requests_store_nothing() {
    let relay = Relay::start(true, |_, _| {}).await;
    let good = json(&report());
    // ids: uppercase, short, long, traversal
    for id in ["0123456789ABCDEF", "0123", "0123456789abcdef0", "..%2Fetc"] {
        let r = relay.post(id, &good).await;
        assert!((400..500).contains(&r.status), "{id}: {}", r.status);
    }
    // oversize body
    let mut big = report();
    big.app.version = "x".repeat(70_000);
    assert_eq!(relay.post(ID, &json(&big)).await.status, 413);
    // unknown field
    let mut v: serde_json::Value = serde_json::from_slice(&good).unwrap();
    v["hostname"] = "box".into();
    assert_eq!(relay.post(ID, v.to_string().as_bytes()).await.status, 422);
    // unknown field nested
    let mut v: serde_json::Value = serde_json::from_slice(&good).unwrap();
    v["system"]["ip"] = "1.2.3.4".into();
    assert_eq!(relay.post(ID, v.to_string().as_bytes()).await.status, 422);
    // wrong schema
    let mut wrong = report();
    wrong.schema = SCHEMA + 1;
    assert_eq!(relay.post(ID, &json(&wrong)).await.status, 422);
    // a string over the schema cap
    let mut long = report();
    long.models[0].model = "m".repeat(200);
    assert_eq!(relay.post(ID, &json(&long)).await.status, 422);
    // not JSON, and the wrong content type
    assert_eq!(relay.post(ID, b"nope").await.status, 422);
    let r = relay
        .req(
            "POST",
            &format!("/v1/telemetry/{ID}"),
            &["Content-Type: text/plain"],
            &good,
        )
        .await;
    assert_eq!(r.status, 415);
    assert!(
        files(&relay.tdir()).is_empty(),
        "{:?}",
        files(&relay.tdir())
    );
}

fn old_line(received: u64, pad: usize) -> String {
    format!(r#"{{"received":{received},"pad":"{}"}}"#, "p".repeat(pad))
}

#[tokio::test]
async fn caps_drop_the_oldest() {
    let t = now();
    let relay = Relay::start(true, |_, tdir| {
        fs::create_dir_all(tdir).unwrap();
        // 500 stored reports: one more makes 501.
        let body: String = (0..500).map(|i| old_line(t - 1000 + i, 0) + "\n").collect();
        fs::write(tdir.join(format!("{ID}.jsonl")), body).unwrap();
        // 40 lines of 60 KB: 2.4 MiB, over the byte cap.
        let body: String = (0..40)
            .map(|i| old_line(t - 1000 + i, 60_000) + "\n")
            .collect();
        fs::write(tdir.join(format!("{OTHER}.jsonl")), body).unwrap();
    })
    .await;
    assert_eq!(relay.post(ID, &json(&report())).await.status, 204);
    let l = lines(&relay.file(ID));
    assert_eq!(l.len(), 500);
    assert!(
        l[0].starts_with(&format!("{{\"received\":{},", t - 999)),
        "oldest dropped"
    );
    assert!(l[499].contains("gpt-x"), "newest is last");

    assert_eq!(relay.post(OTHER, &json(&report())).await.status, 204);
    let size = fs::metadata(relay.file(OTHER)).unwrap().len();
    assert!(size <= 2 << 20, "{size}");
    let l = lines(&relay.file(OTHER));
    assert!(l.len() < 41 && l.last().unwrap().contains("gpt-x"));
    assert!(files(&relay.tdir()).iter().all(|f| f.ends_with(".jsonl")));
}

#[tokio::test]
async fn rate_limit_per_client_address() {
    let relay = Relay::start(true, |c, _| {
        c.trusted_proxies = TrustedProxies::parse(&["127.0.0.1"]).unwrap();
    })
    .await;
    let body = json(&report());
    let a = ["X-Forwarded-For: 203.0.113.7"];
    for i in 0..30 {
        let r = relay.post_as(ID, &body, &a).await;
        assert_eq!(r.status, 204, "post {i}");
    }
    assert_eq!(relay.post_as(ID, &body, &a).await.status, 429);
    // Another client behind the same trusted proxy has its own budget.
    assert_eq!(
        relay
            .post_as(ID, &body, &["X-Forwarded-For: 203.0.113.8"])
            .await
            .status,
        204
    );
    assert_eq!(lines(&relay.file(ID)).len(), 31);
}

#[tokio::test]
async fn page_shows_totals_and_escapes() {
    let relay = Relay::start(true, |_, _| {}).await;
    let mut r = report();
    r.models[0].model = "<script>alert(1)</script>".into();
    r.errors[0].kind = "a&b\"c".into();
    r.crashes[0].location = "<img src=x>".into();
    assert_eq!(relay.post(ID, &json(&r)).await.status, 204);
    assert_eq!(relay.post(ID, &json(&report())).await.status, 204);

    let page = relay.get(&format!("/telemetry/{ID}")).await;
    assert_eq!(page.status, 200);
    let head = page.head.to_ascii_lowercase();
    assert!(head.contains("content-security-policy"), "{head}");
    assert!(head.contains("form-action 'self'") && head.contains("default-src 'none'"));
    assert!(head.contains("no-store"));
    let b = &page.body;
    assert!(!b.contains("<script"), "no scripts at all");
    assert!(b.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(b.contains("a&amp;b&quot;c"));
    assert!(b.contains("&lt;img src=x&gt;"));
    assert!(!b.contains("<img src=x>"));
    // totals: gpt-x 40 turns 25.0% failed; read 16 calls 75.0% ok; bash 10 runs 80.0%
    assert!(
        b.contains("<td class=\"num\">40</td><td class=\"num\">25.0%</td>"),
        "{b}"
    );
    assert!(b.contains("<td class=\"num\">16</td><td class=\"num\">75.0%</td>"));
    assert!(b.contains("<td class=\"num\">10</td><td class=\"num\">80.0%</td>"));
    assert!(b.contains("provider_rate_limited") && b.contains("2023-11-14"));
    assert!(b.contains("6.8.0-45-generic") && b.contains("glibc 2.39") && b.contains("32 GiB"));
    assert!(b.contains("Delete all data for this id"));
    assert!(b.contains(&format!("action=\"/telemetry/{ID}/delete\"")));

    // an id with nothing stored, and a malformed one
    let none = relay.get(&format!("/telemetry/{OTHER}")).await;
    assert_eq!(none.status, 200);
    assert!(none.body.contains("Nothing is stored"));
    assert!(!none.body.contains("Delete all data"));
    assert_eq!(relay.get("/telemetry/nope").await.status, 404);
}

#[tokio::test]
async fn delete_by_api_and_by_form() {
    let relay = Relay::start(true, |_, _| {}).await;
    let body = json(&report());
    assert_eq!(relay.post(ID, &body).await.status, 204);
    assert_eq!(relay.post(OTHER, &body).await.status, 204);
    let r = relay
        .req("DELETE", &format!("/v1/telemetry/{ID}"), &[], b"")
        .await;
    assert_eq!(r.status, 204);
    assert!(!relay.file(ID).exists() && relay.file(OTHER).exists());
    // deleting what is not there is fine
    assert_eq!(
        relay
            .req("DELETE", &format!("/v1/telemetry/{ID}"), &[], b"")
            .await
            .status,
        204
    );

    let r = relay
        .req("POST", &format!("/telemetry/{OTHER}/delete"), &[], b"")
        .await;
    assert_eq!(r.status, 303, "{}", r.head);
    assert!(
        r.head
            .to_ascii_lowercase()
            .contains(&format!("location: /telemetry/{OTHER}?deleted=1")),
        "{}",
        r.head
    );
    assert!(!relay.file(OTHER).exists());
    let page = relay.get(&format!("/telemetry/{OTHER}?deleted=1")).await;
    assert!(page.body.contains("Deleted.") && page.body.contains("Nothing is stored"));
    let page = relay.get(&format!("/telemetry/{OTHER}")).await;
    assert!(!page.body.contains("Deleted."));
}

#[tokio::test]
async fn retention_prunes_old_reports() {
    let day = 24 * 3600;
    let t = now();
    let relay = Relay::start(true, |_, tdir| {
        fs::create_dir_all(tdir).unwrap();
        let body = format!(
            "{}\n{}\n",
            old_line(t - 181 * day, 0),
            old_line(t - 179 * day, 0)
        );
        fs::write(tdir.join(format!("{ID}.jsonl")), body).unwrap();
        // Only expired lines: the startup sweep removes the whole file.
        fs::write(
            tdir.join(format!("{OTHER}.jsonl")),
            old_line(t - 400 * day, 0) + "\n",
        )
        .unwrap();
        fs::write(tdir.join(format!("{OTHER}.jsonl.tmp")), "half").unwrap();
    })
    .await;
    // The sweep runs right at startup, in the background.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while relay.file(OTHER).exists() || relay.tdir().join(format!("{OTHER}.jsonl.tmp")).exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "startup sweep did not run"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The other file was pruned by the sweep too (its fresh line stays, parsed or not).
    let l = lines(&relay.file(ID));
    assert_eq!(l.len(), 1);
    assert!(l[0].contains(&format!("{}", t - 179 * day)));

    // Touching a file prunes it: an old line written after startup goes at the next POST.
    let mut text = fs::read_to_string(relay.file(ID)).unwrap();
    text.push_str(&(old_line(t - 200 * day, 0) + "\n"));
    fs::write(relay.file(ID), text).unwrap();
    assert_eq!(relay.post(ID, &json(&report())).await.status, 204);
    let l = lines(&relay.file(ID));
    assert_eq!(l.len(), 2);
    assert!(!l.iter().any(|x| x.contains(&format!("{}", t - 200 * day))));
}
