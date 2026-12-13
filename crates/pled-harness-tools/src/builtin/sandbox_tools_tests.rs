//! The built-in file tools under a sandbox policy: what each refuses, what it
//! still does, and that a refused path never reaches a prompt.

use serde_json::{Value, json};

use crate::sandbox_fixture::Fixture;
use crate::{Tool, ToolCtx, ToolError, ToolOutput};

use super::bash::BashTool;
use super::batch::BatchTool;
use super::edit::EditTool;
use super::glob::GlobTool;
use super::grep::GrepTool;
use super::ls::LsTool;
#[cfg(unix)]
use super::multi_edit::MultiEditTool;
use super::read::ReadTool;
use super::schedule::MonitorTool;
use super::symbols::SymbolsTool;
use super::utils::UtilTool;
use super::write::WriteTool;

async fn run(tool: &dyn Tool, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    tool.call(input, ctx).await
}

fn refusal(result: Result<ToolOutput, ToolError>) -> String {
    match result {
        Err(ToolError::Denied(text)) => text,
        Err(other) => panic!("expected a sandbox denial, got {other}"),
        Ok(out) => panic!("expected a sandbox denial, got output: {}", out.content),
    }
}

#[tokio::test]
async fn read_refuses_a_secret_without_asking_and_names_the_rule() {
    let fx = Fixture::new();
    let (ctx, host) = fx.ctx("default");
    let secret = fx.home.join(".ssh/id_rsa");
    let text = refusal(run(&ReadTool, &ctx, json!({"path": secret})).await);
    assert!(
        text.contains("protected as a secret") && text.contains("sandbox.deny_read"),
        "{text}"
    );
    assert!(
        host.drafts.lock().unwrap().is_empty(),
        "no secret-read prompt"
    );
}

