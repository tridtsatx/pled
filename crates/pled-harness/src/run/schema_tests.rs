use serde_json::json;

use super::{load_output_schema, validate_output_text};

#[test]
fn validates_object_properties_required_and_additional() {
    let schema = json!({
        "type": "object",
        "required": ["ok", "count"],
        "additionalProperties": false,
        "properties": {
            "ok": { "type": "boolean" },
            "count": { "type": "integer", "minimum": 1, "maximum": 10 },
            "label": { "type": "string", "minLength": 2, "maxLength": 5 },
            "tags": {
                "type": "array",
                "minItems": 1,
                "maxItems": 2,
                "items": { "type": "string" }
            }
        }
    });
    assert!(
        validate_output_text(
            r#"{"ok": true, "count": 3, "label": "hi", "tags": ["a"]}"#,
            &schema
        )
        .is_ok()
    );
    assert!(validate_output_text(r#"{"ok": true}"#, &schema).is_err());
    assert!(validate_output_text(r#"{"ok": true, "count": 0}"#, &schema).is_err());
    assert!(validate_output_text(r#"{"ok": true, "count": 3, "extra": 1}"#, &schema).is_err());
    assert!(
        validate_output_text(r#"{"ok": true, "count": 3, "label": "toolong"}"#, &schema).is_err()
    );
    assert!(validate_output_text(r#"{"ok": true, "count": 3, "tags": []}"#, &schema).is_err());
}

#[test]
fn validates_enum_const_and_combinators() {
    let schema = json!({
        "allOf": [
            { "type": "object", "required": ["kind", "version"] },
            { "properties": { "version": { "const": 1 } } }
        ],
        "properties": {
            "kind": { "enum": ["pass", "fail"] },
            "value": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
            "mode": { "oneOf": [{ "type": "integer" }, { "type": "number" }] }
        }
    });
    assert!(
        validate_output_text(
            r#"{"kind": "pass", "version": 1, "value": null, "mode": 1.5}"#,
            &schema
        )
        .is_ok()
    );
    // integer matches both integer and number branches in oneOf
    assert!(
        validate_output_text(
            r#"{"kind": "pass", "version": 1, "value": "x", "mode": 2}"#,
            &schema
        )
        .is_err()
    );
}

#[test]
fn enforces_depth_cap_and_loads_inline_or_file() {
    let mut deep = json!({ "type": "string" });
    for _ in 0..40 {
        deep = json!({ "type": "object", "properties": { "a": deep } });
    }
    let mut instance = json!("x");
    for _ in 0..40 {
        instance = json!({ "a": instance });
    }
    let err = validate_output_text(&instance.to_string(), &deep).unwrap_err();
    assert!(err.to_string().contains("max depth"), "{err}");

    let inline = load_output_schema(r#"{"type":"object"}"#).unwrap();
    assert_eq!(inline["type"], "object");
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), r#"{"type":"array"}"#).unwrap();
    let loaded = load_output_schema(tmp.path().to_str().unwrap()).unwrap();
    assert_eq!(loaded["type"], "array");
}

#[test]
fn strips_single_outer_json_markdown_fence_only() {
    let schema = json!({
        "type": "object",
        "required": ["ok"],
        "properties": { "ok": { "type": "boolean" }, "note": { "type": "string" } }
    });
    assert!(validate_output_text("```json\n{\"ok\": true}\n```", &schema).is_ok());
    assert!(validate_output_text("```\n{\"ok\": true}\n```", &schema).is_ok());
    assert!(validate_output_text("```JSON\r\n{\"ok\": true}\r\n```", &schema).is_ok());
    assert!(
        validate_output_text("````json\n{\"ok\": true, \"note\": \"```\"}\n````", &schema).is_ok()
    );
    assert!(validate_output_text("Here is JSON:\n```json\n{\"ok\": true}\n```", &schema).is_err());
    assert!(
        validate_output_text(
            "```json\n{\"ok\": true}\n```\n```json\n{\"ok\": true}\n```",
            &schema
        )
        .is_err()
    );
    assert!(validate_output_text("```python\n{\"ok\": true}\n```", &schema).is_err());
}
