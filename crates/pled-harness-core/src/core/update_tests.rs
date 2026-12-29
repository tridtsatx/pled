use pled_harness_types::{Config, Event, Reply, Request, UpdatePhase, UpdateStatus};
use pled_harness_update::CheckState;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast;

use crate::rpc::harness::Harness;

use super::{Step, next_step};

fn config(check: bool, auto: bool) -> Config {
    let mut config = Config::default();
    config.update.check = check;
    config.update.auto = auto;
    config
}

fn status(latest: Option<&str>, can_auto: bool, phase: UpdatePhase) -> UpdateStatus {
    UpdateStatus {
        current: "1.1.0".into(),
        latest: latest.map(str::to_string),
        variant: "v3".into(),
        source: Default::default(),
        can_auto,
        checked_at: Some(1),
        phase,
        ..UpdateStatus::default()
    }
}

async fn completion(events: &mut broadcast::Receiver<(u64, Event)>) -> Box<UpdateStatus> {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Event::UpdateStatus(status) = events.recv().await.unwrap().1 {
                return status;
            }
        }
    })
    .await
    .expect("update did not finish")
}

#[tokio::test]
async fn failed_check_backs_off_across_activity_and_restart_but_manual_retry_works() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = config(true, true);
    config.provider.proxy = Some("none".into());
    config.update.base_url = format!("http://{}", listener.local_addr().unwrap());
    let first = Harness::with_config(config.clone()).await;
    let path = first.core.deps.paths.update_state_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"checked_at":1,"latest":"5.0.0"}"#).unwrap();
    let mut events = first.core.subscribe_global();
    first.core.update_at_start();
    let server = tokio::spawn(async move {
        for (code, body) in [
            ("503 Unavailable", ""),
            (
                "200 OK",
                r#"{"files":[{"name":"pled-harness-99.0.0-x86_64-linux-v3"}]}"#,
            ),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 2048];
            assert!(socket.read(&mut buf).await.unwrap() > 0);
            let reply = format!(
                "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    let failed = completion(&mut events).await;
    assert!(matches!(failed.phase, UpdatePhase::Failed { .. }));
    assert_eq!(failed.checked_at, Some(1));
    assert_eq!(failed.latest.as_deref(), Some("5.0.0"));
    let saved = CheckState::load(&path);
    assert!(!saved.due(super::now_secs()));
    assert_eq!(saved.checked_at, Some(1));
    assert_eq!(saved.latest, failed.latest);
    first.core.update_activity();
    assert_eq!(
        first.core.handle_update(&Request::UpdateStatus),
        Some(Reply::UpdateStatus(failed))
    );

    let restarted = Harness::with_config(config).await;
    let path = restarted.core.deps.paths.update_state_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    saved.save(&path).unwrap();
    let mut events = restarted.core.subscribe_global();
    restarted.core.update_at_start();
    restarted.core.update_activity();
    let Some(Reply::UpdateStatus(cached)) = restarted.core.handle_update(&Request::UpdateStatus)
    else {
        panic!("no cached status");
    };
    assert_eq!(cached.phase, UpdatePhase::Idle);
    assert_eq!(cached.checked_at, Some(1));
    assert_eq!(cached.latest, saved.latest);
    let main = restarted.main();
    let _turn = main.turn_lock.lock().await;
    assert_eq!(restarted.core.running_work().turns, 1);
    let Some(Reply::UpdateStatus(retry)) = restarted.core.handle_update(&Request::UpdateCheck)
    else {
        panic!("manual check refused");
    };
    assert_eq!(retry.phase, UpdatePhase::Checking);
    let done = completion(&mut events).await;
    assert_eq!(done.phase, UpdatePhase::Idle);
    assert_eq!(done.latest.as_deref(), Some("99.0.0"));
    assert!(done.checked_at > saved.checked_at);
    assert_eq!(CheckState::load(&path).checked_at, done.checked_at);
    server.await.unwrap();
}

#[tokio::test]
async fn client_setup_failure_also_counts_as_an_attempt() {
    let mut config = config(true, false);
    config.provider.proxy = Some("://invalid".into());
    config.update.base_url = "http://127.0.0.1:0".into();
    let h = Harness::with_config(config).await;
    let path = h.core.deps.paths.update_state_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut events = h.core.subscribe_global();
    h.core.update_at_start();
    assert!(matches!(
        completion(&mut events).await.phase,
        UpdatePhase::Failed { .. }
    ));
    let state = CheckState::load(&path);
    assert!(!state.due(super::now_secs()));
    assert_eq!(state.checked_at, None);
    assert_eq!(state.latest, None);
}

#[test]
fn a_new_release_waits_for_the_turn_and_a_failed_install_does_not_refetch() {
    let config = config(true, true);
    let mut state = super::UpdateState {
        status: status(Some("1.2.0"), true, UpdatePhase::Idle),
        started: true,
        attempted_at: Some(super::now_secs()),
        pending: Some(pled_harness_update::Release {
            name: "pled-harness-1.2.0-x86_64-linux-v3".into(),
            version: "1.2.0".into(),
            variant: "v3".into(),
            size: None,
            sha256: None,
        }),
        run_id: 0,
    };
    assert_eq!(state.step(&config, 1), Step::Idle);
    assert_eq!(state.step(&config, 0), Step::Install);
    assert!(matches!(
        state.begin_install(),
        super::Run::Install {
            pending: Some(_),
            ..
        }
    ));
    state.status.phase = UpdatePhase::Failed {
        message: "bad hash".into(),
    };
    assert_eq!(state.step(&config, 0), Step::Idle);
}

#[test]
fn update_defaults_check_on_and_auto_off() {
    let config = Config::default();
    assert!(config.update.check);
    assert!(!config.update.auto);
    assert_eq!(config.update.base_url, "https://pled.sh");
}

#[test]
fn nothing_happens_while_a_turn_runs_or_checking_is_off() {
    let idle = status(Some("1.2.0"), true, UpdatePhase::Idle);
    assert_eq!(next_step(&config(true, true), &idle, true, 1), Step::Idle);
    assert_eq!(next_step(&config(true, true), &idle, false, 1), Step::Idle);
    assert_eq!(next_step(&config(false, true), &idle, true, 0), Step::Idle);
}

#[test]
fn a_due_check_comes_first_then_the_install() {
    let idle = status(Some("1.2.0"), true, UpdatePhase::Idle);
    assert_eq!(next_step(&config(true, true), &idle, true, 0), Step::Check);
    assert_eq!(
        next_step(&config(true, true), &idle, false, 0),
        Step::Install
    );
}

#[test]
fn install_needs_auto_a_newer_release_and_a_binary_it_may_replace() {
    let newer = status(Some("1.2.0"), true, UpdatePhase::Idle);
    assert_eq!(
        next_step(&config(true, false), &newer, false, 0),
        Step::Idle
    );
    let manual = status(Some("1.2.0"), false, UpdatePhase::Idle);
    assert_eq!(
        next_step(&config(true, true), &manual, false, 0),
        Step::Idle
    );
    let current = status(Some("1.1.0"), true, UpdatePhase::Idle);
    assert_eq!(
        next_step(&config(true, true), &current, false, 0),
        Step::Idle
    );
    let unknown = status(None, true, UpdatePhase::Idle);
    assert_eq!(
        next_step(&config(true, true), &unknown, false, 0),
        Step::Idle
    );
}

#[test]
fn an_installed_update_is_not_installed_again() {
    let done = status(
        Some("1.2.0"),
        true,
        UpdatePhase::Installed {
            version: "1.2.0".into(),
        },
    );
    assert_eq!(next_step(&config(true, true), &done, false, 0), Step::Idle);
}

#[tokio::test]
async fn channel_change_preserves_installing_and_supersedes_stale_check() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = config(true, false);
    cfg.provider.proxy = Some("none".into());
    cfg.update.base_url = format!("http://{}", listener.local_addr().unwrap());
    let h = Harness::with_config(cfg.clone()).await;
    {
        let mut st = h.core.update.lock();
        st.started = true;
        st.status.phase = UpdatePhase::Installing;
        st.status.channel = pled_harness_types::UpdateChannel::Stable;
    }
    let mut next_cfg = cfg.clone();
    next_cfg.update.channel = pled_harness_types::UpdateChannel::Nightly;
    h.core.update_config_changed(&cfg, &next_cfg);
    assert_eq!(
        h.core.update.lock().status.phase,
        UpdatePhase::Installing,
        "channel toggle must not clobber an in-flight install"
    );

    // Now test superseding a slow check via run_id bump.
    let mut events = h.core.subscribe_global();
    {
        let mut st = h.core.update.lock();
        st.status.phase = UpdatePhase::Checking;
        st.status.channel = pled_harness_types::UpdateChannel::Nightly;
        st.run_id = 1;
    }
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0; 1024];
        let _ = socket.read(&mut buf).await;
        let body = r#"{"files":[]}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(reply.as_bytes()).await;
    });
    h.core.update_config_changed(&next_cfg, &cfg);
    let done = completion(&mut events).await;
    assert_eq!(done.channel, pled_harness_types::UpdateChannel::Stable);
    assert!(h.core.update.lock().run_id >= 2);
    server.await.unwrap();
}

#[tokio::test]
async fn backup_db_pre_nightly_creates_consistent_sqlite_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("pled.db");
    let store = pled_harness_store::Store::open(&db_path).unwrap();
    let sid = pled_harness_types::SessionId::generate();
    let meta = pled_harness_types::SessionMeta::new(
        sid,
        dir.path().to_path_buf(),
        pled_harness_types::ModelRoute::new("openai", "gpt-4o"),
    );
    store.upsert_session(&meta).await.unwrap();

    super::backup_db_pre_nightly(db_path.clone()).await;
    let backup = dir.path().join("pled.db.pre-nightly");
    assert!(backup.is_file(), "pre-nightly snapshot must exist");
    let reopened = pled_harness_store::Store::open(&backup).unwrap();
    let page = reopened
        .list_sessions(pled_harness_store::SessionFilter::default())
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}
