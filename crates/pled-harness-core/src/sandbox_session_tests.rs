//! The sandbox wiring end to end, on the harness of `core_tests`.

use std::path::PathBuf;
use std::sync::Mutex;

use pled_harness_sandbox::{OsSandboxStatus, report_os_sandbox};
use pled_harness_tools::ToolHost;
use pled_harness_types::{
    Event, ReadScope, SandboxMode, SandboxStatus, ToastLevel, TranscriptKind,
};

use super::*;
use crate::host::SessionHost;
use crate::session::Session;
use pled_harness_types::SandboxConfig;

/// The OS runner status is process-global: tests that read or set it take turns.
static OS_STATUS: Mutex<()> = Mutex::new(());

struct OsStatusGuard {
    _held: std::sync::MutexGuard<'static, ()>,
}

impl OsStatusGuard {
    fn take() -> Self {
        let guard = Self {
            _held: OS_STATUS.lock().unwrap_or_else(|p| p.into_inner()),
        };
        report_os_sandbox(OsSandboxStatus::Available);
        guard
    }
}

impl Drop for OsStatusGuard {
    fn drop(&mut self) {
        report_os_sandbox(OsSandboxStatus::Available);
    }
}

async fn open_named(h: &Harness) -> (SessionId, Arc<Session>) {
    let id = h.open().await;
    let session = h.core.session(&id).unwrap();
    // A named session sends no title request that would eat a scripted answer.
    session.meta.write().unwrap().name = Some("sandbox test".into());
    (id, session)
}

fn status_of(session: &Session) -> SandboxStatus {
    session.sandbox.status().expect("resolved at open")
}

async fn run_turn(h: &Harness, session: &Arc<Session>) {
    let main = session.main_agent().unwrap();
    let before = h.mock.requests().len();
    h.mock.push(MockResponse::Text("done".into()));
    session.submit_user_message("hi".into()).await.unwrap();
    wait_until(|| h.mock.requests().len() > before && !main.is_running()).await;
}

fn project_file(h: &Harness, text: &str) {
    let dir = h.tmp.path().join(".pled");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sandbox.toml"), text).unwrap();
}

/// A path outside the project the project file may ask for, and its canonical form.
fn sibling(h: &Harness) -> (String, PathBuf) {
    let name = format!(
        "{}-extra",
        h.tmp.path().file_name().unwrap().to_string_lossy()
    );
    let parent = std::fs::canonicalize(h.tmp.path().parent().unwrap()).unwrap();
    (format!("../{name}"), parent.join(name))
}

fn drain_statuses(rx: &mut tokio::sync::broadcast::Receiver<(u64, Event)>) -> Vec<SandboxStatus> {
    let mut out = Vec::new();
    while let Ok((_, event)) = rx.try_recv() {
        if let Event::SandboxStatus(status) = event {
            out.push(*status);
        }
    }
    out
}

fn notices(session: &Session, needle: &str) -> Vec<ToastLevel> {
    session
        .main_agent()
        .unwrap()
        .transcript_tail(None, 200)
        .0
        .into_iter()
        .filter_map(|item| match item.kind {
            TranscriptKind::Notice { level, text } if text.contains(needle) => Some(level),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_opened_session_has_an_enforced_policy_the_host_hands_to_tools() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (id, session) = open_named(&h).await;
    let status = status_of(&session);
    assert_eq!(status.mode, SandboxMode::Default);
    assert_eq!(
        status.project_root,
        std::fs::canonicalize(h.tmp.path()).unwrap()
    );
    assert!(!status.needs_attention(), "{status:?}");

    let host = SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    };
    let policy = host.sandbox_policy().expect("always some");
    assert!(policy.is_enforced());
    assert!(policy.tmp_dir.is_dir(), "private tmp created");
    assert_eq!(*policy, *session.sandbox.policy());

    // The request answers with the same status.
    let reply = h.core.handle(&id, Request::SandboxStatus).await;
    assert_eq!(reply, Reply::SandboxStatus(Box::new(status)));
}

#[tokio::test]
async fn closing_the_session_removes_its_private_tmp() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (id, session) = open_named(&h).await;
    let tmp = session.sandbox.policy().tmp_dir.clone();
    assert!(tmp.is_dir());
    drop(session);
    h.core.close_session(&id).await;
    assert!(!tmp.exists());
}

