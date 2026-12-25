use std::collections::HashSet;

use pled_harness_types::{ReadConfig, WebConfig};

use super::{
    builtin_tool_list, builtin_tools, builtin_tools_with, freehand_tools, orchestrator_tools,
};

#[test]
fn builtin_tools_have_unique_names() {
    let list = builtin_tool_list(&WebConfig::default(), &ReadConfig::default());
    let names: HashSet<&str> = list.iter().map(|tool| tool.name()).collect();
    assert_eq!(
        names.len(),
        list.len(),
        "two built-in tools share a name; the registry would replace one with the other"
    );
    let registry = builtin_tools_with(&WebConfig::default(), &ReadConfig::default());
    assert_eq!(registry.names().count(), list.len());
}

#[test]
fn freehand_tools_preserves_delegate_only_when_present() {
    let all = builtin_tools(&WebConfig::default());

    let normal = freehand_tools(&orchestrator_tools(&all, false));
    let normal_names: Vec<&str> = normal.names().collect();
    assert_eq!(normal_names, ["bash", "context"]);

    let fusion = freehand_tools(&orchestrator_tools(&all, true));
    let fusion_names: Vec<&str> = fusion.names().collect();
    assert_eq!(fusion_names, ["bash", "context", "delegate"]);
}
