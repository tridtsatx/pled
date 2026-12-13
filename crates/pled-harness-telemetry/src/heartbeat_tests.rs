use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_telemetry_wire::{Alive, valid_alive_token};
use pled_harness_types::TelemetryConfig;

use crate::files::Files;
use crate::heartbeat::Heartbeat;
use crate::lib_tests::{Server, serve as status, serve_response as serve};
use crate::send::SendError;
use crate::service::Telemetry;

/// Noon of some UTC day.
const T0: u64 = 1_800_000_000 / 86_400 * 86_400 + 43_200;
const DAY: u64 = 86_400;

fn heartbeat(dir: &Path, server: &Server) -> Heartbeat {
    let h = Heartbeat::new(Files::in_dir(dir).heartbeat, &server.url);
    h.configure(true, &server.url, Some("none"));
    h
}

fn token_of(server: &Server, nth: usize) -> String {
    let (method, path, body) = server.requests.lock().unwrap()[nth].clone();
    assert_eq!((method.as_str(), path.as_str()), ("POST", "/v1/alive"));
    let alive: Alive = serde_json::from_str(&body).unwrap();
    assert_eq!(body, format!(r#"{{"token":"{}"}}"#, alive.token));
    assert!(valid_alive_token(&alive.token));
    alive.token
}

#[tokio::test]
async fn off_sends_nothing_and_removes_even_a_previous_process_token() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let path = Files::in_dir(dir.path()).heartbeat;
    std::fs::write(&path, "old state").unwrap();
    let h = Heartbeat::new(path.clone(), &server.url);
    h.configure(false, &server.url, Some("none"));
    assert!(!h.due(T0));
    assert!(h.send_if_due(T0).await.is_none());
    assert_eq!(server.hits(), 0);
    assert!(!path.exists());
}

#[tokio::test]
async fn only_the_token_is_sent_without_a_product_or_os_header() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    assert!(h.send_if_due(T0).await.unwrap().is_ok());
    token_of(&server, 0);
    let head = server.heads.lock().unwrap()[0].to_ascii_lowercase();
    assert!(head.contains("\r\ncontent-type: application/json"));
    for line in head.lines().skip(1) {
        let (name, _) = line.split_once(':').unwrap();
        assert!(
            ["host", "accept", "content-type", "content-length"].contains(&name),
            "{line}"
        );
    }
    assert!(!head.contains("user-agent"));
}

#[tokio::test]
async fn hourly_gate_and_daily_token_survive_restarts() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let first = heartbeat(dir.path(), &server);
    assert!(first.send_if_due(T0).await.unwrap().is_ok());
    drop(first);
    let again = heartbeat(dir.path(), &server);
    assert!(!again.due(T0 + 5));
    assert!(again.send_if_due(T0 + 5).await.is_none());
    assert!(again.send_if_due(T0 + 3599).await.is_none());
    assert!(again.send_if_due(T0 + 3600).await.unwrap().is_ok());
    assert_eq!(token_of(&server, 0), token_of(&server, 1));
    assert!(again.send_if_due(T0 + DAY).await.unwrap().is_ok());
    assert_ne!(token_of(&server, 0), token_of(&server, 2));
    let restarted = heartbeat(dir.path(), &server);
    assert!(restarted.send_if_due(T0 + DAY + 5).await.is_none());
    assert!(
        restarted
            .send_if_due(T0 + DAY + 3600)
            .await
            .unwrap()
            .is_ok()
    );
    assert_eq!(token_of(&server, 2), token_of(&server, 3));
    assert_eq!(server.hits(), 4);
}

#[tokio::test]
async fn midnight_does_not_bypass_the_previous_days_deadline() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let before_midnight = T0 / DAY * DAY + DAY - 600;
    let h = heartbeat(dir.path(), &server);
    assert!(h.send_if_due(before_midnight).await.unwrap().is_ok());
    let restarted = heartbeat(dir.path(), &server);
    assert!(restarted.send_if_due(before_midnight + 601).await.is_none());
    assert!(
        restarted
            .send_if_due(before_midnight + 3600)
            .await
            .unwrap()
            .is_ok()
    );
    assert_ne!(token_of(&server, 0), token_of(&server, 1));
}

