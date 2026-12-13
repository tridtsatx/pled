use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::test_support::{StubToolHost, stub_ctx};

fn ctx_in(dir: &tempfile::TempDir) -> ToolCtx {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.cwd = dir.path().to_path_buf();
    ctx
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.rs"), "x\ny\n").expect("write");
    std::fs::write(dir.path().join("b.rs"), "z\n").expect("write");
    std::fs::write(
        dir.path().join("data.json"),
        "{\"items\":[{\"n\":\"b\"},{\"n\":\"a\"}]}",
    )
    .expect("write");
    dir
}

#[tokio::test]
async fn a_pipeline_with_a_glob_runs_in_process() {
    let dir = fixture();
    let out = UtilTool
        .call(
            json!({"cmd": "wc -l *.rs | sort -n", "intent": "count"}),
            &ctx_in(&dir),
        )
        .await
        .expect("util");
    assert_eq!(out.content, "1 b.rs\n2 a.rs\n3 total\n");
    assert!(!out.is_error);
    assert!(out.title.starts_with("Util wc -l"), "{}", out.title);
}

#[tokio::test]
async fn jq_and_sort_compose() {
    let dir = fixture();
    let out = UtilTool
        .call(
            json!({"cmd": "jq -r '.items[].n' data.json | sort", "intent": "names"}),
            &ctx_in(&dir),
        )
        .await
        .expect("util");
    assert_eq!(out.content, "a\nb\n");
}

#[tokio::test]
async fn failures_are_marked_and_show_stderr_and_exit_code() {
    let dir = fixture();
    let out = UtilTool
        .call(
            json!({"cmd": "wc -l nope.txt", "intent": "x"}),
            &ctx_in(&dir),
        )
        .await
        .expect("util");
    assert!(out.is_error);
    assert!(out.content.contains("No such file"), "{}", out.content);
    assert!(out.content.ends_with("[exit code 1]"), "{}", out.content);
}

#[tokio::test]
async fn diff_differences_are_not_an_error() {
    let dir = fixture();
    let out = UtilTool
        .call(
            json!({"cmd": "diff -u a.rs b.rs", "intent": "x"}),
            &ctx_in(&dir),
        )
        .await
        .expect("util");
    assert!(!out.is_error);
    assert!(out.content.contains("--- a.rs"), "{}", out.content);
}

#[tokio::test]
async fn unsupported_syntax_and_utilities_are_refused() {
    let dir = fixture();
    for cmd in [
        "wc a.rs > out",
        "not-a-utility",
        "rm a.rs",
        "cat a.rs | tee out.txt",
        "ls | xargs rm",
        "env",
        "printenv HOME",
        "sleep 5",
        "wc $HOME",
        "wc a.rs; wc b.rs",
        "",
        "wc *.zzz",
    ] {
        let err = UtilTool
            .call(json!({"cmd": cmd, "intent": "x"}), &ctx_in(&dir))
            .await
            .expect_err(cmd);
        assert!(matches!(err, ToolError::InvalidInput(_)), "{cmd}: {err}");
    }
}

#[tokio::test]
async fn the_tool_leaves_the_output_cap_to_the_turn_loop() {
    // One enforcement point for every tool (`turn::tools::call`): the tool itself
    // returns what it produced, even past `output_cap_chars`.
    let dir = tempfile::tempdir().expect("tempdir");
    let big: String = (0..5000).map(|i| format!("line {i}\n")).collect();
    std::fs::write(dir.path().join("big.txt"), &big).expect("write");
    let mut ctx = ctx_in(&dir);
    ctx.output_cap_chars = 500;
    let out = UtilTool
        .call(json!({"cmd": "tac big.txt", "intent": "x"}), &ctx)
        .await
        .expect("util");
    assert!(out.content.chars().count() > 500, "{}", out.content.len());
    assert!(!out.content.contains("truncated"));
}

#[test]
fn the_tool_is_read_only_and_advertises_its_utilities() {
    assert_eq!(UtilTool.kind(), ToolKind::ReadOnly);
    let description = UtilTool.description();
    for name in [
        "wc",
        "sort",
        "jq",
        "sed",
        "diff",
        "tree",
        "sha256sum",
        "grep",
        "find",
        "ls",
        "cat",
    ] {
        assert!(description.contains(name), "{name}");
    }
    assert!(description.contains("Prefer this"));
    assert_eq!(UtilTool.schema()["required"][0], "cmd");
}

#[test]
fn outside_workspace_paths_are_detected() {
    let dir = fixture();
    let stages = pipeline::parse("wc -l a.rs /etc/hostname", dir.path(), false).expect("parse");
    assert_eq!(outside_paths(&stages, dir.path()), vec!["/etc/hostname"]);
    let stages = pipeline::parse("sed -n '/x/p' a.rs", dir.path(), false).expect("parse");
    assert!(outside_paths(&stages, dir.path()).is_empty());
}

