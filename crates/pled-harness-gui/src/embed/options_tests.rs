use super::*;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
}

fn options(dir: &std::path::Path, handle: Handle) -> EmbedOptions {
    EmbedOptions::new(Paths::under(dir), handle, dir.join("project"))
}

#[test]
fn defaults_connect_only_and_never_replace_a_daemon() {
    let rt = runtime();
    let dir = tempfile::tempdir().expect("scratch dir");
    let gui = options(dir.path(), rt.handle().clone()).into_gui_options(Config::default());

    assert!(
        !gui.client.spawn_daemon,
        "constructing a panel starts nothing"
    );
    assert!(!gui.client.replace_outdated_daemon);
    assert_eq!(gui.client.daemon_home, None);
    assert_eq!(
        gui.client.socket_path(),
        Paths::under(dir.path()).socket_path()
    );
    assert_eq!(gui.cwd, dir.path().join("project"));
    assert_eq!(
        gui.attach,
        Attach::Latest {
            cwd: dir.path().join("project")
        }
    );
    assert_eq!(gui.app_version, APP_VERSION);
}

#[test]
fn spawn_policy_carries_the_binary_and_still_replaces_nothing() {
    let rt = runtime();
    let dir = tempfile::tempdir().expect("scratch dir");
    let mut opts = options(dir.path(), rt.handle().clone());
    opts.daemon = DaemonPolicy::Spawn {
        binary: PathBuf::from("/opt/pled/pled"),
        home: Some(dir.path().to_path_buf()),
    };
    opts.socket = Some(dir.path().join("custom.sock"));
    let gui = opts.into_gui_options(Config::default());

    assert!(gui.client.spawn_daemon);
    assert!(!gui.client.replace_outdated_daemon);
    assert_eq!(gui.client.exe, Some(PathBuf::from("/opt/pled/pled")));
    assert_eq!(gui.client.daemon_home, Some(dir.path().to_path_buf()));
    assert_eq!(gui.client.socket_path(), dir.path().join("custom.sock"));
}

#[test]
fn given_config_and_attach_are_used_as_they_are() {
    let rt = runtime();
    let dir = tempfile::tempdir().expect("scratch dir");
    let mut config = Config::default();
    config.ui.auto_copy = !config.ui.auto_copy;
    let mut opts = options(dir.path(), rt.handle().clone());
    opts.attach = Some(Attach::Resume {
        session: pled_harness_types::SessionId::new("ses-1"),
    });
    let gui = opts.into_gui_options(config.clone());

    assert_eq!(gui.config.ui.auto_copy, config.ui.auto_copy);
    assert_eq!(
        gui.attach,
        Attach::Resume {
            session: pled_harness_types::SessionId::new("ses-1")
        }
    );
}

#[test]
fn a_missing_config_file_falls_back_to_the_defaults() {
    let dir = tempfile::tempdir().expect("scratch dir");
    let config = load_config(&Paths::under(dir.path()));
    assert_eq!(config.ui.auto_copy, Config::default().ui.auto_copy);
}