#[tokio::test]
async fn a_config_change_is_picked_up_at_the_next_turn_and_announced_once() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (_, session) = open_named(&h).await;
    assert_eq!(session.sandbox.policy().read_scope, ReadScope::Everywhere);
    let mut rx = session.events.subscribe();

    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Strict,
        ..SandboxConfig::default()
    });
    assert_eq!(
        session.sandbox.policy().mode,
        SandboxMode::Default,
        "not yet"
    );
    run_turn(&h, &session).await;
    assert_eq!(session.sandbox.policy().mode, SandboxMode::Strict);
    assert_eq!(session.sandbox.policy().read_scope, ReadScope::Listed);
    let seen = drain_statuses(&mut rx);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0].mode, SandboxMode::Strict);

    run_turn(&h, &session).await;
    assert!(
        drain_statuses(&mut rx).is_empty(),
        "unchanged: nothing emitted"
    );
}

#[tokio::test]
async fn a_project_file_waits_for_approval_and_a_stale_hash_is_refused() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (rule, resolved) = sibling(&h);
    project_file(&h, &format!("allow_write = [\"{rule}\"]\n"));
    let (id, session) = open_named(&h).await;

    let status = status_of(&session);
    let pending = status.pending_consent.expect("pending");
    assert_eq!(pending.allow_write, std::slice::from_ref(&resolved));
    assert!(!session.sandbox.policy().writable_roots.contains(&resolved));

    let wrong = h
        .core
        .handle(
            &id,
            Request::SandboxApprove {
                sha256: "0".repeat(64),
            },
        )
        .await;
    assert!(matches!(wrong, Reply::Error { .. }), "{wrong:?}");
    assert!(!session.sandbox.policy().writable_roots.contains(&resolved));

    let mut rx = session.events.subscribe();
    let ok = h
        .core
        .handle(
            &id,
            Request::SandboxApprove {
                sha256: pending.sha256.clone(),
            },
        )
        .await;
    assert_eq!(ok, Reply::Ok);
    assert!(session.sandbox.policy().writable_roots.contains(&resolved));
    let now = status_of(&session);
    assert!(now.consent_approved && now.pending_consent.is_none());
    let seen = drain_statuses(&mut rx);
    assert!(seen.last().is_some_and(|s| s.consent_approved), "{seen:?}");
    assert!(h.core.deps.paths.sandbox_consent_file().is_file());

    // Editing the file revokes the approval and the old hash cannot approve the new content.
    project_file(
        &h,
        &format!(
            "allow_write = [\"{rule}\", \"../more-{}\"]\n",
            resolved.display().to_string().len()
        ),
    );
    run_turn(&h, &session).await;
    let again = status_of(&session);
    assert!(!again.consent_approved);
    assert!(!session.sandbox.policy().writable_roots.contains(&resolved));
    let stale = h
        .core
        .handle(
            &id,
            Request::SandboxApprove {
                sha256: pending.sha256,
            },
        )
        .await;
    assert!(matches!(stale, Reply::Error { .. }), "{stale:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_clients_refresh_cannot_update_the_first_clients_consent() {
    use std::os::unix::fs::symlink;

    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let alias = h.tmp.path().join("shared");
    symlink(first.path(), &alias).unwrap();
    project_file(&h, "allow_write = ['shared']");
    let (id, session) = open_named(&h).await;
    let stale = status_of(&session).pending_consent.unwrap();

    let replacement = h.tmp.path().join("new-link");
    symlink(second.path(), &replacement).unwrap();
    std::fs::rename(replacement, alias).unwrap();
    let Reply::SandboxStatus(status) = h.core.handle(&id, Request::SandboxStatus).await else {
        panic!("no status");
    };
    let current = status.pending_consent.unwrap();
    assert_ne!(stale.sha256, current.sha256);
    let approve = |sha256| Request::SandboxApprove { sha256 };
    assert!(matches!(
        h.core.handle(&id, approve(stale.sha256)).await,
        Reply::Error { .. }
    ));
    assert!(!status_of(&session).consent_approved);
    assert_eq!(h.core.handle(&id, approve(current.sha256)).await, Reply::Ok);
    assert!(
        session
            .sandbox
            .policy()
            .writable_roots
            .contains(&second.path().canonicalize().unwrap())
    );
    assert_eq!(h.core.handle(&id, Request::SandboxRevoke).await, Reply::Ok);
    assert!(!status_of(&session).consent_approved);
}

