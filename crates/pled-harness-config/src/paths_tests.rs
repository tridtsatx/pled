use super::*;

#[cfg(unix)]
fn os(s: &str) -> Option<OsString> {
    Some(OsString::from(s))
}

#[cfg(unix)]
#[test]
fn runtime_dir_prefers_xdg_then_per_user_state_then_tmp_uid() {
    assert_eq!(
        runtime_dir_from(
            os("/run/user/7"),
            Some(PathBuf::from("/Users/a/.local/state/pled/run")),
            7
        ),
        PathBuf::from("/run/user/7/pled")
    );
    assert_eq!(
        runtime_dir_from(
            None,
            Some(PathBuf::from("/Users/a/.local/state/pled/run")),
            7
        ),
        PathBuf::from("/Users/a/.local/state/pled/run")
    );
    assert_eq!(
        runtime_dir_from(os(""), None, 7),
        PathBuf::from("/tmp/pled-7")
    );
}

#[cfg(unix)]
#[test]
fn a_socket_path_too_long_for_sun_path_moves_to_the_short_private_dir() {
    let short = Paths::under(Path::new("/tmp/p"));
    assert_eq!(short.socket_path(), PathBuf::from("/tmp/p/run/daemon.sock"));

    let long_root = PathBuf::from(format!("/tmp/{}", "d".repeat(150)));
    let long = Paths::under(&long_root);
    let socket = long.socket_path();
    assert_eq!(socket.parent(), Some(socket::short_private_dir().as_path()));
    assert!(socket::check_socket_path(&socket).is_ok());
    assert_eq!(socket, long.socket_path());
}

#[test]
fn sandbox_files_live_in_state_and_cache() {
    let paths = Paths::under(Path::new("/tmp/p"));
    assert_eq!(
        paths.sandbox_consent_file(),
        PathBuf::from("/tmp/p/state/sandbox-consent.toml")
    );
    assert_eq!(
        paths.sandbox_tmp_base(),
        PathBuf::from("/tmp/p/cache/sandbox-tmp")
    );
}

/// The Windows Known Folders layout, checked on every OS: config in Roaming, everything
/// else (including the runtime dir that holds the pid file) in Local.
#[test]
fn windows_layout_uses_roaming_for_config_and_local_for_the_rest() {
    let roaming = PathBuf::from(r"C:\Users\a\AppData\Roaming");
    let local = PathBuf::from(r"C:\Users\a\AppData\Local");
    let paths =
        windows_paths(Some(roaming.clone()), Some(local.clone())).expect("both roots given");

    assert_eq!(paths.config_file, roaming.join("Pled").join("config.toml"));
    assert_eq!(paths.data_dir, local.join("Pled").join("data"));
    assert_eq!(paths.state_dir, local.join("Pled").join("state"));
    assert_eq!(paths.cache_dir, local.join("Pled").join("cache"));
    assert_eq!(paths.runtime_dir, local.join("Pled").join("run"));
    assert_eq!(paths.pid_file(), local.join("Pled/run/daemon.pid"));
    assert_eq!(paths.memory_file(), roaming.join("Pled").join("memory.md"));
}

#[test]
fn windows_layout_needs_both_roots() {
    assert!(windows_paths(None, Some(PathBuf::from(r"C:\Local"))).is_none());
    assert!(windows_paths(Some(PathBuf::from(r"C:\Roaming")), None).is_none());
}
