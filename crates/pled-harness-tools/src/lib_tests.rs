use super::*;

/// No call is asked for an `intent`; only an object with no properties gets an
/// optional one, so no provider sees an empty object.
#[test]
fn intent_is_never_required_and_only_fills_an_empty_object() {
    let schema = serde_json::json!({"type": "object", "required": ["path"], "properties": {"path": {"type": "string"}}});
    let out = ensure_common_properties(schema.clone());
    assert_eq!(out, schema);

    let empty = ensure_common_properties(serde_json::json!({"type": "object"}));
    assert!(empty["properties"]["intent"].is_object());
    assert!(empty.get("required").is_none());
    assert_eq!(ensure_common_properties(empty.clone()), empty);

    let tools = builtin_tools(&pled_harness_types::WebConfig::default());
    for name in tools.names() {
        let schema = tools
            .get(name)
            .expect("registered")
            .definition()
            .input_schema;
        let required = schema.get("required").and_then(Value::as_array);
        assert!(
            required.is_none_or(|r| r.iter().all(|v| v.as_str() != Some(INTENT_KEY))),
            "{name} requires intent"
        );
    }
}

#[test]
fn no_tool_offers_a_way_around_the_output_cap() {
    let tools = builtin_tools(&pled_harness_types::WebConfig::default());
    for name in tools.names() {
        let definition = tools.get(name).expect("registered").definition();
        assert!(
            definition.input_schema["properties"]
                .get(ACCEPT_LARGE_OUTPUT_KEY)
                .is_none(),
            "{name} offers {ACCEPT_LARGE_OUTPUT_KEY}: the cap is applied once, centrally"
        );
    }
}
