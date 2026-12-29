//! Pure-Rust JSON Schema Draft-7 subset validator for `pled run --output-schema`.

use anyhow::{Context, bail};
use serde_json::Value;

const MAX_SCHEMA_DEPTH: usize = 32;
const MAX_SCHEMA_ERRORS: usize = 32;

/// Loads a JSON Schema from inline JSON (starting with `{`, `true`, or `false`) or a file path.
pub(crate) fn load_output_schema(raw: &str) -> anyhow::Result<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("--output-schema must not be empty");
    }
    let text = if trimmed.starts_with('{') || matches!(trimmed, "true" | "false") {
        trimmed.to_string()
    } else {
        std::fs::read_to_string(trimmed)
            .with_context(|| format!("failed to read --output-schema file '{trimmed}'"))?
    };
    let schema: Value = serde_json::from_str(&text)
        .with_context(|| format!("invalid JSON in --output-schema '{trimmed}'"))?;
    if !matches!(schema, Value::Object(_) | Value::Bool(_)) {
        bail!("--output-schema must be a JSON object or boolean");
    }
    Ok(schema)
}

/// Strip a single outer markdown code fence (``` or ```json, with >=3 backticks)
/// while rejecting surrounding prose, multiple fenced blocks, and non-JSON tags.
fn strip_outer_markdown_fence(trimmed: &str) -> &str {
    let fence_len = trimmed.bytes().take_while(|&b| b == b'`').count();
    if fence_len < 3 {
        return trimmed;
    }
    let after_open = &trimmed[fence_len..];
    let Some((info, rest)) = after_open.split_once('\n') else {
        return trimmed;
    };
    let info = info.trim();
    if !info.is_empty() && !info.eq_ignore_ascii_case("json") {
        return trimmed;
    }
    let Some((inner, last_line)) = rest.rsplit_once('\n') else {
        return trimmed;
    };
    let close = last_line.trim_matches(|c| matches!(c, ' ' | '\t' | '\r'));
    if close.len() >= fence_len && close.bytes().all(|b| b == b'`') {
        inner.trim()
    } else {
        trimmed
    }
}

/// Parses `text` as JSON and validates it against `schema`.
pub(super) fn validate_output_text(text: &str, schema: &Value) -> anyhow::Result<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        bail!("output failed --output-schema validation: assistant output is empty");
    }
    let candidate = strip_outer_markdown_fence(trimmed);
    let instance: Value = serde_json::from_str(candidate)
        .with_context(|| "output failed --output-schema validation: output is not valid JSON")?;
    let mut errors = Vec::new();
    validate_value(&instance, schema, "$", 0, &mut errors);
    if !errors.is_empty() {
        bail!(
            "output failed --output-schema validation:\n- {}",
            errors.join("\n- ")
        );
    }
    Ok(())
}

fn push_error(errors: &mut Vec<String>, message: String) {
    if errors.len() < MAX_SCHEMA_ERRORS {
        errors.push(message);
    }
}

fn validate_value(
    instance: &Value,
    schema: &Value,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    if errors.len() >= MAX_SCHEMA_ERRORS {
        return;
    }
    if depth > MAX_SCHEMA_DEPTH {
        push_error(
            errors,
            format!("{path}: schema validation exceeded max depth ({MAX_SCHEMA_DEPTH})"),
        );
        return;
    }
    match schema {
        Value::Bool(true) => {}
        Value::Bool(false) => push_error(errors, format!("{path}: value is disallowed by schema")),
        Value::Object(obj) => {
            if let Some(expected) = obj.get("type") {
                check_type(instance, expected, path, errors);
            }
            if let Some(expected) = obj.get("const")
                && instance != expected
            {
                push_error(errors, format!("{path}: must equal {expected}"));
            }
            if let Some(Value::Array(choices)) = obj.get("enum")
                && !choices.iter().any(|choice| choice == instance)
            {
                push_error(
                    errors,
                    format!("{path}: must be one of {}", Value::Array(choices.clone())),
                );
            }
            check_number_bounds(instance, obj, path, errors);
            check_string_bounds(instance, obj, path, errors);
            check_array(instance, obj, path, depth, errors);
            check_object(instance, obj, path, depth, errors);
            check_combinators(instance, obj, path, depth, errors);
        }
        _ => push_error(
            errors,
            format!("{path}: invalid schema node (expected object or boolean)"),
        ),
    }
}

fn matches_type(instance: &Value, expected: &str) -> bool {
    match expected {
        "null" => instance.is_null(),
        "boolean" => instance.is_boolean(),
        "integer" => match instance.as_number() {
            Some(n) => {
                n.is_i64()
                    || n.is_u64()
                    || n.as_f64()
                        .is_some_and(|f| f.is_finite() && f.fract() == 0.0)
            }
            None => false,
        },
        "number" => instance.is_number(),
        "string" => instance.is_string(),
        "array" => instance.is_array(),
        "object" => instance.is_object(),
        _ => false,
    }
}

