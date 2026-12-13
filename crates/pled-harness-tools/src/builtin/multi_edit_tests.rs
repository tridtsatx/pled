use std::sync::Arc;

use super::*;
use crate::builtin::landing::write_pause;
use crate::hashline::line_hash;
use crate::test_support::{StubToolHost, stub_ctx};

fn ctx_in(dir: &Path) -> ToolCtx {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.cwd = dir.to_path_buf();
    ctx
}

fn anchor(content: &str, line: usize) -> String {
    let t = content.lines().nth(line - 1).unwrap_or("");
    format!("{line}#{}", line_hash(t))
}

#[tokio::test]
async fn edits_several_files_atomically() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let a = "a1\na2\n";
    let b = "b1\nb2\nb3\n";
    tokio::fs::write(tmp.path().join("a.txt"), a).await.unwrap();
    tokio::fs::write(tmp.path().join("b.txt"), b).await.unwrap();

    let out = MultiEditTool
        .call(
            json!({"files": [
                {"path": "a.txt", "ops": [{"op": "replace", "start": anchor(a, 1), "lines": ["A1"]}]},
                {"path": "b.txt", "ops": [{"op": "delete", "start": anchor(b, 2), "end": anchor(b, 3)}]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.starts_with("Multi-edited 2 file(s):"));
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("a.txt"))
            .await
            .unwrap(),
        "A1\na2\n"
    );
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("b.txt"))
            .await
            .unwrap(),
        "b1\n"
    );
    assert_eq!(out.diff.map(|d| (d.added, d.removed)), Some((1, 3)));
}

#[tokio::test]
async fn one_stale_anchor_writes_nothing_and_reports_every_file() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let a = "a1\na2\n";
    let b = "b1\nb2\n";
    tokio::fs::write(tmp.path().join("a.txt"), a).await.unwrap();
    tokio::fs::write(tmp.path().join("b.txt"), "b1\nCHANGED\n")
        .await
        .unwrap();
    tokio::fs::write(tmp.path().join("c.txt"), "c1\nc2\n")
        .await
        .unwrap();

    let err = MultiEditTool
        .call(
            json!({"files": [
                {"path": "a.txt", "ops": [{"op": "replace", "start": anchor(a, 1), "lines": ["A1"]}]},
                {"path": "b.txt", "ops": [{"op": "delete", "start": anchor(b, 2)}]},
                {"path": "c.txt", "ops": [{"op": "delete", "start": "1#zz"}]}
            ]}),
            &ctx,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(msg.contains("b.txt:") && msg.contains("c.txt:"), "{msg}");
    assert!(msg.contains("No file was written"));
    assert!(msg.contains(&format!("2#{}| CHANGED", line_hash("CHANGED"))));
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("a.txt"))
            .await
            .unwrap(),
        a
    );
}

#[tokio::test]
async fn duplicate_paths_and_mixed_forms_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    tokio::fs::write(tmp.path().join("a.txt"), "x\n")
        .await
        .unwrap();
    let op = json!({"op": "insert_after", "at": "EOF", "lines": ["y"]});
    let dup = MultiEditTool
        .call(
            json!({"files": [
                {"path": "a.txt", "ops": [op.clone()]},
                {"path": "a.txt", "ops": [op.clone()]}
            ]}),
            &ctx,
        )
        .await;
    assert!(matches!(dup, Err(ToolError::InvalidInput(_))));
    let mixed = MultiEditTool
        .call(
            json!({"files": [{"path": "a.txt", "ops": [op]}], "path": "a.txt",
                   "edits": [{"old_string": "x", "new_string": "z"}]}),
            &ctx,
        )
        .await;
    assert!(matches!(mixed, Err(ToolError::InvalidInput(_))));
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("a.txt"))
            .await
            .unwrap(),
        "x\n"
    );
}

#[tokio::test]
async fn legacy_path_edits_form_still_works() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    tokio::fs::write(tmp.path().join("m.txt"), "aaa\nbbb\n")
        .await
        .unwrap();
    let out = MultiEditTool
        .call(
            json!({"path": "m.txt", "edits": [
                {"old_string": "aaa", "new_string": "AAA"},
                {"old_string": "bbb", "new_string": "BBB"}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.contains("Edit #2: 1 replacement(s)"));
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("m.txt"))
            .await
            .unwrap(),
        "AAA\nBBB\n"
    );
}

