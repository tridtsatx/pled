//! Final command output is bounded; shell data paths and the error report are not output.

use std::io::{Read, Seek};
use std::path::Path;

use pled_harness_shell::{Outcome, RunOptions, Streams, run_with};
use pled_harness_types::shell_worker::ShellErrorKind;

const LIMIT: usize = 1_048_576;
const PAYLOAD_BYTES: usize = 1_048_593;
const MARKER: &[u8] = b"\n[command output truncated at 1048576 bytes]\n";

struct Run {
    outcome: Outcome,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run(dir: &Path, command: &str) -> Run {
    let mut stdout = tempfile::tempfile().unwrap();
    let mut stderr = tempfile::tempfile().unwrap();
    let streams = Streams {
        stdin: Some(tempfile::tempfile().unwrap()),
        stdout: Some(stdout.try_clone().unwrap()),
        stderr: Some(stderr.try_clone().unwrap()),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let outcome = runtime
        .block_on(run_with(command, dir, streams, RunOptions::default()))
        .unwrap();
    runtime.shutdown_background();
    let read = |file: &mut std::fs::File| {
        let mut bytes = Vec::new();
        file.rewind().unwrap();
        file.read_to_end(&mut bytes).unwrap();
        bytes
    };
    Run {
        outcome,
        stdout: read(&mut stdout),
        stderr: read(&mut stderr),
    }
}

fn payload() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("payload"), vec![b'x'; PAYLOAD_BYTES]).unwrap();
    dir
}

fn assert_limited(bytes: &[u8]) {
    assert_eq!(bytes.len(), LIMIT + MARKER.len());
    assert!(bytes[..LIMIT].iter().all(|byte| *byte == b'x'));
    assert_eq!(&bytes[LIMIT..], MARKER);
}

#[test]
fn builtin_output_is_limited_without_changing_status_or_reporting_an_error() {
    let dir = payload();
    let out = run(dir.path(), "cat payload");
    assert_eq!(out.outcome.status, 0);
    assert_limited(&out.stdout);
    assert!(out.stderr.is_empty());
    assert!(out.outcome.errors.is_empty());
}