fn check_type(instance: &Value, expected: &Value, path: &str, errors: &mut Vec<String>) {
    match expected {
        Value::String(name) => {
            if !matches_type(instance, name) {
                push_error(errors, format!("{path}: expected type '{name}'"));
            }
        }
        Value::Array(names) => {
            let valid = names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| matches_type(instance, name));
            if !valid {
                push_error(errors, format!("{path}: expected one of types {expected}"));
            }
        }
        _ => push_error(errors, format!("{path}: invalid 'type' schema constraint")),
    }
}

fn check_number_bounds(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    path: &str,
    errors: &mut Vec<String>,
) {
    let Some(num) = instance.as_f64() else {
        return;
    };
    if let Some(min) = obj.get("minimum").and_then(Value::as_f64)
        && num < min
    {
        push_error(errors, format!("{path}: {num} is less than minimum {min}"));
    }
    if let Some(max) = obj.get("maximum").and_then(Value::as_f64)
        && num > max
    {
        push_error(errors, format!("{path}: {num} exceeds maximum {max}"));
    }
}

fn check_string_bounds(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    path: &str,
    errors: &mut Vec<String>,
) {
    let Some(s) = instance.as_str() else {
        return;
    };
    let len = s.chars().count() as u64;
    if let Some(min) = obj.get("minLength").and_then(Value::as_u64)
        && len < min
    {
        push_error(
            errors,
            format!("{path}: string length {len} is less than minLength {min}"),
        );
    }
    if let Some(max) = obj.get("maxLength").and_then(Value::as_u64)
        && len > max
    {
        push_error(
            errors,
            format!("{path}: string length {len} exceeds maxLength {max}"),
        );
    }
}

fn check_array(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    let Some(items) = instance.as_array() else {
        return;
    };
    let len = items.len() as u64;
    if let Some(min) = obj.get("minItems").and_then(Value::as_u64)
        && len < min
    {
        push_error(
            errors,
            format!("{path}: array length {len} is less than minItems {min}"),
        );
    }
    if let Some(max) = obj.get("maxItems").and_then(Value::as_u64)
        && len > max
    {
        push_error(
            errors,
            format!("{path}: array length {len} exceeds maxItems {max}"),
        );
    }
    match obj.get("items") {
        Some(item_schema @ (Value::Object(_) | Value::Bool(_))) => {
            for (idx, item) in items.iter().enumerate() {
                validate_value(
                    item,
                    item_schema,
                    &format!("{path}[{idx}]"),
                    depth + 1,
                    errors,
                );
            }
        }
        Some(Value::Array(tuple_schemas)) => {
            for (idx, item_schema) in tuple_schemas.iter().enumerate() {
                if let Some(item) = items.get(idx) {
                    validate_value(
                        item,
                        item_schema,
                        &format!("{path}[{idx}]"),
                        depth + 1,
                        errors,
                    );
                }
            }
        }
        _ => {}
    }
}

fn check_object(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    let Some(map) = instance.as_object() else {
        return;
    };
    if let Some(Value::Array(required)) = obj.get("required") {
        for key in required.iter().filter_map(Value::as_str) {
            if !map.contains_key(key) {
                push_error(errors, format!("{path}: missing required property '{key}'"));
            }
        }
    }
    let props = obj.get("properties").and_then(Value::as_object);
    if let Some(props) = props {
        for (key, prop_schema) in props {
            if let Some(val) = map.get(key) {
                validate_value(
                    val,
                    prop_schema,
                    &format!("{path}.{key}"),
                    depth + 1,
                    errors,
                );
            }
        }
    }
    if let Some(additional) = obj.get("additionalProperties") {
        for (key, val) in map {
            if props.is_some_and(|p| p.contains_key(key)) {
                continue;
            }
            match additional {
                Value::Bool(true) => {}
                Value::Bool(false) => {
                    push_error(errors, format!("{path}: unexpected property '{key}'"));
                }
                sub @ Value::Object(_) => {
                    validate_value(val, sub, &format!("{path}.{key}"), depth + 1, errors);
                }
                _ => push_error(
                    errors,
                    format!("{path}: invalid 'additionalProperties' schema constraint"),
                ),
            }
        }
    }
}

fn check_combinators(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    if let Some(Value::Array(all)) = obj.get("allOf") {
        for sub in all {
            validate_value(instance, sub, path, depth + 1, errors);
        }
    }
    if let Some(Value::Array(any)) = obj.get("anyOf") {
        let matched = any.iter().any(|sub| {
            let mut probe = Vec::new();
            validate_value(instance, sub, path, depth + 1, &mut probe);
            probe.is_empty()
        });
        if !matched {
            push_error(errors, format!("{path}: did not match any branch in anyOf"));
        }
    }
    if let Some(Value::Array(one)) = obj.get("oneOf") {
        let matches = one
            .iter()
            .filter(|sub| {
                let mut probe = Vec::new();
                validate_value(instance, sub, path, depth + 1, &mut probe);
                probe.is_empty()
            })
            .count();
        if matches != 1 {
            push_error(
                errors,
                format!("{path}: expected exactly 1 match in oneOf, got {matches}"),
            );
        }
    }
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod schema_tests;