/// The turn is interrupted after the first of two files was written: the batch
/// still lands whole, the ledger records both files, no temp file is left, and
/// the agent is told at its next step what the "cancelled" call really did.
#[tokio::test]
async fn an_interrupted_batch_finishes_its_writes_and_reports_them() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    tokio::fs::write(tmp.path().join("a.txt"), "a1\n")
        .await
        .unwrap();
    tokio::fs::write(tmp.path().join("b.txt"), "b1\n")
        .await
        .unwrap();
    let pause = write_pause::arm(&tmp.path().join("b.txt"));
    let call = tokio::spawn(async move {
        MultiEditTool
            .call(
                json!({"files": [
                    {"path": "a.txt", "ops": [{"op": "replace", "start": anchor("a1\n", 1), "lines": ["A1"]}]},
                    {"path": "b.txt", "ops": [{"op": "replace", "start": anchor("b1\n", 1), "lines": ["B1"]}]}
                ]}),
                &ctx,
            )
            .await
    });
    pause.0.notified().await;
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("a.txt"))
            .await
            .unwrap(),
        "A1\n",
        "the first file is written when the interrupt comes"
    );
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    pause.1.notify_one();

    let landed = write_pause::wait_for_landed(&host).await;
    assert!(
        landed.starts_with("`multi_edit` was interrupted after it had started writing; the write ran to the end: Multi-edited 2 file(s)"),
        "{landed}"
    );
    assert_eq!(
        tokio::fs::read_to_string(tmp.path().join("b.txt"))
            .await
            .unwrap(),
        "B1\n"
    );
    let calls = host.ledger.calls();
    assert_eq!(
        calls[calls.len() - 2..].to_vec(),
        vec!["write a.txt", "write b.txt"]
    );
    write_pause::assert_no_temp_files(tmp.path());
}

/// A write that fails mid-batch puts back the files already written: the
/// batch is all or nothing on disk, not only in its checks.
#[cfg(unix)]
#[tokio::test]
async fn a_failed_write_restores_the_files_already_written() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    let locked = tmp.path().join("ro");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(tmp.path().join("a.txt"), "a1\n").unwrap();
    std::fs::write(locked.join("b.txt"), "b1\n").unwrap();
    // Readable, but no temp file can be created beside b.txt.
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = MultiEditTool
        .call(
            json!({"files": [
                {"path": "a.txt", "ops": [{"op": "replace", "start": anchor("a1\n", 1), "lines": ["A1"]}]},
                {"path": "ro/b.txt", "ops": [{"op": "replace", "start": anchor("b1\n", 1), "lines": ["B1"]}]}
            ]}),
            &ctx,
        )
        .await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    let err = result.unwrap_err();
    assert!(
        format!("{err}").contains("the 1 file(s) already written were restored"),
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("a.txt")).unwrap(),
        "a1\n"
    );
    assert_eq!(
        std::fs::read_to_string(locked.join("b.txt")).unwrap(),
        "b1\n"
    );
    assert!(
        !host.ledger.calls().iter().any(|c| c.starts_with("write ")),
        "nothing changed, so the ledger records no write"
    );
}

#[tokio::test]
async fn more_files_than_the_cap_are_refused_up_front() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let files: Vec<_> = (0..=MAX_FILES)
        .map(|i| json!({"path": format!("f{i}.txt"), "ops": [{"op": "delete", "start": anchor("x\n", 1)}]}))
        .collect();
    let err = MultiEditTool
        .call(json!({ "files": files }), &ctx)
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(
        msg.contains(&format!("at most {MAX_FILES} files per call")),
        "{msg}"
    );
}

#[test]
fn schema_has_files_and_legacy_fields() {
    let s = MultiEditTool.schema();
    assert!(s["properties"]["files"]["items"]["properties"]["ops"].is_object());
    assert!(s["properties"]["edits"].is_object());
    assert!(s.get("required").is_none());
}
