use serde_json::json;

use super::*;

fn parsed(input: Value) -> Result<ContextHint, ToolError> {
    hint(parse_input::<ContextInput>(input)?)
}

#[test]
fn actions_map_to_hints() {
    assert_eq!(
        parsed(json!({"action": "mark", "handles": ["c3", "c5-c9"]})).unwrap(),
        ContextHint::Mark(vec!["c3".into(), "c5-c9".into()])
    );
    assert_eq!(
        parsed(json!({"action": "remaining", "calls": 12})).unwrap(),
        ContextHint::Remaining(12)
    );
    assert_eq!(
        parsed(json!({"action": "compact"})).unwrap(),
        ContextHint::Compact
    );
    assert_eq!(
        parsed(json!({"action": "boundary"})).unwrap(),
        ContextHint::Boundary
    );
}

#[test]
fn incomplete_or_oversized_hints_are_refused() {
    assert!(parsed(json!({"action": "mark"})).is_err());
    assert!(parsed(json!({"action": "remaining"})).is_err());
    assert!(parsed(json!({"action": "forget"})).is_err());
    let many: Vec<String> = (0..65).map(|i| format!("c{i}")).collect();
    assert!(parsed(json!({"action": "mark", "handles": many})).is_err());
}