#[test]
fn cancelled_consent_requests_publish_the_new_policy_to_other_clients() {
    let _os = OsStatusGuard::take();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let h = Harness::new().await;
        let (rule, resolved) = sibling(&h);
        project_file(&h, &format!("allow_write = [\"{rule}\"]\n"));
        let (id, session) = open_named(&h).await;
        let sha256 = status_of(&session).pending_consent.unwrap().sha256;
        let mut events = session.events.subscribe();
        for (request, approved) in [
            (Request::SandboxApprove { sha256 }, true),
            (Request::SandboxRevoke, false),
        ] {
            // Queue the filesystem work behind a gate, then drop the caller's wait.
            let (release, blocked) = tokio::sync::oneshot::channel();
            let gate = tokio::task::spawn_blocking(move || blocked.blocking_recv());
            {
                let mut reply = std::pin::pin!(h.core.handle(&id, request));
                assert!(futures::poll!(&mut reply).is_pending());
            }
            // A close/reopen must not recycle the private directory before publication.
            assert!(h.core.session_lock(&id).try_lock().is_err());
            release.send(()).unwrap();
            gate.await.unwrap().unwrap();
            wait_until(|| h.core.lease_count(&id, LeaseKind::Request) == 0).await;
            assert_eq!(
                session.sandbox.policy().writable_roots.contains(&resolved),
                approved
            );
            assert_eq!(
                drain_statuses(&mut events).last().unwrap().consent_approved,
                approved
            );
        }
    });
}

#[tokio::test]
async fn revoking_withdraws_the_approval() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (rule, resolved) = sibling(&h);
    project_file(&h, &format!("allow_write = [\"{rule}\"]\n"));
    let (id, session) = open_named(&h).await;
    let sha = status_of(&session).pending_consent.unwrap().sha256;
    assert_eq!(
        h.core
            .handle(
                &id,
                Request::SandboxApprove {
                    sha256: sha.clone()
                }
            )
            .await,
        Reply::Ok
    );
    assert!(session.sandbox.policy().writable_roots.contains(&resolved));

    assert_eq!(h.core.handle(&id, Request::SandboxRevoke).await, Reply::Ok);
    assert!(!session.sandbox.policy().writable_roots.contains(&resolved));
    let status = status_of(&session);
    assert!(!status.consent_approved);
    assert_eq!(status.pending_consent.map(|p| p.sha256), Some(sha));
}

#[tokio::test]
async fn nothing_pending_means_nothing_to_approve() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (id, _session) = open_named(&h).await;
    let reply = h
        .core
        .handle(&id, Request::SandboxApprove { sha256: "x".into() })
        .await;
    assert!(matches!(reply, Reply::Error { .. }), "{reply:?}");
}

#[tokio::test]
async fn an_unavailable_os_sandbox_is_reported_in_the_status_and_noticed_once() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (_, session) = open_named(&h).await;
    assert!(status_of(&session).degraded.is_none());

    report_os_sandbox(OsSandboxStatus::unavailable("nested sandbox"));
    let mut rx = session.events.subscribe();
    crate::sandbox::refresh(&session).await;
    crate::sandbox::refresh(&session).await;
    let degraded = status_of(&session).degraded.expect("degraded");
    assert_eq!(degraded.reason, "nested sandbox");
    assert!(!degraded.commands_refused);
    assert_eq!(drain_statuses(&mut rx).len(), 1);
    assert_eq!(notices(&session, "nested sandbox"), [ToastLevel::Warn]);

    // Strict is a different state: commands are refused, and that is said once too.
    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Strict,
        ..SandboxConfig::default()
    });
    crate::sandbox::refresh(&session).await;
    crate::sandbox::refresh(&session).await;
    assert_eq!(
        notices(&session, "nested sandbox"),
        [ToastLevel::Warn, ToastLevel::Error]
    );

    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Off,
        ..SandboxConfig::default()
    });
    crate::sandbox::refresh(&session).await;
    assert!(status_of(&session).degraded.is_none());
    h.core.sandbox.set_config(&SandboxConfig::default());
    crate::sandbox::refresh(&session).await;
    crate::sandbox::refresh(&session).await;
    assert_eq!(
        notices(&session, "nested sandbox"),
        [ToastLevel::Warn, ToastLevel::Error, ToastLevel::Warn]
    );
}

