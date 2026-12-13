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
fn test_bash_mode_entered_and_left_by_typing_and_deleting_bang() {
    let mut input = crate::state::InputState::default();
    assert!(!is_bash_mode(&input.text));

    // Typing '!' as first character enters bash mode
    input.insert_char('!');
    assert!(is_bash_mode(&input.text));

    input.insert_str("cargo check");
    assert!(is_bash_mode(&input.text));
    assert_eq!(command_text(&input.text), "cargo check");

    // Deleting back to empty leaves bash mode
    while !input.text.is_empty() {
        input.backspace();
    }
    assert!(!is_bash_mode(&input.text));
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
