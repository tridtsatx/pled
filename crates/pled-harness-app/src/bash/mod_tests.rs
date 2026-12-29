use super::*;

#[test]
fn test_is_bash_mode_and_command_text() {
    assert!(!is_bash_mode(""));
    assert!(!is_bash_mode("hello"));
    assert!(is_bash_mode("!"));
    assert!(is_bash_mode("!ls"));
    assert!(is_bash_mode("!echo hi"));

    assert_eq!(command_text("!ls -la"), "ls -la");
    assert_eq!(command_text("!"), "");
}

#[test]
fn test_is_interactive_rules() {
    // Known programs
    assert!(is_interactive("vim main.rs"));
    assert!(is_interactive("/usr/bin/nvim test.txt"));
    assert!(is_interactive("top"));
    assert!(is_interactive("htop"));
    assert!(is_interactive("less log.txt"));

    // User-prefixed with !
    assert!(is_interactive("!custom_interactive_tool --foo"));

    // Regular non-interactive
    assert!(!is_interactive("echo hello"));
    assert!(!is_interactive("cargo build"));
    assert!(!is_interactive("git status"));
}

#[test]
fn test_output_truncation_keeps_tail_and_notes() {
    let small_data = b"small output\n";
    let (out, trunc) = truncate_output(small_data, 100);
    assert_eq!(out, "small output\n");
    assert!(!trunc);

    let large_data = vec![b'x'; 200];
    let (out, trunc) = truncate_output(&large_data, 50);
    assert!(trunc);
    assert!(out.starts_with("[output truncated: kept last 50 bytes]\n"));
    assert!(out.ends_with(&"x".repeat(50)));
}

// Unix only: a POSIX command line; on Windows it runs in `pled shell-worker`, which a test
// binary of this crate cannot start.
#[cfg(unix)]
#[tokio::test]
async fn capture_drains_both_streams_on_normal_exit() {
    let (_cancel, receiver) = tokio::sync::oneshot::channel();
    let output = run_captured(
        "printf out; printf err >&2",
        std::path::Path::new("."),
        receiver,
    )
    .await
    .unwrap();
    assert_eq!(output.exit_code, Some(0));
    assert!(output.output.contains("out"));
    assert!(output.output.contains("err"));
}

#[cfg(unix)]
#[tokio::test]
async fn cancellation_terminates_capture_and_closes_readers() {
    let (cancel, receiver) = tokio::sync::oneshot::channel();
    let task = run_captured("sleep 30", std::path::Path::new("."), receiver);
    tokio::pin!(task);
    // The first poll spawns the child and both readers before waiting for exit.
    tokio::select! {
        biased;
        result = &mut task => panic!("capture ended before cancellation: {result:?}"),
        _ = std::future::ready(()) => cancel.send(()).unwrap(),
    }
    let result = task.await.expect("cancelled capture returned an error");

    assert_eq!(result.output, "[cancelled by user]\n");
    assert_eq!(result.exit_code, Some(130));
}

#[test]
fn env_overrides_sets_pled_vars_and_appends_exe_parent_without_duplicates() {
    let exe = PathBuf::from("/opt/pled/bin/pled");
    let socket = PathBuf::from("/run/pled/daemon.sock");
    let env = BashEnv {
        exe: Some(exe.clone()),
        socket: Some(socket.clone()),
        session: Some(SessionId::new("ses_42")),
    };
    let base = std::env::join_paths([PathBuf::from("/usr/bin")]).unwrap();
    let vars = env_overrides(&env, Some(&base));
    let get = |name: &str| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    assert_eq!(get("PLED_SOCKET"), Some(socket.as_os_str().to_owned()));
    assert_eq!(get("PLED_SESSION"), Some(OsString::from("ses_42")));
    assert_eq!(get("PLED_EXE"), Some(exe.as_os_str().to_owned()));
    let path_val = get("PATH").expect("PATH override");
    let entries: Vec<PathBuf> = std::env::split_paths(&path_val).collect();
    assert_eq!(
        entries,
        vec![PathBuf::from("/usr/bin"), PathBuf::from("/opt/pled/bin")]
    );

    // Already present in PATH: do not duplicate.
    let existing =
        std::env::join_paths([PathBuf::from("/usr/bin"), PathBuf::from("/opt/pled/bin")]).unwrap();
    let vars_dup = env_overrides(&env, Some(&existing));
    assert!(!vars_dup.iter().any(|(k, _)| k == "PATH"));

    // Remote connection (no local socket): never emit PLED_SESSION without PLED_SOCKET.
    let remote = BashEnv {
        exe: Some(exe),
        socket: None,
        session: Some(SessionId::new("ses_remote")),
    };
    let remote_vars = env_overrides(&remote, Some(&base));
    assert!(!remote_vars.iter().any(|(k, _)| k == "PLED_SOCKET"));
    assert!(!remote_vars.iter().any(|(k, _)| k == "PLED_SESSION"));
    assert!(remote_vars.iter().any(|(k, _)| k == "PLED_EXE"));
}

#[cfg(unix)]
#[tokio::test]
async fn run_captured_with_env_exposes_pled_vars_and_path() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fake_pled = dir.path().join("pled-test-bin");
    std::fs::write(&fake_pled, "#!/bin/sh\nprintf 'from-exe-dir'\n").unwrap();
    let mut perms = std::fs::metadata(&fake_pled).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&fake_pled, perms).unwrap();

    let env = BashEnv {
        exe: Some(fake_pled.clone()),
        socket: Some(PathBuf::from("/tmp/pled-test.sock")),
        session: Some(SessionId::new("ses_abc")),
    };
    let (_cancel, rx) = tokio::sync::oneshot::channel();
    let output = run_captured_with_env(
        "printf '%s|%s|%s|' \"$PLED_EXE\" \"$PLED_SOCKET\" \"$PLED_SESSION\" && pled-test-bin",
        dir.path(),
        &env,
        rx,
    )
    .await
    .unwrap();
    assert_eq!(output.exit_code, Some(0), "output: {}", output.output);
    assert_eq!(
        output.output,
        format!(
            "{}|/tmp/pled-test.sock|ses_abc|from-exe-dir",
            fake_pled.display()
        )
    );
}