#[tokio::test]
async fn a_session_whose_project_vanished_is_denied_everything() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let sub = h.tmp.path().join("work");
    std::fs::create_dir(&sub).unwrap();
    let id = h
        .core
        .open_session(Attach::New {
            cwd: sub.clone(),
            model: None,
            effort: None,
            mode: None,
        })
        .await
        .unwrap();
    let session = h.core.session(&id).unwrap();
    session.meta.write().unwrap().name = Some("vanished".into());
    let good = session.sandbox.policy();
    std::fs::remove_dir(&sub).unwrap();

    crate::sandbox::refresh(&session).await;
    assert_eq!(
        *session.sandbox.policy(),
        *good,
        "the resolved policy stays"
    );
    assert!(
        status_of(&session)
            .warnings
            .iter()
            .any(|w| w.contains("previous"))
    );
}

fn strict_allowlist(hosts: &[&str]) -> SandboxConfig {
    SandboxConfig {
        mode: SandboxMode::Strict,
        network: pled_harness_types::SandboxNetwork::Allowlist,
        network_allow: hosts.iter().map(|h| (*h).to_owned()).collect(),
        ..SandboxConfig::default()
    }
}

#[tokio::test]
async fn commands_get_the_current_policy_as_their_launch_and_off_gets_none() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (_, session) = open_named(&h).await;
    let launch = session.sandbox.launch().expect("default mode is enforced");
    assert_eq!(*launch.policy, *session.sandbox.policy());
    assert!(launch.bridge.is_none(), "no allowlist, no proxy");

    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Off,
        ..SandboxConfig::default()
    });
    crate::sandbox::refresh(&session).await;
    assert!(session.sandbox.launch().is_none());
}

#[cfg(windows)]
#[tokio::test]
async fn embedded_worker_and_its_external_commands_share_the_policy() {
    use pled_harness_exec::WaitResult;
    use pled_harness_sandbox::{NetworkPolicy, SandboxLaunch, SandboxPolicy};
    let _os = OsStatusGuard::take();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("project with spaces");
    let scratch = base.join("scratch");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&scratch).unwrap();
    let secret = root.join("secret");
    std::fs::write(&secret, "hidden").unwrap();
    let tasks = TaskManager::new(base.join("spool"), Default::default());
    for mode in [SandboxMode::Strict, SandboxMode::Default, SandboxMode::Off] {
        let policy = SandboxPolicy {
            mode,
            writable_roots: vec![root.clone(), scratch.clone()],
            denied_read: vec![secret.clone()],
            network: NetworkPolicy::Blocked,
            ..SandboxPolicy::off(root.clone(), scratch.clone())
        };
        let mut spec = TaskSpec::new(
            SessionId::generate(),
            AgentId::main(),
            r#"echo "two words" > inside; cat secret > copy; cmd.exe /d /c 'echo child>..\escape'; echo done"#.to_owned(),
            root.clone(),
        );
        spec.sandbox = Some(Arc::new(SandboxLaunch::new(Arc::new(policy), None)));
        let info = tasks.spawn(spec).await.unwrap();
        let WaitResult::Ended(ended) = tasks.wait(&info.id, Duration::from_secs(30), false).await
        else {
            panic!("worker did not exit");
        };
        assert_eq!(ended.exit_code, Some(0));
        assert_eq!(
            std::fs::read_to_string(root.join("inside")).unwrap().trim(),
            "two words"
        );
        assert_eq!(
            std::fs::read(root.join("copy")).unwrap() == b"hidden",
            mode == SandboxMode::Off
        );
        assert_eq!(base.join("escape").exists(), mode == SandboxMode::Off);
        assert!(
            std::fs::read_to_string(ended.output_path)
                .unwrap()
                .contains("done")
        );
    }
}

#[cfg(windows)]
async fn proxy_request(port: u16, host: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    stream
        .write_all(format!("CONNECT {host}:443 HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        stream.read_to_end(&mut response),
    )
    .await
    .unwrap()
    .unwrap();
    String::from_utf8(response).unwrap()
}

#[cfg(windows)]
async fn assert_proxy_client_closed(mut stream: tokio::net::TcpStream) {
    use tokio::io::AsyncReadExt;
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), stream.read(&mut [0]))
        .await
        .expect("proxy closes its clients");
    assert!(
        matches!(result, Ok(0))
            || result.is_err_and(|error| matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ))
    );
}