#[tokio::test]
async fn backwards_clock_never_opens_the_hourly_gate() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    assert!(h.send_if_due(T0).await.unwrap().is_ok());
    for now in [0, T0 - DAY, T0 - 1, T0 + 3599] {
        assert!(!h.due(now));
        assert!(h.send_if_due(now).await.is_none());
    }
    let restarted = heartbeat(dir.path(), &server);
    assert!(restarted.send_if_due(T0 - DAY).await.is_none());
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn errors_keep_an_hourly_deadline_across_restarts() {
    for response in [
        Some("400 Bad Request"),
        Some("503 Service Unavailable"),
        None,
    ] {
        let server = match response {
            Some(code) => status(code).await,
            None => serve(Some(String::new())).await,
        };
        let dir = tempfile::tempdir().unwrap();
        let h = heartbeat(dir.path(), &server);
        assert!(h.send_if_due(T0).await.unwrap().is_err());
        let restarted = heartbeat(dir.path(), &server);
        assert!(restarted.send_if_due(T0 + 600).await.is_none());
        assert!(restarted.send_if_due(T0 + 3599).await.is_none());
        assert_eq!(server.hits(), 1, "no transport retry");
        assert!(restarted.send_if_due(T0 + 3600).await.unwrap().is_err());
        assert!(restarted.send_if_due(T0 + 4200).await.is_none());
        assert_eq!(server.hits(), 2);
    }
}

#[tokio::test]
async fn repeated_failures_keep_the_longer_backoff_across_restart() {
    let server = status("503 Service Unavailable").await;
    let dir = tempfile::tempdir().unwrap();
    for hour in 0..4 {
        let h = heartbeat(dir.path(), &server);
        assert!(h.send_if_due(T0 + hour * 3600).await.unwrap().is_err());
    }
    let h = heartbeat(dir.path(), &server);
    assert!(!h.due(T0 + 4 * 3600));
    assert!(h.due(T0 + 3 * 3600 + 4800));
    let success = status("204 No Content").await;
    h.configure(true, &success.url, Some("none"));
    h.send_if_due(T0 + 3 * 3600 + 4800).await.unwrap().unwrap();
    assert!(heartbeat(dir.path(), &success).due(T0 + 4 * 3600 + 4800));
}

#[tokio::test]
async fn redirects_never_make_a_followup_request() {
    for code in [301, 302, 303, 307, 308] {
        let server = serve(Some(format!(
            "HTTP/1.1 {code} Redirect\r\nlocation: /followup\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        ))).await;
        let dir = tempfile::tempdir().unwrap();
        let h = heartbeat(dir.path(), &server);
        assert!(
            matches!(h.send_if_due(T0).await, Some(Err(SendError::Status(status))) if status == code)
        );
        assert_eq!(server.hits(), 1);
    }
}

#[tokio::test]
async fn two_windows_share_one_in_flight_attempt() {
    let server = serve(None).await;
    let dir = tempfile::tempdir().unwrap();
    let h = Arc::new(heartbeat(dir.path(), &server));
    let first = {
        let h = h.clone();
        tokio::spawn(async move { h.send_if_due(T0).await })
    };
    server.received().await;
    assert!(h.send_if_due(T0).await.is_none());
    assert!(h.send_if_due(T0 + 3600).await.is_none());
    assert_eq!(server.hits(), 1);
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn cancellation_keeps_the_reserved_deadline_and_closes_the_request() {
    let server = serve(None).await;
    let dir = tempfile::tempdir().unwrap();
    let h = Arc::new(heartbeat(dir.path(), &server));
    let task = {
        let h = h.clone();
        tokio::spawn(async move { h.send_if_due(T0).await })
    };
    server.received().await;
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(Files::in_dir(dir.path()).heartbeat).unwrap())
            .unwrap();
    assert_eq!(saved["next_at"], T0 + 3600);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), server.closed.notified())
        .await
        .unwrap();
    assert!(h.send_if_due(T0 + 5).await.is_none());
    let restarted = heartbeat(dir.path(), &server);
    assert!(restarted.send_if_due(T0 + 5).await.is_none());
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn opting_out_aborts_in_flight_without_resurrecting_state() {
    let server = serve(None).await;
    let dir = tempfile::tempdir().unwrap();
    let h = Arc::new(heartbeat(dir.path(), &server));
    let task = {
        let h = h.clone();
        tokio::spawn(async move { h.send_if_due(T0).await })
    };
    server.received().await;
    let old_token = token_of(&server, 0);
    h.configure(false, &server.url, Some("none"));
    assert!(!Files::in_dir(dir.path()).heartbeat.exists());
    // Re-enabling before the cancelled task completes must not restore its old token.
    let success = status("204 No Content").await;
    h.configure(true, &success.url, Some("none"));
    assert!(matches!(task.await.unwrap(), Some(Err(SendError::Off))));
    tokio::time::timeout(Duration::from_secs(2), server.closed.notified())
        .await
        .unwrap();
    assert!(!Files::in_dir(dir.path()).heartbeat.exists());
    assert!(h.send_if_due(T0 + 5).await.unwrap().is_ok());
    assert_ne!(old_token, token_of(&success, 0));
    h.configure(false, &success.url, Some("none"));
    assert!(!Files::in_dir(dir.path()).heartbeat.exists());
    assert!(h.send_if_due(T0 + DAY).await.is_none());
}

#[tokio::test]
async fn old_and_broken_files_wait_an_hour_before_any_attempt() {
    for text in [
        format!("{} {}", T0 / DAY, "a".repeat(32)),
        format!("{} {}", T0 / DAY - 1, "b".repeat(32)),
        "broken".into(),
        "{\"next_at\":0}".into(),
        "{\"day\":0,\"value\":\"invalid\",\"next_at\":0}".into(),
    ] {
        let server = status("204 No Content").await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Files::in_dir(dir.path()).heartbeat, &text).unwrap();
        let h = heartbeat(dir.path(), &server);
        assert!(!h.due(T0));
        assert!(h.send_if_due(T0).await.is_none());
        let restarted = heartbeat(dir.path(), &server);
        assert!(restarted.send_if_due(T0 + 5).await.is_none());
        assert!(restarted.send_if_due(T0 + 3600).await.unwrap().is_ok());
        if text.starts_with(&format!("{} ", T0 / DAY)) {
            assert_eq!(token_of(&server, 0), "a".repeat(32));
        }
        assert_eq!(server.hits(), 1);
    }
}

#[tokio::test]
async fn persistence_failure_never_sends() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    assert!(h.due(T0));
    std::fs::create_dir(Files::in_dir(dir.path()).heartbeat).unwrap();
    assert!(matches!(
        h.send_if_due(T0).await,
        Some(Err(SendError::Io(_)))
    ));
    assert_eq!(server.hits(), 0);
}