#[tokio::test]
async fn read_follows_the_modes_visibility() {
    let fx = Fixture::new();
    let outside = fx.outside.join("data.txt");
    let (ctx, _) = fx.ctx("default");
    let out = run(&ReadTool, &ctx, json!({"path": outside}))
        .await
        .unwrap();
    assert!(out.content.contains("needle outside"));
    let (strict, _) = fx.ctx("strict");
    let text = refusal(run(&ReadTool, &strict, json!({"path": outside})).await);
    assert!(text.contains("sandbox.allow_read"), "{text}");
    assert!(
        run(&ReadTool, &strict, json!({"path": "pub.txt"}))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn intercepted_cat_and_mixed_batch_confirm_only_delivered_rows() {
    let fx = Fixture::new();
    let (mut ctx, host) = fx.ctx("strict");
    ctx.tools = ctx.tools.with(std::sync::Arc::new(ReadTool));
    let bash = BashTool::default();
    refusal(run(&bash, &ctx, json!({"command":"cat private/x.txt"})).await);
    let mut cat = run(&bash, &ctx, json!({"command":"cat pub.txt"}))
        .await
        .unwrap();
    // The prefix alone fills the head; only part of the row fits in the tail.
    let text = cat.reads.cap_chars(&cat.content, 34);
    assert!(text.ends_with("eedle public") && !text.contains("needle public"));
    assert!(cat.reads.confirm(&ctx).is_empty());

    let batch = run(
        &BatchTool::default(),
        &ctx,
        json!({"ops":[
            {"tool":"read","path":"private/x.txt"},
            {"tool":"read","path":"pub.txt"}
        ]}),
    )
    .await
    .unwrap();
    assert!(!batch.is_error);
    assert!(batch.content.contains("needle public"));
    assert!(!batch.content.contains("needle private"));
    assert_eq!(host.ledger.calls(), ["lock 1", "lock 1"]);
    assert_eq!(batch.reads.confirm(&ctx), ["pub.txt"]);
    assert_eq!(
        host.ledger.calls(),
        ["lock 1", "lock 1", "read pub.txt 0..1"]
    );
}

#[tokio::test]
async fn read_in_off_mode_reaches_the_secret_through_its_usual_prompt() {
    let fx = Fixture::new();
    let (ctx, host) = fx.ctx("off");
    let out = run(
        &ReadTool,
        &ctx,
        json!({"path": fx.home.join(".ssh/id_rsa")}),
    )
    .await
    .unwrap();
    assert!(out.content.contains("KEY"));
    assert_eq!(
        host.drafts.lock().unwrap().len(),
        1,
        "the secret prompt is untouched"
    );
}

#[tokio::test]
async fn write_inside_the_project_works_and_outside_or_protected_is_refused() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    run(
        &WriteTool,
        &ctx,
        json!({"path": "src/new.rs", "content": "fn x() {}\n"}),
    )
    .await
    .unwrap();
    assert!(fx.proj.join("src/new.rs").exists());

    let text = refusal(
        run(
            &WriteTool,
            &ctx,
            json!({"path": fx.outside.join("x.txt"), "content": "x"}),
        )
        .await,
    );
    assert!(text.contains("sandbox.allow_write"), "{text}");
    assert!(!fx.outside.join("x.txt").exists());

    let text = refusal(
        run(
            &WriteTool,
            &ctx,
            json!({"path": ".git/config", "content": "[core]\nfsmonitor=x\n"}),
        )
        .await,
    );
    assert!(text.contains("read-only"), "{text}");
    assert_eq!(
        std::fs::read_to_string(fx.proj.join(".git/config")).unwrap(),
        "[core]\n"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn edit_and_multi_edit_judge_the_target_of_a_symlink() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    std::os::unix::fs::symlink(fx.outside.join("data.txt"), fx.proj.join("link.txt")).unwrap();
    let edit = json!({"path": "link.txt", "old_string": "needle", "new_string": "hay"});
    let text = refusal(run(&EditTool, &ctx, edit).await);
    assert!(text.contains("sandbox.allow_write"), "{text}");
    let multi =
        json!({"path": "link.txt", "edits": [{"old_string": "needle", "new_string": "hay"}]});
    refusal(run(&MultiEditTool, &ctx, multi).await);
    assert_eq!(
        std::fs::read_to_string(fx.outside.join("data.txt")).unwrap(),
        "needle outside"
    );
    // An ordinary project file still edits.
    let ok = json!({"path": "pub.txt", "old_string": "needle", "new_string": "hay"});
    run(&EditTool, &ctx, ok).await.unwrap();
}

#[tokio::test]
async fn edit_files_skips_the_files_the_sandbox_hides() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let input = json!({"files": "*.txt", "old_string": "needle", "new_string": "hay"});
    run(&EditTool, &ctx, input).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(fx.proj.join("pub.txt")).unwrap(),
        "hay public"
    );
    assert_eq!(
        std::fs::read_to_string(fx.proj.join("private/x.txt")).unwrap(),
        "needle private"
    );
}

#[tokio::test]
async fn walkers_skip_the_denied_subtree_but_list_its_siblings() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let grep = run(&GrepTool::default(), &ctx, json!({"pattern": "needle"}))
        .await
        .unwrap();
    assert!(
        grep.content.contains("pub.txt") && !grep.content.contains("private"),
        "{}",
        grep.content
    );
    let glob = run(&GlobTool::default(), &ctx, json!({"pattern": "*.txt"}))
        .await
        .unwrap();
    assert!(
        glob.content.contains("pub.txt") && !glob.content.contains("x.txt"),
        "{}",
        glob.content
    );
    let ls = run(&LsTool::default(), &ctx, json!({})).await.unwrap();
    assert!(
        ls.content.contains("pub.txt") && !ls.content.contains("private"),
        "{}",
        ls.content
    );
    let (open, _) = fx.ctx("off");
    let all = run(&GrepTool::default(), &open, json!({"pattern": "needle"}))
        .await
        .unwrap();
    assert!(all.content.contains("private"), "off mode filters nothing");
}

#[tokio::test]
async fn a_walk_rooted_at_a_denied_directory_is_refused() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    for (tool, input) in [
        (
            Box::new(GrepTool::default()) as Box<dyn Tool>,
            json!({"pattern": "n", "path": "private"}),
        ),
        (
            Box::new(GlobTool::default()),
            json!({"pattern": "*", "path": "private"}),
        ),
        (Box::new(LsTool::default()), json!({"path": "private"})),
        (Box::new(SymbolsTool::default()), json!({"path": "private"})),
    ] {
        let text = refusal(run(tool.as_ref(), &ctx, input).await);
        assert!(text.contains("private"), "{text}");
    }
}

