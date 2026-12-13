use super::*;

#[test]
fn a_failure_shows_stderr_else_stdout_trimmed_and_capped() {
    assert_eq!(
        failure_text(b"  + PATH\n", b"Error: no access\r\n"),
        "Error: no access"
    );
    assert_eq!(
        failure_text(b"  + PATH\n  boom\n", b" \n"),
        "+ PATH\n  boom"
    );
    assert_eq!(failure_text(b"", b""), "");
    let long = "x".repeat(FAILURE_MAX_CHARS + 50) + "END";
    let text = failure_text(b"", long.as_bytes());
    assert_eq!(text.chars().count(), FAILURE_MAX_CHARS);
    assert!(text.ends_with("END"));
}
