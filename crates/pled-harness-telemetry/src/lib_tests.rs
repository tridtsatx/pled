use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pled_harness_telemetry_wire::{Crash, ID_HEX_LEN, MAX_LIST, Report, valid_id};
use pled_harness_types::{ClientFrontend, TelemetryConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

use crate::counters::{Counters, ToolClass};
use crate::crash::{self, HookEnv, MAX_CRASHES};
use crate::files::Files;
use crate::service::{PERIOD_SECS, Telemetry, backoff_secs};
use crate::{id, report, system};

const T0: u64 = 1_800_000_000;

fn telemetry(dir: &std::path::Path) -> Telemetry {
    Telemetry::new(dir.to_path_buf(), "1.2.0+abc1234.dirty")
}

fn config(enabled: bool, url: &str) -> TelemetryConfig {
    TelemetryConfig {
        enabled,
        url: url.to_string(),
        ..TelemetryConfig::default()
    }
}

fn enabled(dir: &std::path::Path, url: &str) -> Telemetry {
    let t = telemetry(dir);
    t.apply(&config(true, url), Some("none"), T0).unwrap();
    t
}

// --- id ---------------------------------------------------------------------------------

#[test]
fn generated_ids_are_valid_and_distinct() {
    let a = id::generate();
    let b = id::generate();
    assert_eq!(a.len(), ID_HEX_LEN);
    assert!(valid_id(&a) && valid_id(&b));
    assert_ne!(a, b);
}

#[cfg(unix)]
#[test]
fn the_id_file_is_private_and_reloads() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), "http://127.0.0.1:9");
    let files = Files::in_dir(dir.path());
    let mode = std::fs::metadata(&files.id).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let first = t.status().id.unwrap();
    assert_eq!(id::load(&files.id).as_deref(), Some(first.as_str()));
    // A new process keeps the id; "new id" replaces it.
    let again = enabled(dir.path(), "http://127.0.0.1:9");
    assert_eq!(again.status().id.as_deref(), Some(first.as_str()));
    again.new_id().unwrap();
    assert_ne!(again.status().id.unwrap(), first);
}

#[test]
fn a_broken_id_file_is_replaced_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files::in_dir(dir.path());
    std::fs::write(&files.id, "not-an-id").unwrap();
    let t = enabled(dir.path(), "http://127.0.0.1:9");
    assert!(valid_id(&t.status().id.unwrap()));
}

// --- counters ---------------------------------------------------------------------------

#[test]
fn a_custom_provider_is_reported_as_custom() {
    let mut c = Counters::default();
    c.turn("anthropic", "claude-x", true, false);
    c.turn("my-company-llm", "secret-finetune-7", false, true);
    c.turn("another-private", "other-model", false, false);
    assert_eq!(c.models.len(), 2);
    let custom = c.models.iter().find(|m| m.provider == "custom").unwrap();
    assert_eq!(custom.model, "custom");
    assert_eq!((custom.turns, custom.failed_turns), (2, 1));
    let json = serde_json::to_string(&c).unwrap();
    assert!(!json.contains("my-company") && !json.contains("secret-finetune"));
}

#[test]
fn mcp_and_plugin_tools_collapse_and_builtins_keep_their_name() {
    let mut c = Counters::default();
    c.tool("read", ToolClass::Builtin, false);
    c.tool("read", ToolClass::Builtin, true);
    c.tool("github__create_issue", ToolClass::Mcp, false);
    c.tool("slack__post", ToolClass::Mcp, true);
    c.tool("my_plugin_tool", ToolClass::Plugin, false);
    let get = |name: &str| c.tools.iter().find(|t| t.tool == name).unwrap().clone();
    assert_eq!((get("read").calls, get("read").failed), (2, 1));
    assert_eq!((get("mcp").calls, get("mcp").failed), (2, 1));
    assert_eq!(get("plugin").calls, 1);
    assert_eq!(c.tools.len(), 3);
}