#[tokio::test]
async fn symbols_scans_the_project_but_not_the_denied_subtree() {
    let fx = Fixture::new();
    std::fs::write(fx.proj.join("private/hidden.rs"), "pub fn hidden_fn() {}\n").unwrap();
    let (ctx, _) = fx.ctx("default");
    let out = run(&SymbolsTool::default(), &ctx, json!({"path": "."}))
        .await
        .unwrap();
    assert!(
        out.content.contains("open") && !out.content.contains("hidden_fn"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn util_refuses_a_secret_operand_and_bash_fast_path_defers_it() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let cmd = format!("wc -c '{}'", fx.home.join(".ssh/id_rsa").display());
    refusal(run(&UtilTool, &ctx, json!({"cmd": cmd})).await);
    assert!(
        super::utils::try_in_process_checked(&cmd, &ctx)
            .await
            .is_none()
    );
    assert!(
        super::utils::try_in_process_checked("wc -c pub.txt", &ctx)
            .await
            .is_some(),
        "an allowed pipeline still runs in-process"
    );
}

#[tokio::test]
async fn sandboxed_pipeline_falls_back_only_for_a_cut_intermediate_stream() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("strict");
    std::fs::File::create(fx.proj.join("data"))
        .unwrap()
        .set_len(4_194_305)
        .unwrap();
    let cmd = "head -c 4194305 data | wc -c";
    assert!(
        super::utils::try_in_process_checked(cmd, &ctx)
            .await
            .is_none()
    );
    let out = run(&UtilTool, &ctx, json!({"cmd":cmd})).await.unwrap();
    assert!(out.is_error && out.content.contains("incomplete"));
    let last = super::utils::try_in_process_checked("head -c 4194305 data", &ctx)
        .await
        .unwrap();
    assert_eq!(last.code, 0);
    assert!(last.stderr.contains("truncated"));
}

#[tokio::test]
async fn a_directory_walk_over_a_hidden_subtree_is_not_run_in_process() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    for cmd in [
        "tree",
        "du -a .",
        "tree private",
        "du private",
        "grep -rn needle",
        "grep --recursive needle .",
        "find . -type f",
        "ls -R",
    ] {
        refusal(run(&UtilTool, &ctx, json!({"cmd": cmd})).await);
        assert!(
            super::utils::try_in_process_checked(cmd, &ctx)
                .await
                .is_none(),
            "{cmd}: left to the confined shell"
        );
    }
    assert!(
        super::utils::try_in_process_checked("du -a src", &ctx)
            .await
            .is_some(),
        "a walk that cannot reach it still runs in-process"
    );
}

#[tokio::test]
async fn utility_options_do_not_hide_file_operands_from_the_sandbox() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("strict");
    for cmd in [
        "grep --regexp=needle private/x.txt",
        "grep -ineneedle private/x.txt",
        "sed -nep private/x.txt",
        "find src -newer private/x.txt",
    ] {
        refusal(run(&UtilTool, &ctx, json!({"cmd":cmd})).await);
    }
    let out = run(&UtilTool, &ctx, json!({"cmd":"cat pub.txt | grep needle"}))
        .await
        .unwrap();
    assert!(out.content.contains("needle public"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_recursive_utility_cannot_follow_a_link_to_a_hidden_path() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("strict");
    std::os::unix::fs::symlink("../private/x.txt", fx.proj.join("src/link")).unwrap();
    let out = run(&UtilTool, &ctx, json!({"cmd":"grep -rE 'pub|needle' src"}))
        .await
        .unwrap();
    assert!(out.content.contains("pub fn open"));
    assert!(!out.content.contains("needle private"));
    refusal(run(&UtilTool, &ctx, json!({"cmd":"find src -L -type f"})).await);
}

#[tokio::test]
async fn a_monitor_cannot_watch_a_secret_file() {
    let fx = Fixture::new();
    let (ctx, _) = fx.ctx("default");
    let input = json!({
        "action": "watch", "condition": "file_matches",
        "path": fx.home.join(".ssh/id_rsa"), "pattern": "KEY"
    });
    refusal(run(&MonitorTool::default(), &ctx, input).await);
}