#[cfg(windows)]
async fn assert_proxy_closed(stream: tokio::net::TcpStream, port: u16) {
    assert_proxy_client_closed(stream).await;
    assert!(
        tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn windows_policy_proxy_lifecycle_and_partial_status_follow_mode_transitions() {
    let _os = OsStatusGuard::take();
    let reason = "Windows does not isolate outbound sockets";
    report_os_sandbox(OsSandboxStatus::Partial {
        reason: reason.into(),
    });
    let h = Harness::new().await;
    let (id, session) = open_named(&h).await;
    for mode in [SandboxMode::Default, SandboxMode::Strict] {
        h.core.sandbox.set_config(&SandboxConfig {
            mode,
            ..strict_allowlist(&["crates.io"])
        });
        crate::sandbox::refresh(&session).await;
        let launch = session.sandbox.launch().unwrap();
        assert_eq!(launch.policy.mode, mode);
        assert_eq!(*launch.policy, *session.sandbox.policy());
        if mode == SandboxMode::Strict {
            let port = launch.bridge.as_ref().unwrap().port;
            assert!(
                proxy_request(port, "127.0.0.1")
                    .await
                    .starts_with("HTTP/1.1 403")
            );
            crate::sandbox::refresh(&session).await;
            assert_eq!(
                session
                    .sandbox
                    .launch()
                    .unwrap()
                    .bridge
                    .as_ref()
                    .unwrap()
                    .port,
                port
            );
        } else {
            assert!(launch.bridge.is_none());
        }
        let status = status_of(&session);
        assert!(status.degraded.is_none());
        assert_eq!(
            status
                .warnings
                .iter()
                .filter(|warning| warning.as_str() == reason)
                .count(),
            1
        );
        assert!(notices(&session, reason).is_empty());
        assert!(
            pled_harness_sandbox::check_path(
                &launch.policy,
                &h.core.deps.paths.auth_file(),
                pled_harness_sandbox::Access::Read
            )
            .is_err()
        );
    }

    let port = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .as_ref()
        .unwrap()
        .port;
    let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    h.core
        .sandbox
        .set_config(&strict_allowlist(&["example.org", "127.0.0.1"]));
    crate::sandbox::refresh(&session).await;
    assert_proxy_client_closed(client).await;
    let port = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .as_ref()
        .unwrap()
        .port;
    assert!(
        proxy_request(port, "crates.io")
            .await
            .starts_with("HTTP/1.1 403")
    );
    assert!(
        proxy_request(port, "127.0.0.1")
            .await
            .starts_with("HTTP/1.1 502")
    );

    let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Off,
        ..SandboxConfig::default()
    });
    crate::sandbox::refresh(&session).await;
    assert!(session.sandbox.launch().is_none());
    assert!(status_of(&session).degraded.is_none());
    assert!(
        !status_of(&session)
            .warnings
            .iter()
            .any(|warning| warning == reason)
    );
    assert_proxy_closed(client, port).await;

    h.core.sandbox.set_config(&strict_allowlist(&["crates.io"]));
    crate::sandbox::refresh(&session).await;
    let port = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .as_ref()
        .unwrap()
        .port;
    let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    drop(session);
    h.core.close_session(&id).await;
    assert_proxy_closed(client, port).await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_shutdown_stops_the_mcp_proxy() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    h.core.sandbox.set_config(&strict_allowlist(&["crates.io"]));
    h.core.sandbox.refresh_mcp(&h.core.deps.mcp).await;
    let launch = h.core.deps.mcp.sandbox().unwrap();
    let port = launch.bridge.as_ref().unwrap().port;
    assert!(
        proxy_request(port, "127.0.0.1")
            .await
            .starts_with("HTTP/1.1 403")
    );
    let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    h.core.shutdown().await;
    assert_proxy_closed(client, port).await;
}

