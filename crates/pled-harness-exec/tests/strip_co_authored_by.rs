//! A commit a task makes loses its `Co-Authored-By:` trailers, through the
//! environment `TaskManager::spawn` injects, and the repository's own
//! `commit-msg` hook still runs. A temp repo per test; nothing outside it is
//! configured (the user's and the system's git config are switched off).

#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use pled_harness_exec::{TaskManager, TaskSpec, WaitResult};
use pled_harness_types::{AgentId, ExecConfig, SessionId};

const MESSAGE: &str = "feat: thing\n\nWhy it matters.\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nco-authored-by: Other <other@example.com>\n";

/// Set the repo up with a `commit-msg` hook that records that it ran and what it saw.
const SETUP: &str = r#"
git init -q . &&
printf '%s\n' '#!/bin/sh' 'echo ran >> hook.log' 'cat "$1" > seen.msg' > .git/hooks/commit-msg &&
chmod +x .git/hooks/commit-msg &&
echo content > file && git add file &&
"#;

fn git_has_config_hooks() -> bool {
    let out = std::process::Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .filter(|out| out.status.success());
    let Some(out) = out else { return false };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut nums = text
        .trim()
        .trim_start_matches("git version ")
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse::<u32>().ok());
    matches!((nums.next(), nums.next()), (Some(a), Some(b)) if (a, b) >= (2, 54))
}

/// Run `script` in `dir` as a task and return its exit code.
async fn run(dir: &Path, script: &str, strip: bool, extra_env: &[(&str, &str)]) -> Option<i32> {
    let spool = tempfile::tempdir().unwrap();
    let mgr = TaskManager::new(spool.path().to_path_buf(), ExecConfig::default());
    let mut spec = TaskSpec::new(SessionId::generate(), AgentId::generate(), script, dir);
    spec.strip_co_authored_by = strip;
    for (name, value) in [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "T"),
        ("GIT_AUTHOR_EMAIL", "t@example.com"),
        ("GIT_COMMITTER_NAME", "T"),
        ("GIT_COMMITTER_EMAIL", "t@example.com"),
    ]
    .iter()
    .chain(extra_env)
    {
        spec.env.push((name.to_string(), value.to_string()));
    }
    let info = mgr.spawn(spec).await.unwrap();
    match mgr.wait(&info.id, Duration::from_secs(30), false).await {
        WaitResult::Ended(ended) => ended.exit_code,
        other => panic!("did not end: {other:?}"),
    }
}

fn commit_script(message_file: &str, flags: &str) -> String {
    format!("{SETUP} git commit -q {flags} -F {message_file}")
}

fn log_message(dir: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["log", "-1", "--format=%B"])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn repo_with_message() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("msg.txt"), MESSAGE).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn trailers_are_removed_and_the_repo_hook_still_runs() {
    if !git_has_config_hooks() {
        eprintln!("skipped: needs git 2.54+");
        return;
    }
    let dir = repo_with_message();
    let code = run(dir.path(), &commit_script("msg.txt", ""), true, &[]).await;
    assert_eq!(code, Some(0));
    assert_eq!(
        log_message(dir.path()).trim_end(),
        "feat: thing\n\nWhy it matters."
    );
    let log = std::fs::read_to_string(dir.path().join("hook.log")).unwrap();
    assert_eq!(log, "ran\n", "the repository's hook ran exactly once");
    // The repo hook ran after ours and saw the cleaned message.
    let seen = std::fs::read_to_string(dir.path().join("seen.msg")).unwrap();
    assert!(!seen.to_lowercase().contains("co-authored-by"), "{seen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn amend_is_cleaned_too() {
    if !git_has_config_hooks() {
        eprintln!("skipped: needs git 2.54+");
        return;
    }
    let dir = repo_with_message();
    // The first commit goes through with the trailers in (setting off), the
    // amend with the setting on takes them out.
    let first = run(dir.path(), &commit_script("msg.txt", ""), false, &[]).await;
    assert_eq!(first, Some(0));
    assert!(log_message(dir.path()).contains("Co-Authored-By: Claude"));
    let amend = run(dir.path(), "git commit -q --amend -F msg.txt", true, &[]).await;
    assert_eq!(amend, Some(0));
    assert_eq!(
        log_message(dir.path()).trim_end(),
        "feat: thing\n\nWhy it matters."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_commit_is_cleaned() {
    if !git_has_config_hooks() {
        eprintln!("skipped: needs git 2.54+");
        return;
    }
    let dir = repo_with_message();
    let script = format!(
        "{SETUP} git commit -q -m base && git checkout -q -b side && echo s > s && git add s \
         && git commit -q -m side && git checkout -q - && echo m > m && git add m && git commit -q -m main \
         && git merge --no-ff -q side -F msg.txt"
    );
    let code = run(dir.path(), &script, true, &[]).await;
    assert_eq!(code, Some(0));
    assert_eq!(
        log_message(dir.path()).trim_end(),
        "feat: thing\n\nWhy it matters."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_setting_off_the_message_is_intact() {
    let dir = repo_with_message();
    let code = run(dir.path(), &commit_script("msg.txt", ""), false, &[]).await;
    assert_eq!(code, Some(0));
    assert_eq!(log_message(dir.path()).trim_end(), MESSAGE.trim_end());
    let log = std::fs::read_to_string(dir.path().join("hook.log")).unwrap();
    assert_eq!(log, "ran\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_config_entries_survive_the_injection() {
    if !git_has_config_hooks() {
        eprintln!("skipped: needs git 2.54+");
        return;
    }
    let dir = repo_with_message();
    // The task already carries a config entry: the author name is set through it.
    let env = [
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "user.name"),
        ("GIT_CONFIG_VALUE_0", "Entry Author"),
    ];
    let script =
        format!("{SETUP} unset GIT_AUTHOR_NAME GIT_COMMITTER_NAME && git commit -q -F msg.txt");
    let code = run(dir.path(), &script, true, &env).await;
    assert_eq!(code, Some(0));
    assert_eq!(
        log_message(dir.path()).trim_end(),
        "feat: thing\n\nWhy it matters."
    );
    let out = std::process::Command::new("git")
        .args(["log", "-1", "--format=%an"])
        .current_dir(dir.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Entry Author");
}
