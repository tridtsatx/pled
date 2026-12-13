use std::sync::Arc;

use super::*;
use crate::builtin::landing::write_pause;
use crate::builtin::read::ReadTool;
use crate::hashline::line_hash;
use crate::test_support::{StubToolHost, stub_ctx};

fn ctx_in(dir: &Path) -> ToolCtx {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.cwd = dir.to_path_buf();
    ctx
}

fn anchor(text: &str, line: usize, content: &str) -> String {
    let t = content.lines().nth(line - 1).unwrap_or(text);
    format!("{line}#{}", line_hash(t))
}

#[tokio::test]
async fn hashline_replace_insert_delete_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let src = "alpha\nbeta\ngamma\ndelta\n";
    tokio::fs::write(tmp.path().join("f.txt"), src)
        .await
        .unwrap();

    let out = EditTool
        .call(
            json!({"path": "f.txt", "ops": [
                {"op": "replace", "start": anchor("", 2, src), "lines": ["BETA", "BETA2"]},
                {"op": "delete", "start": anchor("", 3, src)},
                {"op": "insert_after", "at": "EOF", "lines": ["omega"]},
                {"op": "insert_before", "at": "bof", "lines": ["first"]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    let now = tokio::fs::read_to_string(tmp.path().join("f.txt"))
        .await
        .unwrap();
    assert_eq!(now, "first\nalpha\nBETA\nBETA2\ndelta\nomega\n");
    assert!(out.content.starts_with("Edited f.txt: 4 op(s) applied"));
    // fresh anchors for the changed lines are included
    assert!(
        out.content
            .contains(&format!("3#{}| BETA", line_hash("BETA")))
    );
    assert!(!tmp.path().join("f.txt.pled-tmp").exists());
    assert_eq!(out.diff.map(|d| (d.added, d.removed)), Some((4, 2)));
}

#[tokio::test]
async fn read_output_anchors_feed_edit_directly() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    tokio::fs::write(tmp.path().join("g.rs"), "fn a() {}\nfn b() {}\n")
        .await
        .unwrap();
    let read = ReadTool.call(json!({"path": "g.rs"}), &ctx).await.unwrap();
    let second = read.content.lines().nth(1).unwrap();
    assert_eq!(second, format!("2#{}| fn b() {{}}", line_hash("fn b() {}")));
    // the whole display row is accepted as an anchor
    EditTool
        .call(
            json!({"path": "g.rs", "ops": [
                {"op": "replace", "start": second, "lines": ["fn c() {}"]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    let now = tokio::fs::read_to_string(tmp.path().join("g.rs"))
        .await
        .unwrap();
    assert_eq!(now, "fn a() {}\nfn c() {}\n");
}

#[tokio::test]
async fn stale_anchor_rejects_and_returns_fresh_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let before = "one\ntwo\nthree\n";
    let path = tmp.path().join("s.txt");
    tokio::fs::write(&path, "one\nTWO!\nthree\n").await.unwrap();

    let err = EditTool
        .call(
            json!({"path": "s.txt", "ops": [
                {"op": "replace", "start": anchor("", 1, before), "lines": ["ONE"]},
                {"op": "delete", "start": anchor("", 2, before)}
            ]}),
            &ctx,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(msg.contains("nothing written"), "{msg}");
    assert!(
        msg.contains(&format!("2#{}| TWO!", line_hash("TWO!"))),
        "{msg}"
    );
    // nothing was applied, not even the valid first op
    assert_eq!(
        tokio::fs::read_to_string(&path).await.unwrap(),
        "one\nTWO!\nthree\n"
    );
}

#[tokio::test]
async fn drift_is_relocated_and_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let before = "a\nb\nc\n";
    tokio::fs::write(tmp.path().join("d.txt"), "x\ny\na\nb\nc\n")
        .await
        .unwrap();
    let out = EditTool
        .call(
            json!({"path": "d.txt", "ops": [
                {"op": "replace", "start": anchor("", 2, before), "lines": ["B"]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(
        out.content.contains("had moved; matched by hash at line 4"),
        "{}",
        out.content
    );
    let now = tokio::fs::read_to_string(tmp.path().join("d.txt"))
        .await
        .unwrap();
    assert_eq!(now, "x\ny\na\nB\nc\n");
}

#[tokio::test]
async fn crlf_and_missing_final_newline_survive() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let src = "one\r\ntwo\r\nthree";
    tokio::fs::write(tmp.path().join("w.txt"), src)
        .await
        .unwrap();
    EditTool
        .call(
            json!({"path": "w.txt", "ops": [
                {"op": "replace", "start": anchor("", 3, src), "lines": ["THREE"]},
                {"op": "insert_after", "at": anchor("", 1, src), "lines": ["one-b"]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    let now = tokio::fs::read(tmp.path().join("w.txt")).await.unwrap();
    assert_eq!(now, b"one\r\none-b\r\ntwo\r\nTHREE");
}

#[cfg(unix)]
#[tokio::test]
async fn file_mode_is_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    let path = tmp.path().join("run.sh");
    tokio::fs::write(&path, "echo hi\n").await.unwrap();
    tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .await
        .unwrap();
    EditTool
        .call(
            json!({"path": "run.sh", "ops": [
                {"op": "replace", "start": anchor("", 1, "echo hi\n"), "lines": ["echo bye"]}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    let mode = tokio::fs::metadata(&path)
        .await
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[tokio::test]
async fn legacy_form_still_works_and_forms_cannot_mix() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    tokio::fs::write(tmp.path().join("l.txt"), "hello\n")
        .await
        .unwrap();
    let out = EditTool
        .call(
            json!({"path": "l.txt", "old_string": "hello", "new_string": "bye"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(out.content, "Edited l.txt: 1 replacement(s)");

    let both = EditTool
        .call(
            json!({"path": "l.txt", "old_string": "bye", "new_string": "x",
                   "ops": [{"op": "delete", "start": "1#00"}]}),
            &ctx,
        )
        .await;
    assert!(matches!(both, Err(ToolError::InvalidInput(_))));
    let neither = EditTool.call(json!({"path": "l.txt"}), &ctx).await;
    assert!(matches!(neither, Err(ToolError::InvalidInput(_))));
}

#[tokio::test]
async fn hashline_edit_ignores_only_empty_replacement_options() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    // KS #318 and #321: the first operation survived in the preview; the
    // trailing replacement options were cut off, so reconstruct those defaults.
    let old = "            x[m*stride+J]=a; x[m*stride+J+1]=(m*a-ar)*.5;";
    let new = "            x[m*stride+J]=a; x[m*stride+J+1]=(double(m)*a-ar)*.5;";
    let prefix = "\n".repeat(240);
    put(tmp.path(), "solution.cpp", &format!("{prefix}{old}\n"));
    EditTool
        .call(
            json!({"path":"solution.cpp","ops":[
                {"op":"replace","start":"241#mk","end":"241#mk","at":"","lines":[new]}
            ],"old_string":"","new_string":"","replace_all":false,"regex":false,
               "occurrence":0,"files":""}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "solution.cpp"), format!("{prefix}{new}\n"));
}

#[tokio::test]
async fn empty_ops_allow_replacement_and_empty_end_means_one_line() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(tmp.path(), "profile.py", "a\nb\n");
    EditTool
        .call(
            json!({"path":"profile.py","ops":[],"old_string":"a","new_string":"x"}),
            &ctx,
        )
        .await
        .unwrap();
    EditTool
        .call(
            json!({"path":"profile.py","ops":[
                {"op":"delete","start":anchor("x", 1, "x\nb\n"),"end":""}
            ]}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "profile.py"), "b\n");
}

#[tokio::test]
async fn malformed_ops_are_invalid_input() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    tokio::fs::write(tmp.path().join("m.txt"), "a\n")
        .await
        .unwrap();
    for ops in [
        json!([{"op": "replace", "start": "garbage", "lines": []}]),
        json!([{"op":"replace","start":"1","lines":["changed"]}]),
        json!([{"op":"replace","start":"241#","lines":["changed"]}]),
        json!([{"op": "explode", "start": "1#00"}]),
        json!([{"op": "insert_after", "at": "EOF", "lines": ["a\u{0}b"]}]),
    ] {
        let r = EditTool
            .call(json!({"path": "m.txt", "ops": ops}), &ctx)
            .await;
        assert!(matches!(r, Err(ToolError::InvalidInput(_))), "{r:?}");
    }
    assert_eq!(get(tmp.path(), "m.txt"), "a\n");
}

#[test]
fn schema_prefers_ops_and_keeps_fallback() {
    let schema = EditTool.schema();
    // `path` or `files`: neither is required on its own.
    assert!(schema.get("required").is_none());
    assert!(schema["properties"]["ops"]["items"]["properties"]["lines"].is_object());
    for key in ["old_string", "regex", "occurrence", "files"] {
        assert!(schema["properties"][key].is_object(), "{key}");
    }
    assert!(EditTool.description().contains("LINE#HASH"));
}

fn put(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

fn get(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[tokio::test]
async fn a_lenient_match_is_applied_and_shown_back() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(
        tmp.path(),
        "f.rs",
        "fn f() {\n        if x {\n            go();\n        }\n}\n",
    );
    let out = EditTool
        .call(
            json!({"path": "f.rs", "old_string": "if x {\n    go();\n}", "new_string": "if x {\n    stop();\n}"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(
        get(tmp.path(), "f.rs"),
        "fn f() {\n        if x {\n            stop();\n        }\n}\n"
    );
    assert!(
        out.content
            .starts_with("Edited f.rs: 1 replacement(s) by indentation matching"),
        "{}",
        out.content
    );
    assert!(out.content.contains("re-indented"), "{}", out.content);
    assert!(
        out.content.contains("The change as applied:"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn a_miss_points_at_the_closest_region() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(tmp.path(), "g.rs", "a\nlet total = a * 2;\nb\n");
    let err = EditTool
        .call(
            json!({"path": "g.rs", "old_string": "let total = a * 3;", "new_string": "x"}),
            &ctx,
        )
        .await
        .unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(msg.contains("old_string not found in g.rs"), "{msg}");
    assert!(msg.contains("line 2"), "{msg}");
    assert_eq!(get(tmp.path(), "g.rs"), "a\nlet total = a * 2;\nb\n");
}

/// Loose matching on text the agent has not seen is a guess about lines it
/// never read: the ledger's "changed since your read" turns it off and leads
/// the refusal; in sync, the same call goes through.
#[tokio::test]
async fn loose_matching_waits_for_the_ledger_to_say_the_file_was_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    put(tmp.path(), "q.txt", "Say \u{201C}hi\u{201D} now.\n");
    let call =
        json!({"path": "q.txt", "old_string": "Say \"hi\" now.", "new_string": "Say \"bye\" now."});

    *host.ledger.reject_with.lock().unwrap() = Some("q.txt was modified by agent other".into());
    let err = EditTool.call(call.clone(), &ctx).await.unwrap_err();
    let ToolError::InvalidInput(msg) = err else {
        panic!("expected InvalidInput");
    };
    assert!(
        msg.starts_with("q.txt was modified by agent other\n\n"),
        "{msg}"
    );
    assert!(
        msg.contains("You have not seen q.txt as it is now"),
        "{msg}"
    );
    assert_eq!(
        host.ledger.calls(),
        vec!["lock 1", "check Edit q.txt existing=true applied=false"],
        "the ledger is asked once per call"
    );

    *host.ledger.reject_with.lock().unwrap() = None;
    let out = EditTool.call(call, &ctx).await.unwrap();
    assert!(
        out.content.contains("by normalized matching"),
        "{}",
        out.content
    );
    assert_eq!(get(tmp.path(), "q.txt"), "Say \"bye\" now.\n");
}

#[tokio::test]
async fn regex_and_occurrence_pick_what_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(tmp.path(), "r.txt", "v = 1\nv = 2\nv = 3\n");
    let out = EditTool
        .call(
            json!({"path": "r.txt", "old_string": r"v = (\d)", "new_string": "w = ${1}0", "regex": true, "occurrence": 2}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "r.txt"), "v = 1\nw = 20\nv = 3\n");
    assert!(out.content.contains("by regex"), "{}", out.content);
    assert!(out.content.contains("+w = 20"), "{}", out.content);

    EditTool
        .call(
            json!({"path": "r.txt", "old_string": "v = ", "new_string": "u = ", "occurrence": 2}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(get(tmp.path(), "r.txt"), "v = 1\nw = 20\nu = 3\n");
}

#[tokio::test]
async fn inconsistent_fallback_arguments_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(tmp.path(), "i.txt", "a\n");
    for input in [
        json!({"path": "i.txt", "old_string": "a", "new_string": "b", "occurrence": 0}),
        json!({"path": "i.txt", "old_string": "a", "new_string": "b", "occurrence": 1, "replace_all": true}),
        json!({"path": "i.txt", "files": "*.txt", "old_string": "a", "new_string": "b"}),
        json!({"files": "*.txt", "old_string": "a", "new_string": "b", "occurrence": 1}),
        json!({"path":"i.txt","regex":true,"ops":[{"op":"insert_after","at":"EOF","lines":["x"]}]}),
        json!({"path":"i.txt","occurrence":1,"ops":[{"op":"insert_after","at":"EOF","lines":["x"]}]}),
        json!({"path":"i.txt","replace_all":true,"ops":[{"op":"insert_after","at":"EOF","lines":["x"]}]}),
        json!({"path":"i.txt","new_string":"x","ops":[{"op":"insert_after","at":"EOF","lines":["x"]}]}),
        json!({"files": "*.txt", "ops": [{"op": "delete", "start": "1#00"}]}),
        json!({"old_string": "a", "new_string": "b"}),
    ] {
        let r = EditTool.call(input.clone(), &ctx).await;
        assert!(
            matches!(r, Err(ToolError::InvalidInput(_))),
            "{input}: {r:?}"
        );
    }
    assert_eq!(get(tmp.path(), "i.txt"), "a\n");
}

/// A secret's text reaches the model only past the question `read` asks:
/// a stale anchor's refusal quotes the file's current lines, so the question
/// comes before the file is loaded, and a "no" leaves it unread.
#[tokio::test]
async fn a_secret_file_is_asked_about_before_any_of_it_is_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    put(tmp.path(), "prod.env", "TOKEN=s3cret\n");
    let bad = (0..)
        .map(|i| line_hash(&format!("x{i}")))
        .find(|h| *h != line_hash("TOKEN=s3cret"))
        .unwrap();
    let call = json!({"path": "prod.env", "ops": [{"op": "replace", "start": format!("1#{bad}"), "lines": ["X"]}]});

    *host.decision.lock().unwrap() = pled_harness_types::PermissionDecision::Deny;
    let err = EditTool.call(call.clone(), &ctx).await.unwrap_err();
    assert!(matches!(err, ToolError::Denied(_)), "{err:?}");
    assert!(!format!("{err}").contains("s3cret"), "{err}");
    {
        let drafts = host.drafts.lock().unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].title, "Read secret file: prod.env");
        assert_eq!(drafts[0].tool_name.as_deref(), Some("read"));
        assert_eq!(drafts[0].tool_kind, Some(ToolKind::Exec));
    }
    assert!(
        host.ledger.calls().is_empty(),
        "the file was never locked or read"
    );

    // Allowed, the refusal may quote it: the user said the model may see it.
    *host.decision.lock().unwrap() = pled_harness_types::PermissionDecision::AllowOnce;
    let err = EditTool.call(call, &ctx).await.unwrap_err();
    assert!(format!("{err}").contains("TOKEN=s3cret"), "{err}");
    assert_eq!(get(tmp.path(), "prod.env"), "TOKEN=s3cret\n");
}

/// The turn drops the call while its write is in flight: the write still
/// lands, the ledger hears of it, no temp file is left, and the agent is told.
#[tokio::test]
async fn an_interrupted_edit_finishes_its_write_and_reports_it() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    put(tmp.path(), "w.txt", "old\n");
    let pause = write_pause::arm(&tmp.path().join("w.txt"));
    let call = tokio::spawn(async move {
        EditTool
            .call(
                json!({"path": "w.txt", "old_string": "old", "new_string": "new"}),
                &ctx,
            )
            .await
    });
    pause.0.notified().await;
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    pause.1.notify_one();

    let landed = write_pause::wait_for_landed(&host).await;
    assert!(
        landed.starts_with("`edit` was interrupted after it had started writing; the write ran to the end: Edited w.txt"),
        "{landed}"
    );
    assert_eq!(get(tmp.path(), "w.txt"), "new\n");
    assert_eq!(
        host.ledger.calls().last().map(String::as_str),
        Some("write w.txt")
    );
    write_pause::assert_no_temp_files(tmp.path());
}

/// Shutdown waits for a write the user allowed: `settle_writes` does not
/// return `true` while one is in flight, and does once it has landed.
#[tokio::test]
async fn shutdown_waits_for_a_write_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx_in(tmp.path());
    put(tmp.path(), "s.txt", "old\n");
    let pause = write_pause::arm(&tmp.path().join("s.txt"));
    let call = tokio::spawn(async move {
        EditTool
            .call(
                json!({"path": "s.txt", "old_string": "old", "new_string": "new"}),
                &ctx,
            )
            .await
    });
    pause.0.notified().await;
    assert!(
        !crate::settle_writes(std::time::Duration::from_millis(50)).await,
        "a write is in flight"
    );
    pause.1.notify_one();
    assert!(crate::settle_writes(std::time::Duration::from_secs(10)).await);
    call.await.unwrap().unwrap();
    assert_eq!(get(tmp.path(), "s.txt"), "new\n");
}

/// A model whose profile falls back to whole-file writes is told so by the failure;
/// one on exact edits only is not.
#[tokio::test]
async fn a_miss_points_a_falling_back_model_at_write() {
    use pled_harness_types::EditFormat;
    let tmp = tempfile::tempdir().unwrap();
    put(tmp.path(), "g.rs", "a\nlet total = a * 2;\nb\n");
    let miss = |format| {
        let mut ctx = stub_ctx(Arc::new(StubToolHost {
            edit_format: format,
            ..StubToolHost::default()
        }));
        ctx.cwd = tmp.path().to_path_buf();
        async move {
            let err = EditTool
                .call(
                    json!({"path": "g.rs", "old_string": "let total = a * 3;", "new_string": "x"}),
                    &ctx,
                )
                .await
                .unwrap_err();
            err.to_string()
        }
    };
    let hint = "rewrite it whole with `write`";
    assert!(!miss(EditFormat::StrReplace).await.contains(hint));
    assert!(
        miss(EditFormat::StrReplaceThenWholeFile)
            .await
            .contains(hint)
    );
    assert!(
        miss(EditFormat::WholeFileUnder { lines: 10 })
            .await
            .contains(hint)
    );
    assert!(
        !miss(EditFormat::WholeFileUnder { lines: 2 })
            .await
            .contains(hint)
    );
}