#[test]
fn output_at_or_below_the_limit_has_no_marker() {
    let dir = tempfile::tempdir().unwrap();
    for size in [LIMIT - 1, LIMIT] {
        std::fs::write(dir.path().join("payload"), vec![b'x'; size]).unwrap();
        let out = run(dir.path(), "cat payload");
        assert_eq!(out.outcome.status, 0);
        assert_eq!(out.stdout.len(), size);
        assert!(out.stdout.iter().all(|byte| *byte == b'x'));
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn stderr_redirection_is_limited_and_the_next_command_still_prints() {
    let dir = payload();
    let out = run(dir.path(), "cat payload >&2; printf 'after\n'");
    assert_eq!(out.outcome.status, 0);
    assert_eq!(out.stdout, b"after\n");
    assert_limited(&out.stderr);
    assert!(out.outcome.errors.is_empty());
}

#[test]
fn each_command_gets_a_new_budget_and_keeps_its_exit_status() {
    let dir = payload();
    let out = run(
        dir.path(),
        "cat payload; cat payload; printf 'after\n'; false",
    );
    assert_eq!(out.outcome.status, 1);
    let chunk = LIMIT + MARKER.len();
    assert_eq!(out.stdout.len(), chunk * 2 + b"after\n".len());
    assert_limited(&out.stdout[..chunk]);
    assert_limited(&out.stdout[chunk..chunk * 2]);
    assert_eq!(&out.stdout[chunk * 2..], b"after\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn a_child_shell_inherits_destinations_without_an_extra_outer_budget() {
    let dir = payload();
    let out = run(dir.path(), "bash -c 'cat payload; cat payload'");
    assert_eq!(out.outcome.status, 0);
    let chunk = LIMIT + MARKER.len();
    assert_eq!(out.stdout.len(), chunk * 2);
    assert_limited(&out.stdout[..chunk]);
    assert_limited(&out.stdout[chunk..]);
    assert!(out.stderr.is_empty());
}

#[test]
fn pipeline_input_including_a_child_shell_is_not_truncated() {
    let dir = payload();
    for command in [
        "set -o pipefail; cat payload | wc -c | tr -d ' '",
        "set -o pipefail; bash -c 'cat payload' | wc -c | tr -d ' '",
    ] {
        let out = run(dir.path(), command);
        assert_eq!(out.outcome.status, 0, "{command}");
        assert_eq!(out.stdout, b"1048593\n", "{command}");
        assert!(out.stderr.is_empty(), "{command}");
    }
}

#[test]
fn the_last_pipeline_destination_is_limited_without_breaking_the_pipe() {
    let dir = payload();
    let out = run(dir.path(), "set -o pipefail; cat payload | cat");
    assert_eq!(out.outcome.status, 0);
    assert_limited(&out.stdout);
    assert!(out.stderr.is_empty());
}

#[test]
fn file_redirections_preserve_all_data_on_both_streams() {
    let dir = payload();
    let out = run(
        dir.path(),
        "cat payload > saved-out; cat payload 2> saved-err >&2",
    );
    assert_eq!(out.outcome.status, 0);
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
    for name in ["saved-out", "saved-err"] {
        let bytes = std::fs::read(dir.path().join(name)).unwrap();
        assert_eq!(bytes.len(), PAYLOAD_BYTES, "{name}");
        assert!(bytes.iter().all(|byte| *byte == b'x'), "{name}");
    }
}

#[test]
fn command_substitution_keeps_more_than_the_command_output_limit() {
    let dir = payload();
    let out = run(
        dir.path(),
        "x=$(bash -c 'cat payload'); printf '%s\n' \"${#x}\"; printf '%s' \"$x\" > saved",
    );
    assert_eq!(out.outcome.status, 0);
    assert_eq!(out.stdout, b"1048593\n");
    assert!(out.stderr.is_empty());
    let bytes = std::fs::read(dir.path().join("saved")).unwrap();
    assert_eq!(bytes.len(), PAYLOAD_BYTES);
    assert!(bytes.iter().all(|byte| *byte == b'x'));
}

#[test]
fn a_full_stderr_budget_does_not_consume_the_side_channel_error_report() {
    let dir = payload();
    let out = run(
        dir.path(),
        "cat payload >&2; no_such_command_for_output_limit",
    );
    assert_eq!(out.outcome.status, 127);
    assert!(out.stdout.is_empty());
    assert_limited(&out.stderr[..LIMIT + MARKER.len()]);
    assert_eq!(out.outcome.errors.len(), 1);
    assert_eq!(out.outcome.errors[0].kind, ShellErrorKind::CommandNotFound);
    assert_eq!(
        out.outcome.errors[0].subject,
        "no_such_command_for_output_limit"
    );
    assert!(out.outcome.errors[0].text.contains("command not found"));
}

#[cfg(unix)]
#[test]
fn external_output_has_independent_stdout_and_stderr_budgets_and_is_drained() {
    let dir = payload();
    let out = run(
        dir.path(),
        "/bin/sh -c 'cat payload || exit 99; cat payload >&2 || exit 98; exit 23'",
    );
    assert_eq!(out.outcome.status, 23);
    assert_limited(&out.stdout);
    assert_limited(&out.stderr);
    assert!(out.outcome.errors.is_empty());
}

#[cfg(unix)]
#[test]
fn only_the_external_pipeline_stream_reaching_the_tool_is_limited() {
    let dir = payload();
    let out = run(
        dir.path(),
        "set -o pipefail; /bin/sh -c 'cat payload >&2; cat payload; exit 23' | wc -c | tr -d ' '",
    );
    assert_eq!(out.outcome.status, 23);
    assert_eq!(out.stdout, b"1048593\n");
    assert_limited(&out.stderr);
}

#[cfg(windows)]
#[test]
fn native_windows_output_is_drained_on_both_streams() {
    let dir = payload();
    let out = run(
        dir.path(),
        "cmd.exe /d /c 'type payload & type payload >&2 & exit /b 23'",
    );
    assert_eq!(out.outcome.status, 23);
    assert_limited(&out.stdout);
    assert_limited(&out.stderr);
}

#[cfg(unix)]
#[test]
fn duplicated_external_streams_share_one_destination_budget() {
    let dir = payload();
    let out = run(
        dir.path(),
        "/bin/sh -c 'cat payload || exit 99; cat payload >&2 || exit 98; exit 23' 2>&1",
    );
    assert_eq!(out.outcome.status, 23);
    assert_limited(&out.stdout);
    assert!(out.stderr.is_empty());
}
