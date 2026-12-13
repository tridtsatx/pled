use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use super::MAX_GLOB_FILES;
use crate::builtin::edit::EditTool;
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{Tool, ToolCtx, ToolError};

fn setup() -> (tempfile::TempDir, Arc<StubToolHost>, ToolCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    (tmp, host, ctx)
}

fn put(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn get(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[tokio::test]
async fn a_literal_replace_changes_every_match_in_every_named_file() {
    let (tmp, host, ctx) = setup();
    put(tmp.path(), "src/a.rs", "old_name();\nold_name();\n");
    put(tmp.path(), "src/deep/b.rs", "use old_name;\n");
    put(tmp.path(), "src/c.rs", "nothing here\n");
    put(tmp.path(), "notes.md", "old_name in prose\n");
    let out = EditTool
        .call(
            json!({"files": "src/**/*.rs", "old_string": "old_name", "new_string": "new_name"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "src/a.rs"), "new_name();\nnew_name();\n");
    assert_eq!(get(tmp.path(), "src/deep/b.rs"), "use new_name;\n");
    assert_eq!(get(tmp.path(), "notes.md"), "old_name in prose\n");
    assert!(
        out.content
            .starts_with("Replaced 3 match(es) in 2 file(s) matching `src/**/*.rs`:"),
        "{}",
        out.content
    );
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        out.title,
        format!("Edit 2 files (src{sep}a.rs, src{sep}deep{sep}b.rs)")
    );
    assert_eq!(out.diff.map(|d| (d.added, d.removed)), Some((3, 3)));
    let drafts = host.drafts.lock().unwrap();
    assert_eq!(drafts.len(), 1, "one question for the whole replace");
    assert_eq!(
        drafts[0].title,
        format!("Edit 2 files (src{sep}a.rs, src{sep}deep{sep}b.rs)")
    );
    assert!(
        drafts[0]
            .detail
            .starts_with(&format!("src{sep}a.rs +2 -2\n")),
        "{}",
        drafts[0].detail
    );
    // Path rules see every file the replace writes.
    let Some(crate::PermissionSubject::Paths(paths)) = &drafts[0].subject else {
        panic!("no path subject: {:?}", drafts[0].subject);
    };
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(paths[0].ends_with("src/a.rs"), "{paths:?}");
    assert!(paths[1].ends_with("src/deep/b.rs"), "{paths:?}");
}

#[tokio::test]
async fn a_regex_replace_runs_per_line_with_group_references() {
    let (tmp, _host, ctx) = setup();
    put(tmp.path(), "a.txt", "v1 = 1\nv2 = 2\n");
    put(tmp.path(), "b.txt", "v3 = 3\n");
    EditTool
        .call(
            json!({"files": "*.txt", "old_string": r"^v(\d) = ", "new_string": "w$1 := ", "regex": true}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "a.txt"), "w1 := 1\nw2 := 2\n");
    assert_eq!(get(tmp.path(), "b.txt"), "w3 := 3\n");
}

#[tokio::test]
async fn secrets_are_skipped_and_named() {
    let (tmp, _host, ctx) = setup();
    put(tmp.path(), "app.txt", "KEY=old\n");
    put(tmp.path(), "prod.env", "KEY=old\n");
    let out = EditTool
        .call(
            json!({"files": "*", "old_string": "KEY=old", "new_string": "KEY=new"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "app.txt"), "KEY=new\n");
    assert_eq!(get(tmp.path(), "prod.env"), "KEY=old\n");
    assert!(
        out.content.contains(
            "Skipped as credential or secret files (edit one by its path to change it): prod.env"
        ),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn matching_is_exact_across_files() {
    let (tmp, _host, ctx) = setup();
    put(tmp.path(), "a.txt", "    call(a,  b)\n");
    let err = EditTool
        .call(
            json!({"files": "*.txt", "old_string": "call(a, b)", "new_string": "x"}),
            &ctx,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(msg.contains("contains old_string (exactly)"), "{msg}");
    let err = EditTool
        .call(
            json!({"files": "*.nothing", "old_string": "a", "new_string": "b"}),
            &ctx,
        )
        .await
        .unwrap_err();
    assert!(
        format!("{err}").contains("no file matches `*.nothing`"),
        "{err}"
    );
}

#[tokio::test]
async fn a_ledger_refusal_of_one_file_writes_none() {
    let (tmp, host, ctx) = setup();
    put(tmp.path(), "a.txt", "x\n");
    put(tmp.path(), "b.txt", "x\n");
    *host.ledger.reject_with.lock().unwrap() = Some("read it first".to_string());
    let err = EditTool
        .call(
            json!({"files": "*.txt", "old_string": "x", "new_string": "y"}),
            &ctx,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(
        msg.starts_with("No file was written: the ledger refused 2 of the 2 file(s)."),
        "{msg}"
    );
    assert!(msg.contains("a.txt: read it first"), "{msg}");
    assert_eq!(get(tmp.path(), "a.txt"), "x\n");
    assert_eq!(get(tmp.path(), "b.txt"), "x\n");
    let calls = host.ledger.calls();
    assert_eq!(calls[0], "lock 2", "every file is locked together");
    assert!(!calls.iter().any(|c| c.starts_with("write ")), "{calls:?}");
}

#[tokio::test]
async fn more_files_than_the_cap_are_refused_before_anything_is_locked() {
    let (tmp, host, ctx) = setup();
    for i in 0..=MAX_GLOB_FILES {
        put(tmp.path(), &format!("f{i}.txt"), "x\n");
    }
    let err = EditTool
        .call(
            json!({"files": "*.txt", "old_string": "x", "new_string": "y"}),
            &ctx,
        )
        .await
        .unwrap_err();
    assert!(
        format!("{err}").contains(&format!("more than {MAX_GLOB_FILES} files")),
        "{err}"
    );
    assert!(host.ledger.calls().is_empty());
    assert_eq!(get(tmp.path(), "f0.txt"), "x\n");
}