#[tokio::test]
async fn unreadable_and_oversized_state_fail_closed() {
    let server = status("204 No Content").await;
    for oversized in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = Files::in_dir(dir.path()).heartbeat;
        if oversized {
            std::fs::write(&path, vec![b'x'; 4097]).unwrap();
        } else {
            std::fs::create_dir(&path).unwrap();
        }
        let h = heartbeat(dir.path(), &server);
        assert!(matches!(
            h.send_if_due(T0).await,
            Some(Err(SendError::Io(_)))
        ));
    }
    assert_eq!(server.hits(), 0);
}

#[tokio::test]
async fn overflowing_clock_cannot_reserve_less_than_an_hour() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    assert!(matches!(
        h.send_if_due(u64::MAX).await,
        Some(Err(SendError::Io(_)))
    ));
    assert_eq!(server.hits(), 0);
}

#[tokio::test]
async fn idle_and_clock_checks_do_not_send_requests() {
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    for now in [T0, T0 + 3600, T0 + DAY] {
        assert!(h.due(now));
        tokio::task::yield_now().await;
    }
    assert_eq!(server.hits(), 0);
    assert!(!Files::in_dir(dir.path()).heartbeat.exists());
    assert!(h.send_if_due(T0 + DAY).await.unwrap().is_ok());
    assert!(h.due(T0 + 2 * DAY));
    tokio::task::yield_now().await;
    assert_eq!(server.hits(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn the_state_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let server = status("204 No Content").await;
    let dir = tempfile::tempdir().unwrap();
    let h = heartbeat(dir.path(), &server);
    assert!(h.send_if_due(T0).await.unwrap().is_ok());
    assert_eq!(
        std::fs::metadata(Files::in_dir(dir.path()).heartbeat)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn heartbeat_and_opt_in_reports_have_separate_backoff() {
    let server = status("503 Service Unavailable").await;
    let dir = tempfile::tempdir().unwrap();
    let t = Telemetry::new(dir.path().to_path_buf(), "1.2.0+abc1234.dirty");
    let mut config = TelemetryConfig {
        enabled: false,
        heartbeat: true,
        url: server.url.clone(),
    };
    t.apply(&config, Some("none"), T0).unwrap();
    assert!(t.heartbeat().send_if_due(T0).await.unwrap().is_err());
    assert!(!t.is_enabled());
    assert!(!Files::in_dir(dir.path()).id.exists());
    config.enabled = true;
    t.apply(&config, Some("none"), T0).unwrap();
    let now = T0 + DAY;
    assert!(t.send_if_due(now).await.unwrap().is_err());
    assert!(!t.due(now + 599));
    assert!(t.due(now + 600));
    assert!(t.heartbeat().send_if_due(now).await.unwrap().is_err());
    assert!(t.heartbeat().send_if_due(now + 600).await.is_none());
    assert!(t.due(now + 600));
}

#[test]
fn it_is_on_by_default_and_a_config_can_turn_it_off() {
    assert!(TelemetryConfig::default().heartbeat);
    let off: TelemetryConfig = toml::from_str("heartbeat = false").unwrap();
    assert!(!off.heartbeat);
    assert!(!off.enabled);
}
