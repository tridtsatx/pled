use std::path::Path;

use super::*;

#[test]
fn line_endings_follow_the_file_being_overwritten() {
    let crlf = "one\r\ntwo\r\n";
    assert_eq!(
        preserve_line_endings("a\nb\n".to_string(), Some(crlf)),
        "a\r\nb\r\n"
    );
    assert_eq!(
        preserve_line_endings("a\r\nb\r\n".to_string(), Some(crlf)),
        "a\r\nb\r\n",
        "no double CR"
    );
    assert_eq!(
        preserve_line_endings("a\nb\n".to_string(), Some("one\ntwo\n")),
        "a\nb\n"
    );
    assert_eq!(
        preserve_line_endings("a\r\nb\r\n".to_string(), None),
        "a\r\nb\r\n",
        "a new file keeps what the model wrote"
    );
    assert_eq!(
        preserve_line_endings("one line".to_string(), Some(crlf)),
        "one line"
    );
}

#[test]
fn display_path_is_relative_and_native() {
    let shown = display_path(Path::new("src").join("main.rs").as_path());
    if cfg!(windows) {
        assert_eq!(shown, r"src\main.rs");
    } else {
        assert_eq!(shown, "src/main.rs");
    }
}

#[test]
fn shell_flag_matches_the_shell() {
    if cfg!(windows) {
        assert_eq!(command_shell_flag(), "/c");
    } else {
        assert_eq!(command_shell_flag(), "-c");
        assert_eq!(command_shell(), PathBuf::from("sh"));
    }
}

#[tokio::test]
async fn shell_command_passes_quotes_through_as_written() {
    let output = shell_command("echo \"a  b\"").output().await.unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    // `cmd.exe` echoes the quotes it was given; `sh` has eaten them. Either way the
    // inner spaces survive, which backslash-escaped quotes would not give.
    let expected = if cfg!(windows) { "\"a  b\"" } else { "a  b" };
    assert_eq!(text.trim_end(), expected);
}
