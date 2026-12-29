use std::sync::Arc;

use pled_harness_types::Effort;
use serde_json::json;

use super::SetEffortTool;
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{Tool, ToolKind};

#[tokio::test]
async fn set_effort_tool_is_control_and_delegates_to_host() {
    let tool = SetEffortTool::default();
    assert_eq!(tool.name(), "set_effort");
    assert_eq!(tool.kind(), ToolKind::Control);

    let host = Arc::new(StubToolHost::default());
    let ctx = stub_ctx(host.clone());
    let out = tool
        .call(
            json!({ "effort": "high", "reason": "debugging race" }),
            &ctx,
        )
        .await
        .expect("call succeeds");
    assert!(out.content.contains("high"));
    assert_eq!(
        *host.effort_calls.lock().unwrap(),
        vec![(Effort::High, Some("debugging race".to_owned()))]
    );

    let bad = tool.call(json!({ "effort": "turbo" }), &ctx).await;
    assert!(bad.is_err());
}
