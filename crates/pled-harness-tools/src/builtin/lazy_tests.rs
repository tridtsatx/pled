use pled_harness_types::WebConfig;
use serde_json::json;

use super::*;
use crate::builtin::builtin_tools;

fn def(name: &str, description: &str, schema: Value) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: description.to_string(),
        input_schema: ensure_common_properties(schema),
    }
}

#[test]
fn the_dispatcher_lists_each_lazy_tool_with_its_arguments_and_first_sentence() {
    let cron = def(
        "cron",
        "Schedule prompts. More text.\n\nNext paragraph.",
        json!({"type": "object", "required": ["action"], "properties": {
            "action": {"type": "string", "enum": ["add", "list", "remove"]},
            "schedule": {"type": "string"},
            "job_id": {"type": "string"}
        }}),
    );
    let out = dispatcher_definition(&[cron]);
    assert_eq!(out.name, NAME);
    assert!(
        out.description
            .contains("\n- cron(action=add|list|remove, job_id?, schedule?): Schedule prompts."),
        "{}",
        out.description
    );
    assert!(!out.description.contains("intent"));
    assert!(out.description.contains("pled://docs/tools/<name>"));
    let required = out.input_schema["required"].as_array().expect("required");
    assert_eq!(required, &vec![json!("name"), json!("input")]);
}

#[test]
fn a_dispatcher_call_unwraps_into_the_call_it_carries() {
    let nested = json!({"name": "cron", "input": {"action": "list"}, "intent": "jobs"});
    assert_eq!(
        unwrap_input(&nested),
        Some((
            "cron".to_string(),
            json!({"action": "list", "intent": "jobs"})
        ))
    );
    // Arguments sent as a JSON string, or flat next to `name`.
    let string = json!({"name": "cron", "input": "{\"action\":\"list\"}"});
    assert_eq!(
        unwrap_input(&string),
        Some(("cron".to_string(), json!({"action": "list"})))
    );
    let flat = json!({"name": "cron", "action": "list", "intent": "jobs"});
    assert_eq!(
        unwrap_input(&flat),
        Some((
            "cron".to_string(),
            json!({"action": "list", "intent": "jobs"})
        ))
    );
    // The inner intent wins over the outer one.
    let both = json!({"name": "ls", "input": {"intent": "inner"}, "intent": "outer"});
    assert_eq!(unwrap_input(&both).expect("call").1["intent"], "inner");
    assert_eq!(unwrap_input(&json!({"input": {}})), None);
    assert_eq!(unwrap_input(&json!({"name": 3})), None);
}

#[test]
fn a_lazy_registry_sends_the_dispatcher_instead_of_the_lazy_schemas() {
    let all = builtin_tools(&WebConfig::default());
    let lazy = all.with_lazy(["cron", "monitor", "not_registered"]);
    let names: Vec<String> = lazy.definitions().into_iter().map(|d| d.name).collect();
    assert!(!names.contains(&"cron".to_string()));
    assert!(!names.contains(&"monitor".to_string()));
    assert!(names.contains(&"read".to_string()));
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "name order, the dispatcher included");
    let dispatcher = lazy
        .definitions()
        .into_iter()
        .find(|d| d.name == NAME)
        .expect("dispatcher");
    assert!(dispatcher.description.contains("\n- cron("));
    assert!(dispatcher.description.contains("\n- monitor("));
    assert!(!dispatcher.description.contains("not_registered"));
    // Still callable, and a dispatcher call becomes the real call.
    assert!(lazy.get("cron").is_some());
    assert_eq!(lazy.call_name(NAME, &json!({"name": "cron"})), "cron");
    assert_eq!(lazy.call_name(NAME, &json!({"name": 1})), NAME);
    assert_eq!(all.call_name(NAME, &json!({"name": "cron"})), NAME);
    let (name, input) = lazy.unwrap_call(
        NAME.to_string(),
        json!({"name": "cron", "input": {"action": "list"}}),
    );
    assert_eq!((name.as_str(), input), ("cron", json!({"action": "list"})));
    // Nothing lazy: no dispatcher, and a call named like it is left alone.
    assert!(all.definitions().iter().all(|d| d.name != NAME));
    let untouched = all.unwrap_call(NAME.to_string(), json!({"name": "cron"}));
    assert_eq!(untouched.0, NAME);
}

#[test]
fn a_tool_doc_carries_the_description_and_schema_without_intent() {
    let all = builtin_tools(&WebConfig::default());
    let cron = all.get("cron").expect("cron").definition();
    let doc = tool_doc(&cron);
    assert!(doc.starts_with("# cron\n"), "{doc}");
    assert!(doc.contains(&cron.description));
    assert!(doc.contains("\"schedule\""), "{doc}");
    assert!(!doc.contains("intent"), "{doc}");
}

#[test]
fn a_long_summary_is_cut_at_a_word_boundary() {
    let summary = summary(&"word, ".repeat(40));
    assert!(summary.ends_with("word..."), "{summary}");
    assert!(summary.chars().count() <= SUMMARY_CHARS, "{summary}");
    assert_eq!(
        super::summary("List files (e.g. `*.rs`) matching\n    a pattern. More."),
        "List files (e.g. `*.rs`) matching a pattern."
    );
}