#[test]
fn lists_and_names_are_capped() {
    let mut c = Counters::default();
    for i in 0..MAX_LIST + 20 {
        c.turn("openrouter", &format!("model-{i}"), true, false);
        c.error(&format!("kind_{i}"));
        c.tool(&format!("tool{i}"), ToolClass::Builtin, false);
    }
    assert_eq!(c.models.len(), MAX_LIST);
    assert_eq!(c.errors.len(), MAX_LIST);
    assert_eq!(c.tools.len(), MAX_LIST);
    // A known key still counts when the list is full.
    c.turn("openrouter", "model-0", true, false);
    assert_eq!(c.models[0].turns, 2);

    let long = "é".repeat(200);
    let mut c = Counters::default();
    c.turn("openrouter", &long, true, false);
    assert!(c.models[0].model.len() <= pled_harness_telemetry_wire::MAX_STR);

    let mut c = Counters::default();
    c.models.push(pled_harness_telemetry_wire::ModelUse {
        provider: "p".into(),
        model: "m".into(),
        turns: u32::MAX,
        failed_turns: 0,
    });
    c.turn("p", "m", true, false);
    assert_eq!(c.models[0].turns, u32::MAX);
}

#[test]
fn merging_adds_counts() {
    let mut a = Counters::default();
    a.turn("p", "m", true, false);
    a.bash(true);
    a.error("provider_http");
    let mut b = Counters::default();
    b.turn("p", "m", true, true);
    b.bash(false);
    b.error("provider_http");
    b.error("provider_auth");
    a.merge(b);
    assert_eq!((a.models[0].turns, a.models[0].failed_turns), (2, 1));
    assert_eq!((a.bash.runs, a.bash.failed), (2, 1));
    assert_eq!(a.errors.len(), 2);
    assert_eq!(a.errors[0].count, 2);
}

// --- disabled ---------------------------------------------------------------------------

#[tokio::test]
async fn disabled_counts_stores_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let t = telemetry(dir.path());
    t.apply(&config(false, "http://127.0.0.1:9"), Some("none"), T0)
        .unwrap();
    t.record_turn("anthropic", "m", true, false);
    t.record_frontend(ClientFrontend::Gui);
    t.record_tool("read", ToolClass::Builtin, false);
    t.record_bash(true);
    t.record_error("provider_http");
    t.save_throttled();
    t.flush();
    assert!(!t.due(T0 + 10 * PERIOD_SECS));
    assert!(t.send_if_due(T0 + 10 * PERIOD_SECS).await.is_none());
    assert!(t.new_id().is_err());
    assert!(t.status().id.is_none() && !t.status().enabled);
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert!(left.is_empty(), "nothing is written while off: {left:?}");
}

#[test]
fn turning_it_off_drops_what_was_counted() {
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), "http://127.0.0.1:9");
    t.record_turn("anthropic", "m", true, false);
    t.flush();
    let files = Files::in_dir(dir.path());
    assert!(files.state.exists());
    crash::append(
        &files,
        Crash {
            at: T0,
            location: "external".into(),
            version: "1".into(),
        },
    )
    .unwrap();
    t.set_enabled(false, T0).unwrap();
    assert!(!files.state.exists() && !files.crashes.exists());
    t.record_turn("anthropic", "m", true, false);
    t.flush();
    assert!(!files.state.exists());
}

#[test]
fn counts_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), "http://127.0.0.1:9");
    t.record_turn("anthropic", "m", true, false);
    t.flush();
    let again = telemetry(dir.path());
    again
        .apply(&config(true, "http://127.0.0.1:9"), Some("none"), T0 + 5)
        .unwrap();
    // The period start is the saved one, not the restart's.
    assert!(!again.due(T0 + PERIOD_SECS - 1));
    assert!(again.due(T0 + PERIOD_SECS));
}

#[tokio::test]
async fn pending_models_without_endpoint_provenance_are_anonymized_before_upgrade_send() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let files = Files::in_dir(dir.path());
    let old = serde_json::json!({
        "period_start": T0,
        "counters": {"models": [
            {"provider":"openai","model":"private-finetune","turns":2,"failed_turns":1},
            {"provider":"custom","model":"custom","turns":1,"failed_turns":0}
        ]}
    });
    crate::files::write_json(&files.state, &old).unwrap();
    let url = format!("http://127.0.0.1:{}", server.port);
    let t = enabled(dir.path(), &url);
    t.record_turn("anthropic", "claude-x", true, false);
    t.flush();
    let stored = std::fs::read_to_string(files.state).unwrap();
    assert!(!stored.contains("private-finetune"));
    let restarted = enabled(dir.path(), &url);
    restarted
        .send_if_due(T0 + PERIOD_SECS)
        .await
        .unwrap()
        .unwrap();
    let sent: Report = serde_json::from_str(&server.requests.lock().unwrap()[0].2).unwrap();
    assert_eq!(sent.models.len(), 2);
    let old = &sent.models[0];
    assert_eq!(
        (old.provider.as_str(), old.model.as_str()),
        ("custom", "custom")
    );
    assert_eq!((old.turns, old.failed_turns), (3, 1));
    assert_eq!(sent.models[1].model, "claude-x");
}