#[cfg(unix)]
#[tokio::test]
async fn the_allowlist_proxy_follows_the_policy_and_dies_with_it() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (_, session) = open_named(&h).await;

    h.core.sandbox.set_config(&strict_allowlist(&["crates.io"]));
    crate::sandbox::refresh(&session).await;
    let first = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .clone()
        .expect("bridge");
    assert!(first.socket.exists(), "the proxy listens");
    assert_eq!(
        session.sandbox.policy().network,
        pled_harness_types::NetworkPolicy::Allowlist(vec!["crates.io".into()])
    );

    // The same list keeps the same proxy; a new list restarts it on the same path.
    crate::sandbox::refresh(&session).await;
    assert_eq!(
        session.sandbox.launch().unwrap().bridge,
        Some(first.clone())
    );
    h.core
        .sandbox
        .set_config(&strict_allowlist(&["crates.io", "github.com"]));
    crate::sandbox::refresh(&session).await;
    let second = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .clone()
        .expect("bridge");
    assert_eq!(second.socket, first.socket);
    assert!(second.socket.exists());

    // Leaving the allowlist stops it and removes the socket.
    h.core.sandbox.set_config(&SandboxConfig::default());
    crate::sandbox::refresh(&session).await;
    assert!(session.sandbox.launch().unwrap().bridge.is_none());
    wait_until(|| !second.socket.exists()).await;
}

#[cfg(unix)]
#[tokio::test]
async fn closing_the_session_stops_its_proxy() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (id, session) = open_named(&h).await;
    h.core.sandbox.set_config(&strict_allowlist(&["crates.io"]));
    crate::sandbox::refresh(&session).await;
    let socket = session
        .sandbox
        .launch()
        .unwrap()
        .bridge
        .clone()
        .unwrap()
        .socket;
    assert!(socket.exists());
    drop(session);
    h.core.close_session(&id).await;
    wait_until(|| !socket.exists()).await;
}

#[tokio::test]
async fn mcp_servers_are_confined_by_the_global_config_in_their_own_work_dir() {
    let _os = OsStatusGuard::take();
    let h = Harness::new().await;
    let (_, session) = open_named(&h).await;
    // A project file asking for a sibling directory must not widen the servers.
    let (ask, _) = sibling(&h);
    project_file(&h, &format!("allow_write = [\"{ask}\"]\n"));
    let mcp = h.core.deps.mcp.clone();
    assert!(
        mcp.sandbox().is_none(),
        "nothing before the daemon resolves it"
    );

    h.core.sandbox.refresh_mcp(&mcp).await;
    let launch = mcp.sandbox().expect("default mode is enforced");
    assert_eq!(launch.policy.project_root.file_name().unwrap(), "mcp-work");
    assert_ne!(launch.policy.project_root, session.meta().cwd);
    assert!(
        launch
            .policy
            .writable_roots
            .iter()
            .all(|root| !root.ends_with("-extra")),
        "{:?}",
        launch.policy.writable_roots
    );
    assert!(launch.bridge.is_none(), "no allowlist, no proxy");

    h.core.sandbox.set_config(&strict_allowlist(&["crates.io"]));
    h.core.sandbox.refresh_mcp(&mcp).await;
    let launch = mcp.sandbox().expect("strict is enforced");
    assert_eq!(launch.policy.mode, SandboxMode::Strict);
    assert_eq!(launch.bridge.is_some(), cfg!(any(unix, windows)));
    #[cfg(windows)]
    let (port, client) = {
        let port = launch.bridge.as_ref().unwrap().port;
        assert!(
            proxy_request(port, "127.0.0.1")
                .await
                .starts_with("HTTP/1.1 403")
        );
        h.core.sandbox.refresh_mcp(&mcp).await;
        assert_eq!(mcp.sandbox().unwrap().bridge.as_ref().unwrap().port, port);
        let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        h.core
            .sandbox
            .set_config(&strict_allowlist(&["example.org"]));
        h.core.sandbox.refresh_mcp(&mcp).await;
        assert_proxy_client_closed(client).await;
        let port = mcp.sandbox().unwrap().bridge.as_ref().unwrap().port;
        let client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        (port, client)
    };

    h.core.sandbox.set_config(&SandboxConfig {
        mode: SandboxMode::Off,
        ..SandboxConfig::default()
    });
    h.core.sandbox.refresh_mcp(&mcp).await;
    assert!(mcp.sandbox().is_none());
    #[cfg(windows)]
    assert_proxy_closed(client, port).await;
}
