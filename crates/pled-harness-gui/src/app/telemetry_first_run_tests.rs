use std::path::PathBuf;

use pled_harness_app::app::ReplyScope;
use pled_harness_client::ClientOptions;
use pled_harness_config::Paths;
use pled_harness_config::registry::SettingsTab;
use pled_harness_types::{Attach, Config, Reply, TelemetryStatus};

use crate::GuiOptions;
use crate::remote::RemoteHost;
use crate::shell::overlays::{build_first_run_input, build_settings_input};

use super::observe::mark_bg_dirty;
use super::{AppModel, AppUpdate, BridgeRuntime, GuiBg, GuiHookContext, hooks};

fn apply_status(model: &mut AppModel, status: TelemetryStatus) {
    let bg = GuiBg::Reply {
        scope: ReplyScope::Global {
            context: model.core.ui_context(),
        },
        kind: None,
        global_refresh: false,
        res: Ok(Reply::TelemetryStatus(Box::new(status))),
    };
    let mut update = AppUpdate::default();
    mark_bg_dirty(&bg, &mut update);
    let _ = hooks::handle_core_bg_response(bg, &mut model.core, GuiHookContext::default());
    assert!(update.chrome);
    assert!(update.settings);
}

fn status(enabled: bool, page_url: Option<&str>) -> TelemetryStatus {
    TelemetryStatus {
        enabled,
        id: Some("a".repeat(64)),
        page_url: page_url.map(str::to_owned),
        last_sent: None,
    }
}

#[test]
fn first_run_banner_includes_the_local_config_diagnostic() {
    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().unwrap();
    let paths = Paths::under(scratch.path());
    std::fs::write(&paths.config_file, "[ui]\nauto_coppy = true\n").unwrap();
    let mut model = AppModel::new(
        Config::default(),
        paths,
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );
    model.core.config_notice_shown = pled_harness_config::check(&model.core.paths);
    let text = build_first_run_input(&model).config_notice.unwrap();
    assert!(
        text.contains("ui.auto_coppy: unknown key") && text.contains("did you mean ui.auto_copy?"),
        "{text}"
    );
    drop(model);
    rt.shutdown();
}

#[test]
fn first_run_report_link_follows_local_status_replies_and_disabling() {
    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut config = Config::default();
    config.telemetry.enabled = true;
    let mut model = AppModel::new(
        config,
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );
    let mut input = build_first_run_input(&model);
    assert_eq!(input.telemetry_page_url(), None);

    apply_status(
        &mut model,
        status(true, Some("https://reports.example/personal/first")),
    );
    input.update_snapshot(build_first_run_input(&model));
    assert_eq!(
        input.telemetry_page_url(),
        Some("https://reports.example/personal/first")
    );

    let mut rotated = status(true, Some("https://reports.example/personal/second"));
    rotated.id = Some("b".repeat(64));
    apply_status(&mut model, rotated);
    input.update_snapshot(build_first_run_input(&model));
    assert_eq!(
        input.telemetry_page_url(),
        Some("https://reports.example/personal/second")
    );

    // A disabled status wins even before the config write catches up, including a stale URL.
    apply_status(
        &mut model,
        status(false, Some("https://reports.example/personal/second")),
    );
    input.update_snapshot(build_first_run_input(&model));
    assert!(!input.telemetry_enabled);
    assert_eq!(input.telemetry_page_url(), None);

    drop(model);
    rt.shutdown();
}

#[test]
fn first_run_does_not_invent_a_report_url_or_undo_a_pending_switch() {
    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut model = AppModel::new(
        Config::default(),
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );
    apply_status(&mut model, status(false, None));
    let mut input = build_first_run_input(&model);
    input.telemetry_enabled = true;
    input.update_snapshot(build_first_run_input(&model));
    assert!(
        input.telemetry_enabled,
        "an unrelated refresh must not undo the click"
    );
    assert_eq!(input.telemetry_page_url(), None);

    for url in [None, Some(""), Some("  ")] {
        apply_status(&mut model, status(true, url));
        input.update_snapshot(build_first_run_input(&model));
        assert_eq!(input.telemetry_page_url(), None);
    }
    apply_status(
        &mut model,
        status(true, Some("https://reports.example/personal/current")),
    );
    input.update_snapshot(build_first_run_input(&model));
    input.telemetry_enabled = false;
    input.update_snapshot(build_first_run_input(&model));
    assert_eq!(
        input.telemetry_page_url(),
        None,
        "opt-out hides the link immediately"
    );

    drop(model);
    rt.shutdown();
}

#[test]
fn remote_first_run_and_settings_snapshots_never_expose_telemetry_credentials() {
    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let paths = Paths::under(scratch.path());
    let remote = RemoteHost::new(&paths, "host").expect("remote host");
    let mut client = ClientOptions::new(paths, "test");
    client.spawn_daemon = false;
    let mut model = AppModel::from_options(
        GuiOptions {
            client,
            config: Config::default(),
            attach: Attach::Latest {
                cwd: PathBuf::from("/workspace"),
            },
            attach_overrides: Vec::new(),
            initial_prompt: None,
            cwd: PathBuf::from("/workspace"),
            app_version: "test".to_owned(),
            remote: Some(remote),
            pair_code: None,
        },
        rt.handle().clone(),
    );
    // Even an already cached or accidentally delivered credential cannot enter a remote view.
    apply_status(
        &mut model,
        status(true, Some("https://reports.example/personal/secret")),
    );
    let mut input = build_first_run_input(&model);
    assert!(input.remote);
    assert!(input.telemetry_status.is_none());
    assert_eq!(input.telemetry_page_url(), None);
    let settings = build_settings_input(&model, SettingsTab::Privacy);
    assert!(settings.telemetry_status.is_none());
    assert_ne!(settings.initial_tab, SettingsTab::Privacy);

    input.telemetry_enabled = true;
    input.telemetry_status = Some(Box::new(status(
        true,
        Some("https://reports.example/personal/secret"),
    )));
    assert_eq!(input.telemetry_page_url(), None);

    drop(model);
    rt.shutdown();
}