#[tokio::test]
async fn a_stored_retired_frontend_does_not_discard_the_pending_period() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let files = Files::in_dir(dir.path());
    let old = serde_json::json!({
        "period_start": T0,
        "last_sent": T0 - PERIOD_SECS,
        "verified_routes": true,
        "counters": {
            "frontends": ["gui", "tui", "run"],
            "models": [
                {"provider":"anthropic","model":"claude-x","turns":3,"failed_turns":1}
            ]
        }
    });
    crate::files::write_json(&files.state, &old).unwrap();
    let t = telemetry(dir.path());
    let url = format!("http://127.0.0.1:{}", server.port);
    t.apply(&config(true, &url), Some("none"), T0 + 5).unwrap();
    assert_eq!(t.status().last_sent, Some(T0 - PERIOD_SECS));
    t.record_bash(false);
    t.flush();
    let stored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&files.state).unwrap()).unwrap();
    assert_eq!(
        stored["counters"]["frontends"],
        serde_json::json!(["gui", "run"])
    );
    t.send_if_due(T0 + PERIOD_SECS).await.unwrap().unwrap();
    let sent: Report = serde_json::from_str(&server.requests.lock().unwrap()[0].2).unwrap();
    assert_eq!(sent.period_start, T0);
    assert_eq!(sent.app.frontends, ["gui", "run"]);
    assert_eq!(sent.models[0].model, "claude-x");
    assert_eq!((sent.models[0].turns, sent.models[0].failed_turns), (3, 1));
}

#[tokio::test]
async fn only_frontends_used_while_opted_in_reach_the_period_report() {
    use ClientFrontend::{Acp, Gui, Remote, Run};
    let server = serve("204 No Content").await;
    let url = format!("http://127.0.0.1:{}", server.port);
    let dir = tempfile::tempdir().unwrap();
    let t = telemetry(dir.path());
    t.record_frontend(Remote);
    t.apply(&config(true, &url), Some("none"), T0).unwrap();
    t.record_frontend(Gui);
    t.record_frontend(Gui);
    t.flush();

    let restarted = enabled(dir.path(), &url);
    restarted.record_frontend(Run);
    restarted
        .send_if_due(T0 + PERIOD_SECS)
        .await
        .unwrap()
        .unwrap();
    for frontend in [Acp, Run, Remote] {
        restarted.record_frontend(frontend);
    }
    restarted
        .send_if_due(T0 + 2 * PERIOD_SECS)
        .await
        .unwrap()
        .unwrap();
    let requests = server.requests.lock().unwrap();
    let frontends = |ix: usize| {
        let mut names = serde_json::from_str::<Report>(&requests[ix].2)
            .unwrap()
            .app
            .frontends;
        names.sort();
        names
    };
    assert_eq!(frontends(0), ["gui", "run"]);
    assert_eq!(frontends(1), ["acp", "remote", "run"]);
}

// --- the 24 h gate ----------------------------------------------------------------------

#[test]
fn a_report_is_due_after_24_hours_only() {
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), "http://127.0.0.1:9");
    assert!(!t.due(T0));
    assert!(!t.due(T0 + PERIOD_SECS - 1));
    assert!(t.due(T0 + PERIOD_SECS));
}

#[test]
fn the_backoff_doubles_and_is_capped() {
    assert_eq!(backoff_secs(1), 600);
    assert_eq!(backoff_secs(2), 1200);
    assert_eq!(backoff_secs(3), 2400);
    assert_eq!(backoff_secs(50), 6 * 3600);
    assert_eq!(backoff_secs(u32::MAX), 6 * 3600);
}

// --- the report -------------------------------------------------------------------------

