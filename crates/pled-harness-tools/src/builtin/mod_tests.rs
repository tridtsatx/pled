use std::collections::HashSet;

use pled_harness_types::{ReadConfig, WebConfig};

use super::{builtin_tool_list, builtin_tools_with};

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
