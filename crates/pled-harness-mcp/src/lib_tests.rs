use super::*;

#[test]
fn test_tool_name_and_split() {
    let full = tool_name("server1", "my_tool");
    assert_eq!(full, "server1__my_tool");
    assert_eq!(split_tool_name(&full), Some(("server1", "my_tool")));

    assert_eq!(split_tool_name("no_separator"), None);
    assert_eq!(split_tool_name("s__t1__t2"), Some(("s", "t1__t2")));
}

#[test]
fn test_sampling_response_text_helper() {
    let resp = SamplingResponse::text("claude", "hi");
    assert_eq!(resp.role, "assistant");
    assert_eq!(resp.model, "claude");
    assert_eq!(resp.content["text"], "hi");
    assert_eq!(resp.stop_reason.as_deref(), Some("endTurn"));
}
