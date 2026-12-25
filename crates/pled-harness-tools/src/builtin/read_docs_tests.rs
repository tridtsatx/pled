//! `read pled://docs…`: built-in docs served without touching a file.

use std::sync::Arc;

use pled_harness_types::WebConfig;
use serde_json::json;

use super::*;
use crate::builtin::batch::BatchTool;
use crate::builtin::builtin_tools;
use crate::test_support::{StubToolHost, stub_ctx};

#[tokio::test]
async fn a_settings_section_is_read_plainly_without_ledger_or_prompt() {
    let host = Arc::new(StubToolHost::default());
    let ctx = stub_ctx(host.clone());

    let out = ReadTool
        .call(json!({"path": "pled://docs/settings/agents"}), &ctx)
        .await
        .expect("read doc");

    assert!(out.content.contains("`agents.max_live`"), "{}", out.content);
    assert!(out.content.contains("default `16`"), "{}", out.content);
    assert!(out.content.starts_with("1\t# "), "{}", out.content);
    assert_eq!(out.title, "Read pled://docs/settings/agents");
    assert!(host.ledger.calls().is_empty(), "{:?}", host.ledger.calls());
    assert!(host.drafts.lock().expect("drafts").is_empty());
}

#[tokio::test]
async fn offset_and_limit_page_a_doc_with_the_usual_footer() {
    let ctx = stub_ctx(Arc::new(StubToolHost::default()));
    let total = crate::docs::resolve("pled://docs")
        .expect("index")
        .lines()
        .count();

    let out = ReadTool
        .call(
             json!({"path":"pled://docs", "offset":2, "limit":2, "mode":"auto", "symbol":"", "expand":false}),
            &ctx,
        )
        .await
        .expect("read index");

    assert!(out.content.starts_with("2\t"), "{}", out.content);
    let footer = format!(
        "— {} more lines ({total} total; pass limit up to 2000 for more); read with offset=4",
        total - 3
    );
    assert!(out.content.ends_with(&footer), "{}", out.content);
}

#[tokio::test]
async fn outline_options_are_refused_for_docs() {
    let ctx = stub_ctx(Arc::new(StubToolHost::default()));
    for input in [
        json!({"path": "pled://docs/subagents", "symbol": "x"}),
        json!({"path": "pled://docs/subagents", "mode": "outline"}),
        json!({"path": "pled://docs/subagents", "expand": ["1-2"]}),
    ] {
        let err = ReadTool.call(input, &ctx).await.expect_err("refused");
        assert!(matches!(err, ToolError::InvalidInput(_)), "{err:?}");
    }
}

#[tokio::test]
async fn an_unknown_doc_is_invalid_input() {
    let ctx = stub_ctx(Arc::new(StubToolHost::default()));
    let err = ReadTool
        .call(json!({"path": "pled://docs/nope"}), &ctx)
        .await
        .expect_err("unknown");
    match err {
        ToolError::InvalidInput(message) => assert!(message.contains("available: "), "{message}"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
}

#[tokio::test]
async fn a_batch_read_op_serves_a_doc() {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.tools = builtin_tools(&WebConfig::default());

    let out = BatchTool::default()
        .call(
            json!({"ops": [{"tool": "read", "input": {"path": "pled://docs/settings"}}]}),
            &ctx,
        )
        .await
        .expect("batch");

    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("# pled settings"), "{}", out.content);
}

/// `pled://docs/tools/<name>` is the full doc of one of the caller's own tools.
#[tokio::test]
async fn a_tool_doc_comes_from_the_callers_registry() {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.tools = builtin_tools(&WebConfig::default()).with_lazy(["cron"]);

    let out = ReadTool
        .call(json!({"path": "pled://docs/tools/cron"}), &ctx)
        .await
        .expect("tool doc");
    assert!(out.content.contains("# cron"), "{}", out.content);
    assert!(out.content.contains("\"schedule\""), "{}", out.content);

    let err = ReadTool
        .call(json!({"path": "pled://docs/tools/teleport"}), &ctx)
        .await
        .expect_err("unknown tool");
    assert!(
        err.to_string().contains("no tool named 'teleport'"),
        "{err}"
    );
}