#[test]
fn a_report_passes_check_and_holds_only_schema_fields() {
    let mut c = Counters::default();
    c.turn("anthropic", "claude-x", true, false);
    c.turn("mine", "private", false, true);
    c.tool("bash", ToolClass::Builtin, false);
    c.bash(true);
    c.error("provider_rate_limited");
    let app = report::AppFacts::from_app_version("1.2.0+abc1234.dirty");
    assert_eq!(
        (app.version.as_str(), app.commit.as_str()),
        ("1.2.0", "abc1234")
    );
    let crashes = vec![Crash {
        at: T0,
        location: "crates/pled-harness-core/src/turn.rs:10".into(),
        version: "1.2.0".into(),
    }];
    let r = report::build(&app, system::collect(), &c, crashes, T0, T0 + PERIOD_SECS);
    r.check().unwrap();

    let value = serde_json::to_value(&r).unwrap();
    let keys = |v: &serde_json::Value| -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(
        keys(&value),
        [
            "app",
            "bash",
            "crashes",
            "errors",
            "models",
            "period_end",
            "period_start",
            "schema",
            "system",
            "tools"
        ]
    );
    assert_eq!(
        keys(&value["app"]),
        ["commit", "frontends", "variant", "version"]
    );
    // The strict wire type refuses anything beyond the schema.
    let back: Report = serde_json::from_value(value).unwrap();
    assert_eq!(back, r);
    let text = serde_json::to_string(&r).unwrap();
    assert!(!text.contains("private") && !text.contains("mine"));
    assert!(
        !text.contains(&std::env::var("HOME").unwrap_or_else(|_| "/nonexistent-home".into())),
        "no home directory in a report"
    );
}

#[test]
fn only_release_variants_are_named() {
    for channel in ["v2", "v3", "v4", "musl", "macos"] {
        let mut app = report::AppFacts::from_app_version("1.2.0");
        app.variant = report::variant(Some(channel)).into();
        let report = report::build(&app, Default::default(), &Counters::default(), vec![], 1, 2);
        assert_eq!(report.app.variant, channel);
    }
    assert_eq!(report::variant(Some("my-fork")), "dev");
    assert_eq!(report::variant(None), "dev");
}

#[test]
fn system_musl_version_is_only_the_numeric_version_of_the_libc_package() {
    let db = b"P:musl-utils\nV:2.1.0-r0\n\nP:musl\nV:1.2.5-r3\n\nP:other\nV:1.0.0\n";
    assert_eq!(system::musl_version(&db[..]).as_deref(), Some("1.2.5"));
    for db in [
        "P:musl-dev\nV:1.2.5\n",
        "P:musl\nV:private\n",
        "P:musl\n\nP:a\nV:1.2.3\n",
    ] {
        assert_eq!(system::musl_version(db.as_bytes()), None);
    }
}

#[test]
fn system_facts_are_coarse_and_valid() {
    let s = system::collect();
    assert!(s.cores >= 1);
    assert!(["wayland", "x11", "macos", "windows", "none"].contains(&s.display.as_str()));
    assert!(!s.cpu_level.is_empty());
    assert_eq!(
        system::display(true, true),
        if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "wayland"
        }
    );
    assert_eq!(system::ram_gib(15_800_000_000), 15);
    assert_eq!(system::ram_gib(16u64 << 30), 16);
    assert_eq!(
        system::parse_distro_id("NAME=\"Void\"\nID=void\nID_LIKE=x\n").as_deref(),
        Some("void")
    );
    assert_eq!(
        system::parse_distro_id("ID=\"Ubuntu\"\n").as_deref(),
        Some("ubuntu")
    );
    assert_eq!(system::parse_distro_id("NAME=x\n"), None);
}

// --- crashes ----------------------------------------------------------------------------

#[test]
fn panic_locations_are_pled_harness_own_or_external() {
    assert_eq!(
        crash::location("crates/pled-harness-core/src/turn.rs", 42),
        "crates/pled-harness-core/src/turn.rs:42"
    );
    assert_eq!(
        crash::location("/home/me/.cargo/registry/src/x/serde.rs", 1),
        "external"
    );
    assert_eq!(
        crash::location("/home/me/code/crates/pled-harness-core/src/a.rs", 1),
        "external"
    );
    assert_eq!(
        crash::location("../gpui/crates/gpui/src/a.rs", 1),
        "external"
    );
    assert_eq!(
        crash::location("crates/pled-harness-core/../../etc/x.rs", 1),
        "external"
    );
    assert_eq!(crash::location("library/std/src/io.rs", 1), "external");
    assert_eq!(
        crash::location("crates/pled-harness-core/src/a b.rs", 1),
        "external"
    );
}

#[test]
fn the_crash_file_is_capped_and_forgets_what_was_sent() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files::in_dir(dir.path());
    for i in 0..MAX_CRASHES + 5 {
        crash::append(
            &files,
            Crash {
                at: i as u64,
                location: "external".into(),
                version: "1".into(),
            },
        )
        .unwrap();
    }
    let all = crash::read(&files);
    assert_eq!(all.len(), MAX_CRASHES);
    assert_eq!(all[0].at, 5);
    let late = Crash {
        at: 999,
        location: "external".into(),
        version: "1".into(),
    };
    crash::append(&files, late.clone()).unwrap();
    crash::forget(&files, &all);
    assert_eq!(crash::read(&files), vec![late]);
}

