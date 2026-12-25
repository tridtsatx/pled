use std::path::Path;
use std::sync::Arc;

use pled_harness_types::state::PermissionDecision;
use pled_harness_types::{Mode, RiskLevel};
use serde_json::json;

use super::BashTool;
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{Tool, ToolError};

fn concurrent(command: &str) -> bool {
    BashTool::default().runs_concurrently(&json!({ "command": command }), Path::new("/work/repo"))
}

#[test]
fn reads_that_need_no_prompt_run_alongside_each_other() {
    for command in [
        "git status --short",
        "git log --oneline -5",
        "ls -la crates",
        "rg -n foo src",
        "wc -l src/main.rs",
        "cat Cargo.toml | head -20",
        "timeout 0.3 tail -f /dev/null; echo done",
    ] {
        assert!(concurrent(command), "{command} only reads");
    }
}

#[test]
fn anything_that_may_write_or_ask_keeps_its_place() {
    for command in [
        "rm -rf build",
        "cargo build",
        "echo hi > out.txt",
        "sed -i s/a/b/ file",
        "git commit -m x",
        "cat .env",
        "cat ../../secret",
        "find . -delete",
        "ls $(whoami)",
        "ls & touch x",
        "ls &>/dev/null touch x",
        "{ ls; touch x; }",
        "",
    ] {
        assert!(!concurrent(command), "{command:?} must stay sequential");
    }
    assert!(
        !BashTool::default().runs_concurrently(&json!({}), Path::new("/work")),
        "no command, nothing to prove"
    );
}

/// Plan mode's allowlist admits these, but each runs a script, a program from
/// its arguments, or project code: nothing to run beside another call.
#[test]
fn reads_by_interpretation_still_run_one_at_a_time() {
    for command in [
        "cargo metadata --locked --format-version 1",
        "sed -n 1p file",
        "awk '{print $1}' file",
        "find . -type f | xargs grep TODO",
        "env FOO=1 ls",
        "node --version",
    ] {
        assert!(!concurrent(command), "{command:?} must stay sequential");
    }
}

/// The call never reaches a task: the stub host has none, and the decision it
/// returns is a denial, so even a misclassified command could not run.
fn denying_host() -> Arc<StubToolHost> {
    let host = Arc::new(StubToolHost::default());
    *host.decision.lock().unwrap() = PermissionDecision::Deny;
    host
}

#[tokio::test]
async fn a_backgrounded_write_is_not_a_plan_mode_read() {
    let host = denying_host();
    let mut ctx = stub_ctx(host.clone());
    ctx.mode = Mode::Plan;

    let err = BashTool::default()
        .call(json!({ "command": "ls & touch x" }), &ctx)
        .await
        .unwrap_err();

    assert!(matches!(err, ToolError::Denied(_)), "{err:?}");
    assert!(
        host.drafts.lock().unwrap().is_empty(),
        "denied before any prompt"
    );
}

#[tokio::test]
async fn a_command_after_an_ampersand_reaches_the_permission_check_with_its_risk() {
    for (command, level) in [
        ("ls & rm -rf ~", RiskLevel::Catastrophic),
        ("ls |& rm -rf ~", RiskLevel::Catastrophic),
        ("{ rm -rf ~; }", RiskLevel::Catastrophic),
        ("X=1 rm -rf ~", RiskLevel::Catastrophic),
        ("echo \"$(rm -rf ~)\"", RiskLevel::Catastrophic),
    ] {
        let host = denying_host();
        let ctx = stub_ctx(host.clone());

        let result = BashTool::default()
            .call(json!({ "command": command }), &ctx)
            .await;

        assert!(result.is_err(), "{command:?} must not run");
        let drafts = host.drafts.lock().unwrap();
        assert_eq!(drafts.len(), 1, "{command:?}");
        assert_eq!(drafts[0].risk, Some(level), "{command:?}");
    }
}

/// A real run: the hint rides on the model-facing result of an in-place
/// edit, never on the cell preview, and a plain read gets none.
// Runs real POSIX tools (`sed -i`); the Windows shell worker is the port's C2.
#[cfg(unix)]
#[tokio::test]
async fn an_in_place_edit_gets_the_edit_hint_and_a_plain_read_does_not() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("f.txt"), "a\n").expect("write");
    let host = Arc::new(StubToolHost {
        tasks: Some(pled_harness_exec::TaskManager::new(
            tmp.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        )),
        ..Default::default()
    });
    let mut ctx = stub_ctx(host);
    ctx.cwd = tmp.path().to_path_buf();

    let out = BashTool::default()
        .call(json!({ "command": "sed -i.bak 's/a/b/' f.txt" }), &ctx)
        .await
        .expect("sed runs");
    assert!(
        out.content.ends_with(super::IN_PLACE_HINT),
        "{}",
        out.content
    );
    assert!(!out.preview.contains("Hint"), "{}", out.preview);
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("f.txt")).expect("read"),
        "b\n"
    );

    let out = BashTool::default()
        .call(json!({ "command": "sed -n 1p f.txt" }), &ctx)
        .await
        .expect("sed reads");
    assert!(!out.content.contains("Hint"), "{}", out.content);
}