#[tokio::test]
async fn bash_fast_path_only_takes_clean_pipelines() {
    let dir = fixture();
    let took = try_in_process("wc -l a.rs | sort -n", dir.path()).await;
    let out = took.expect("pure pipeline runs in-process");
    assert_eq!(out.stdout, b"2 a.rs\n");

    assert!(
        try_in_process("wc -l *.rs", dir.path()).await.is_none(),
        "globs go to the shell"
    );
    assert!(try_in_process("wc -l a.rs > o", dir.path()).await.is_none());
    assert!(try_in_process("cargo test", dir.path()).await.is_none());
    // Only the text filters: file-changing and listing utilities stay with the real shell.
    for cmd in [
        "rm a.rs",
        "cat a.rs",
        "ls",
        "grep x a.rs",
        "echo hi",
        "sleep 0",
    ] {
        assert!(try_in_process(cmd, dir.path()).await.is_none(), "{cmd}");
    }
    assert!(dir.path().join("a.rs").exists());
    assert!(
        try_in_process("wc -l missing", dir.path()).await.is_none(),
        "failures re-run for real"
    );
    assert!(
        try_in_process("sort -z a.rs", dir.path()).await.is_none(),
        "unsupported flags fall back"
    );
    assert!(
        try_in_process("sort", dir.path()).await.is_none(),
        "no input falls back"
    );

    let diff = try_in_process("diff a.rs b.rs", dir.path())
        .await
        .expect("diff");
    assert_eq!(diff.code, 1);
    let (content, preview) = render_for_bash(&diff);
    assert!(content.ends_with("[exit code 1]"), "{content}");
    assert!(!preview.is_empty());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn bash_pipeline_matches_normal_execution_across_the_output_limit() {
    use crate::builtin::bash::{BashInput, BashTool, run_authorized};

    let dir = fixture();
    let mut ctx = stub_ctx(Arc::new(StubToolHost {
        tasks: Some(pled_harness_exec::TaskManager::new(
            dir.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        )),
        ..Default::default()
    }));
    ctx.cwd = dir.path().to_path_buf();
    let bash = BashTool::default();
    for size in [5_000_000, 4_194_304, 4_194_305] {
        // Repeated complete lines keep `uniq -c` small even at the byte boundary.
        let mut data = vec![b'x'; size];
        for line in data.chunks_mut(1024) {
            *line.last_mut().unwrap() = b'\n';
        }
        std::fs::write(dir.path().join("data"), data).unwrap();
        for command in [
            format!("head -c {size} data | wc -c"),
            format!("head -c {size} data | sha256sum"),
            format!("head -c {size} data | md5sum"),
            "sort data | uniq -c".to_owned(),
        ] {
            let input = json!({ "command": command });
            let args: BashInput = serde_json::from_value(input.clone()).unwrap();
            let normal = run_authorized(args, &ctx, None).await.unwrap();
            assert!(!normal.is_error, "{command}: {}", normal.content);
            let actual = bash.call(input, &ctx).await.unwrap();
            assert_eq!(actual.content, normal.content, "{command}, {size} bytes");
            assert_eq!(actual.output_task.is_some(), size > 4_194_304, "{command}");
        }
    }
}

#[tokio::test]
async fn util_reports_incomplete_input_instead_of_a_count() {
    let dir = fixture();
    std::fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    let out = UtilTool
        .call(
            json!({"cmd": "head -c 5000000 data | wc -c"}),
            &ctx_in(&dir),
        )
        .await
        .unwrap();
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("head"));
    assert!(out.content.contains("pipeline"));
    assert!(!out.content.starts_with("4194304\n"));
}

#[tokio::test]
async fn final_output_keeps_its_cap_marker_and_exit_code() {
    let dir = fixture();
    std::fs::write(dir.path().join("data"), vec![b'x'; 5_000_000]).unwrap();
    for size in [4_194_304, 4_194_305, 5_000_000] {
        let cmd = format!("head -c 1 data | head -q -c {} - data", size - 1);
        let out = try_in_process(&cmd, dir.path()).await.unwrap();
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout.len(), 4_194_304);
        assert_eq!(out.stderr.contains("truncated"), size > 4_194_304);
    }
    for (command, code) in [
        ("head -c 3145729 data | base64 -w 0", 0),
        ("head -c 1 data | diff - data", 1),
    ] {
        let out = try_in_process(command, dir.path()).await.unwrap();
        assert_eq!(out.stdout.len(), 4_194_304);
        let (text, _) = render_for_bash(&out);
        assert!(text.contains("output truncated at 4194304 bytes"));
        assert!(text.ends_with(&format!("[exit code {code}]")));
    }
}

#[tokio::test]
async fn relative_paths_resolve_from_the_session_directory() {
    let dir = fixture();
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
    std::fs::write(dir.path().join("sub/c.txt"), "1\n2\n3\n").expect("write");
    let out = UtilTool
        .call(json!({"cmd": "wc -l a.rs sub/c.txt ./b.rs"}), &ctx_in(&dir))
        .await
        .expect("util");
    assert_eq!(out.content, "2 a.rs\n3 sub/c.txt\n1 ./b.rs\n6 total\n");

    let out = UtilTool
        .call(json!({"cmd": "wc -l missing.txt"}), &ctx_in(&dir))
        .await
        .expect("util");
    assert!(out.is_error);
    let hint = format!(
        "[relative paths resolve from the session directory {}]",
        dir.path().display()
    );
    assert!(out.content.contains(&hint), "{}", out.content);
}
