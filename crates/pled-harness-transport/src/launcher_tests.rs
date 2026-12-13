use std::io::ErrorKind;
use std::path::Path;

use super::*;

#[test]
fn only_a_refused_batch_file_is_a_batch_refusal() {
    for batch in ["claude.cmd", r"C:\npm\claude.CMD", "setup.bat"] {
        assert!(
            is_batch_refusal(Path::new(batch), ErrorKind::InvalidInput),
            "{batch}"
        );
        assert!(
            !is_batch_refusal(Path::new(batch), ErrorKind::NotFound),
            "{batch}"
        );
        assert!(
            !is_batch_refusal(Path::new(batch), ErrorKind::PermissionDenied),
            "{batch}"
        );
    }
    // A NUL byte in the arguments of a real program is not a launcher's doing.
    assert!(!is_batch_refusal(
        Path::new("claude.exe"),
        ErrorKind::InvalidInput
    ));
    assert!(!is_batch_refusal(
        Path::new("claude"),
        ErrorKind::InvalidInput
    ));
}

#[test]
fn a_failed_start_keeps_its_cause_and_the_name_the_user_gave() {
    let cmd = Command::new("claude");
    let error = spawn_error(&cmd, "claude", io::Error::from(ErrorKind::PermissionDenied));
    match error {
        TransportError::Spawn { command, source } => {
            assert_eq!(command, "claude");
            assert_eq!(source.kind(), ErrorKind::PermissionDenied);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_path_given_to_a_cli_loses_the_extended_length_prefix_on_windows_only() {
    let text = cli_path(Path::new(r"\\?\C:\work\proj"));
    if cfg!(windows) {
        assert_eq!(text, r"C:\work\proj");
    } else {
        assert_eq!(text, r"\\?\C:\work\proj");
    }
    assert_eq!(cli_path(Path::new("/home/u/proj")), "/home/u/proj");
}

#[cfg(unix)]
#[test]
fn elsewhere_the_program_is_started_as_given_with_only_the_sanitized_environment() {
    let cmd = command(
        Path::new("claude"),
        &["ANTHROPIC_BASE_URL"],
        &[("FORCED", "1")],
        &[("EXTRA".to_string(), "2".to_string())],
    );
    assert_eq!(cmd.as_std().get_program(), "claude");
    let envs: std::collections::HashMap<_, _> = cmd
        .as_std()
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string())))
        .collect();
    assert_eq!(envs.get("FORCED").map(String::as_str), Some("1"));
    assert_eq!(envs.get("EXTRA").map(String::as_str), Some("2"));
    assert!(!envs.contains_key("ANTHROPIC_BASE_URL"));
}