#[test]
fn the_panic_hook_records_only_while_the_config_says_on() {
    let dir = tempfile::tempdir().unwrap();
    let config_file = dir.path().join("config.toml");
    let env = HookEnv {
        config_file: config_file.clone(),
        state_dir: dir.path().join("state"),
        app_version: "1.2.0+abc".into(),
    };
    let files = Files::in_dir(&env.state_dir);

    crash::record(&env, "crates/pled-harness-core/src/a.rs", 3);
    assert!(crash::read(&files).is_empty(), "no config file: off");

    std::fs::write(&config_file, "[telemetry]\nenabled = false\n").unwrap();
    crash::record(&env, "crates/pled-harness-core/src/a.rs", 3);
    assert!(crash::read(&files).is_empty());

    std::fs::write(&config_file, "[telemetry]\nenabled = true\n").unwrap();
    crash::record(&env, "crates/pled-harness-core/src/a.rs", 3);
    crash::record(&env, "/home/me/.cargo/registry/x.rs", 9);
    let got = crash::read(&files);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].location, "crates/pled-harness-core/src/a.rs:3");
    assert_eq!(got[0].version, "1.2.0");
    assert_eq!(got[1].location, "external");
}

// --- the sender -------------------------------------------------------------------------

pub(crate) struct Server {
    pub(crate) port: u16,
    pub(crate) hits: Arc<AtomicUsize>,
    pub(crate) requests: Arc<Mutex<Vec<(String, String, String)>>>,
    pub(crate) url: String,
    pub(crate) heads: Arc<Mutex<Vec<String>>>,
    received: Arc<Notify>,
    pub(crate) closed: Arc<Notify>,
}

impl Server {
    pub(crate) async fn received(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(2), self.received.notified())
            .await
            .unwrap();
    }

    pub(crate) fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

/// Answers every request with `status`; records method, path and body.
pub(crate) async fn serve(status: &'static str) -> Server {
    serve_response(Some(format!(
        "HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    )))
    .await
}

/// None holds the connection until the client cancels; an empty response drops it.
pub(crate) async fn serve_response(response: Option<String>) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let heads = Arc::new(Mutex::new(Vec::new()));
    let received = Arc::new(Notify::new());
    let closed = Arc::new(Notify::new());
    let (h, r, a) = (hits.clone(), requests.clone(), heads.clone());
    let (arrived, done) = (received.clone(), closed.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let (h, r, a) = (h.clone(), r.clone(), a.clone());
            let (arrived, done, response) = (arrived.clone(), done.clone(), response.clone());
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, body_start) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&buf[..at]).to_string(), at + 4);
                    }
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < body_start + length {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let mut first = head.lines().next().unwrap_or("").split(' ');
                let method = first.next().unwrap_or("").to_string();
                let path = first.next().unwrap_or("").to_string();
                let body = String::from_utf8_lossy(&buf[body_start..]).to_string();
                a.lock().unwrap().push(head);
                r.lock().unwrap().push((method, path, body));
                h.fetch_add(1, Ordering::SeqCst);
                arrived.notify_one();
                if let Some(response) = response {
                    let _ = stream.write_all(response.as_bytes()).await;
                } else {
                    let _ = stream.read(&mut chunk).await;
                    done.notify_one();
                }
            });
        }
    });
    Server {
        port,
        hits,
        requests,
        heads,
        url: format!("http://127.0.0.1:{port}"),
        received,
        closed,
    }
}

#[tokio::test]
async fn a_2xx_sends_the_report_and_starts_a_new_period() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), &format!("http://127.0.0.1:{}", server.port));
    t.record_turn("anthropic", "claude-x", true, false);
    t.record_bash(false);
    let now = T0 + PERIOD_SECS + 7;
    assert!(t.send_if_due(now).await.unwrap().is_ok());

    let (method, path, body) = server.requests.lock().unwrap()[0].clone();
    assert_eq!(method, "POST");
    assert_eq!(path, format!("/v1/telemetry/{}", t.status().id.unwrap()));
    let sent: Report = serde_json::from_str(&body).unwrap();
    sent.check().unwrap();
    assert_eq!((sent.period_start, sent.period_end), (T0, now));
    assert_eq!(sent.models[0].turns, 1);
    assert_eq!(sent.bash.runs, 1);

    assert_eq!(t.status().last_sent, Some(now));
    assert!(!t.due(now + PERIOD_SECS - 1));
    assert!(t.due(now + PERIOD_SECS));
    // The counts went out with the report: the next one starts empty.
    t.record_turn("anthropic", "claude-x", true, false);
    assert!(t.send_if_due(now + PERIOD_SECS).await.unwrap().is_ok());
    let second: Report = serde_json::from_str(&server.requests.lock().unwrap()[1].2).unwrap();
    assert_eq!(second.models[0].turns, 1);
    assert_eq!(second.period_start, now);
}

