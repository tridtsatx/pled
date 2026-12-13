use std::sync::Arc;

use serde_json::json;

use super::{DelegateTool, NAME};
use crate::builtin::{FUSION_ONLY, builtin_tools, orchestrator_tools, subagent_tool_names};
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{Tool, ToolKind};

#[tokio::test]
async fn the_task_goes_to_the_host_and_its_text_comes_back() {
    let host = Arc::new(StubToolHost::default());
    let out = DelegateTool::default()
        .call(
            json!({"task": "list the failing tests"}),
            &stub_ctx(host.clone()),
        )
        .await
        .unwrap();
    assert_eq!(out.content, "delegated: list the failing tests");
    assert_eq!(
        host.delegated.lock().unwrap().as_slice(),
        ["list the failing tests"]
    );
}

#[test]
fn it_is_a_control_tool() {
    assert_eq!(DelegateTool::default().kind(), ToolKind::Control);
}

#[test]
fn only_a_fusion_lead_carries_it() {
    let all = builtin_tools(&Default::default());
    assert!(all.get(NAME).is_some(), "registered in the full set");
    assert!(orchestrator_tools(&all, false).get(NAME).is_none());
    assert!(orchestrator_tools(&all, true).get(NAME).is_some());
    assert!(
        subagent_tool_names(&all)
            .iter()
            .all(|name| !FUSION_ONLY.contains(&name.as_str())),
        "the sidekick cannot delegate to itself"
    );
}