#[cfg(unix)]
#[tokio::test]
async fn freehand_bash_omits_the_in_place_edit_hint() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("f.txt"), "a\n").expect("write");
    let host = Arc::new(StubToolHost {
        tasks: Some(pled_harness_exec::TaskManager::new(
            tmp.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        )),
        ..Default::default()
    });
    let mut ctx = stub_ctx(host);
    ctx.cwd = tmp.path().to_path_buf();

    let out = BashTool::freehand()
        .call(json!({ "command": "sed -i.bak 's/a/b/' f.txt" }), &ctx)
        .await
        .expect("freehand sed runs");
    assert!(
        !out.content.contains(super::IN_PLACE_HINT),
        "{}",
        out.content
    );
    assert!(!out.content.contains("Prefer `edit`"), "{}", out.content);
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("f.txt")).expect("read"),
        "b\n"
    );
}

fn ctx_with_dedicated_tools(host: Arc<StubToolHost>) -> crate::ToolCtx {
    let mut ctx = stub_ctx(host);
    ctx.tools = crate::builtin::builtin_tools(&pled_harness_types::WebConfig::default());
    ctx
}

/// A refusal cost the model a whole request: a plain `cat FILE` runs as `read`
/// (no prompt, the read recorded), with nothing refused.
#[tokio::test]
async fn a_lone_plain_cat_runs_as_read() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("notes.txt"), "alpha\n").expect("write");
    let host = denying_host();
    let mut ctx = ctx_with_dedicated_tools(host.clone());
    ctx.cwd = tmp.path().to_path_buf();

    let out = BashTool::default()
        .call(json!({ "command": "cat notes.txt" }), &ctx)
        .await
        .expect("runs as read");

    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.starts_with("(ran as `read notes.txt`)\n"),
        "{}",
        out.content
    );
    assert!(out.content.contains("alpha"), "{}", out.content);
    assert!(host.drafts.lock().unwrap().is_empty(), "no prompt");
}

/// A lone search or listing is not refused: it goes on to the permission gate (the
/// stub denies there) and, once it runs, carries a pointer to the tool.
#[tokio::test]
async fn a_lone_search_or_listing_runs_as_written() {
    for command in ["grep -rn TODO src", "find . -name '*.rs'"] {
        let host = denying_host();
        let ctx = ctx_with_dedicated_tools(host.clone());
        let result = BashTool::default()
            .call(json!({ "command": command }), &ctx)
            .await;
        assert!(
            matches!(result, Err(ToolError::Denied(_))),
            "{command:?}: {result:?}"
        );
        assert_eq!(host.drafts.lock().unwrap().len(), 1, "{command:?}");
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("f.txt"), "TODO one\n").expect("write");
    let mut ctx = ctx_with_dedicated_tools(Arc::new(StubToolHost::default()));
    ctx.cwd = tmp.path().to_path_buf();
    // `head` runs in-process: no shell needed for the test.
    let out = BashTool::default()
        .call(json!({ "command": "head -n 1 f.txt" }), &ctx)
        .await
        .expect("head runs");
    assert!(out.content.contains("TODO one"), "{}", out.content);
    assert!(
        out.content.contains("Hint: Use the `read` tool"),
        "{}",
        out.content
    );
    assert!(!out.preview.contains("Hint"), "{}", out.preview);
}

#[tokio::test]
async fn pipes_chains_and_redirects_are_never_refused() {
    for command in [
        "cat a | wc -l",
        "cd src && cat main.rs",
        "cat a > b",
        "grep x f | head",
    ] {
        let host = denying_host();
        let ctx = ctx_with_dedicated_tools(host.clone());

        let result = BashTool::default()
            .call(json!({ "command": command }), &ctx)
            .await;

        // Past the interceptor, the stub host denies at the permission prompt.
        assert!(
            matches!(result, Err(ToolError::Denied(_))) || host.drafts.lock().unwrap().len() == 1,
            "{command:?}: {result:?}"
        );
    }
}