#[tokio::test]
async fn the_report_goes_out_under_the_product_user_agent() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), &format!("http://127.0.0.1:{}", server.port));
    t.record_turn("anthropic", "claude-x", true, false);
    assert!(t.send_if_due(T0 + PERIOD_SECS).await.unwrap().is_ok());
    let heads = server.heads.lock().unwrap();
    let ua = heads[0].lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("user-agent")
            .then(|| value.trim())
    });
    assert_eq!(ua, Some(pled_harness_types::user_agent().as_str()));
}

#[tokio::test]
async fn a_5xx_keeps_the_period_and_backs_off() {
    let server = serve("503 Service Unavailable").await;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), &format!("http://127.0.0.1:{}", server.port));
    t.record_turn("anthropic", "claude-x", true, true);
    t.record_frontend(ClientFrontend::Gui);
    let now = T0 + PERIOD_SECS;
    assert!(t.send_if_due(now).await.unwrap().is_err());
    assert_eq!(server.hits.load(Ordering::SeqCst), 1);
    assert_eq!(t.status().last_sent, None);

    // Still due by the period, but the backoff holds the next trigger back.
    assert!(!t.due(now + backoff_secs(1) - 1));
    assert!(t.send_if_due(now + 1).await.is_none());
    assert_eq!(server.hits.load(Ordering::SeqCst), 1);

    // After it the same counts go again, with the original period start, plus new ones.
    t.record_turn("anthropic", "claude-x", true, false);
    t.record_frontend(ClientFrontend::Run);
    let later = now + backoff_secs(1);
    assert!(t.send_if_due(later).await.unwrap().is_err());
    let sent: Report = serde_json::from_str(&server.requests.lock().unwrap()[1].2).unwrap();
    assert_eq!(sent.period_start, T0);
    assert_eq!((sent.models[0].turns, sent.models[0].failed_turns), (2, 1));
    assert_eq!(sent.app.frontends, ["gui", "run"]);
}

#[tokio::test]
async fn pending_crashes_ride_the_next_report_and_clear_on_success() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), &format!("http://127.0.0.1:{}", server.port));
    let files = Files::in_dir(dir.path());
    crash::append(
        &files,
        Crash {
            at: T0 + 5,
            location: "crates/pled-harness-core/src/turn.rs:9".into(),
            version: "1.2.0".into(),
        },
    )
    .unwrap();
    assert!(t.send_if_due(T0 + PERIOD_SECS).await.unwrap().is_ok());
    let sent: Report = serde_json::from_str(&server.requests.lock().unwrap()[0].2).unwrap();
    assert_eq!(sent.crashes.len(), 1);
    assert!(crash::read(&files).is_empty());
}

#[tokio::test]
async fn delete_asks_the_server_to_drop_the_id() {
    let server = serve("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let t = enabled(dir.path(), &format!("http://127.0.0.1:{}", server.port));
    t.delete_remote().await.unwrap();
    let (method, path, _) = server.requests.lock().unwrap()[0].clone();
    assert_eq!(method, "DELETE");
    assert_eq!(path, format!("/v1/telemetry/{}", t.status().id.unwrap()));
}

#[test]
fn only_https_or_a_local_http_server_is_a_telemetry_url() {
    use crate::send::base_url;
    assert!(base_url("https://pled.sh").is_ok());
    assert!(base_url("http://127.0.0.1:8080").is_ok());
    assert!(base_url("http://localhost:8080").is_ok());
    assert!(base_url("http://example.com").is_err());
    assert!(base_url("ftp://example.com").is_err());
    assert!(base_url("nonsense").is_err());
    let id = id::generate();
    assert_eq!(
        crate::send::page_url("https://pled.sh/", &id),
        Some(format!("https://pled.sh/telemetry/{id}"))
    );
}
