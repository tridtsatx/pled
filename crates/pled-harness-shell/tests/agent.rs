//! What the shell does for the agent running it (`run_with`): the risk ceiling judged on
//! expanded commands, and the errors reported beside the output. The "home directory" the
//! rules protect is a scratch directory: a wrong verdict deletes nothing that matters.

use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use pled_harness_shell::{Outcome, RunOptions, Streams, run_with};
use pled_harness_types::RiskLevel;
use pled_harness_types::shell_worker::ShellErrorKind;

struct Run {
    outcome: Outcome,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, command: &str, options: RunOptions) -> Run {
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
        .block_on(run_with(command, dir, streams, options))
        .unwrap();
    runtime.shutdown_background();
    let read = |file: &mut std::fs::File| {
        let mut text = String::new();
        file.rewind().unwrap();
        file.read_to_string(&mut text).unwrap();
        text
    };
    Run {
        outcome,
        stdout: read(&mut stdout),
        stderr: read(&mut stderr),
    }
}

/// A scratch directory the rules take for the home directory, with a file in it.
fn scratch_home() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("keep"), "").unwrap();
    let path = home.path().to_path_buf();
    (home, path)
}

fn ceiling(level: RiskLevel, home: &Path) -> RunOptions {
    RunOptions {
        risk_ceiling: Some(level),
        home: Some(home.to_path_buf()),
    }
}

#[test]
fn a_command_above_the_ceiling_is_refused_after_expansion() {
    let dir = tempfile::tempdir().unwrap();
    let (_guard, home) = scratch_home();
    let script = format!(
        "d='{}'\nrm -rf \"$d\"\necho \"rc=$?\"\nrm -rf ./build\necho \"rc=$?\"",
        home.display()
    );
    let run = run(dir.path(), &script, ceiling(RiskLevel::Confirm, &home));

    assert_eq!(run.stdout, "rc=126\nrc=0\n", "stderr: {}", run.stderr);
    assert!(home.join("keep").exists());
    assert!(
        run.stderr
            .starts_with("bash: line 2: rm: denied by policy: "),
        "{}",
        run.stderr
    );
    let denied = &run.outcome.errors[0];
    assert_eq!(denied.kind, ShellErrorKind::DeniedByPolicy);
    assert_eq!(denied.subject, "rm");
}

#[test]
fn the_same_command_runs_when_cleared_for_it_or_without_a_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    for options in [
        |home: &Path| ceiling(RiskLevel::Catastrophic, home),
        |home: &Path| RunOptions {
            risk_ceiling: None,
            home: Some(home.to_path_buf()),
        },
    ] {
        let (_guard, home) = scratch_home();
        let script = format!("rm -rf '{}'\necho \"rc=$?\"", home.display());
        let run = run(dir.path(), &script, options(&home));
        assert_eq!(run.stdout, "rc=0\n", "{}", run.stderr);
        assert!(!home.exists());
        assert!(run.outcome.errors.is_empty());
    }
}

#[test]
fn a_script_run_by_a_child_shell_keeps_the_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let (_guard, home) = scratch_home();
    std::fs::write(
        dir.path().join("s.sh"),
        "rm -rf \"$1\"\necho \"inner=$?\"\n",
    )
    .unwrap();
    let script = format!("bash ./s.sh '{}'", home.display());
    let run = run(dir.path(), &script, ceiling(RiskLevel::Confirm, &home));

    assert_eq!(run.stdout, "inner=126\n", "{}", run.stderr);
    assert!(home.join("keep").exists());
}

#[test]
fn commands_started_by_awk_keep_the_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let (_guard, home) = scratch_home();
    // system(), an output pipe and an input pipe: each runs `rm -rf` of the home directory,
    // judged by the same rules as a command of the script itself. The path has forward slashes:
    // awk hands the command to a shell as text, where a backslash of `C:\Users` is an escape.
    let home_dir = home.display().to_string().replace('\\', "/");
    let script = format!(
        "awk -v d='{home_dir}' 'BEGIN {{ c = \"rm -rf \" d; print \"system\", system(c); \
         print \"x\" | c; print \"pipe\", close(c); c | getline; print \"getline\", close(c) }}'"
    );
    let run = run(dir.path(), &script, ceiling(RiskLevel::Confirm, &home));

    assert_eq!(
        run.stdout, "system 126\npipe 126\ngetline 126\n",
        "{}",
        run.stderr
    );
    assert!(home.join("keep").exists());
    assert!(
        run.stderr.contains("rm: denied by policy: "),
        "{}",
        run.stderr
    );
}

#[test]
fn a_redirection_above_the_ceiling_is_refused_before_it_opens() {
    let dir = tempfile::tempdir().unwrap();
    let (_guard, home) = scratch_home();
    let rc = home.join(".bashrc");
    let script = format!(
        "f='{}'\necho x >> \"$f\"\necho \"rc=$?\"\necho y > ok\ncat ok",
        rc.display()
    );
    let run = run(dir.path(), &script, ceiling(RiskLevel::Confirm, &home));

    assert_eq!(run.stdout, "rc=1\ny\n", "{}", run.stderr);
    assert!(!rc.exists());
    assert!(
        run.stderr.starts_with(&format!(
            "bash: line 2: {}: denied by policy: ",
            rc.display()
        )),
        "{}",
        run.stderr
    );
}

#[test]
fn errors_the_tool_can_hint_at_are_reported_beside_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let script = "greet() { echo hi; }\ngret\ncd -Q\ngrep --no-such-option-zz x f\necho done";
    let run = run(dir.path(), script, RunOptions::default());

    assert_eq!(run.stdout, "done\n");
    let kinds: Vec<(ShellErrorKind, &str)> = run
        .outcome
        .errors
        .iter()
        .map(|e| (e.kind, e.subject.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (ShellErrorKind::CommandNotFound, "gret"),
            (ShellErrorKind::InvalidOption, "cd"),
            (ShellErrorKind::InvalidOption, "grep"),
        ]
    );
    assert!(
        run.outcome.errors[0]
            .suggestions
            .contains(&"greet".to_string())
    );
    assert_eq!(
        run.outcome.errors[1].text.lines().next(),
        Some("cd: -Q: invalid option")
    );
    // stderr is what bash prints, nothing more.
    assert!(
        run.stderr.starts_with(
            "bash: line 2: gret: command not found\nbash: line 3: cd: -Q: invalid option\ncd: usage: cd "
        ),
        "{}",
        run.stderr
    );
}
