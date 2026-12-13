use super::*;

fn item(id: &str, tokens: u32, mark: Option<&str>) -> ContextItem {
    ContextItem {
        id: id.to_string(),
        kind: ContextKind::Tool,
        label: id.to_string(),
        note: None,
        tokens,
        mark: mark.map(str::to_string),
    }
}

#[test]
fn prunable_tokens_skips_unmarked_and_kept_items() {
    let breakdown = ContextBreakdown {
        items: vec![
            item("a", 100, Some("stale")),
            item("b", 50, None),
            item("c", 30, Some("log")),
        ],
        ..ContextBreakdown::default()
    };
    assert_eq!(breakdown.prunable_tokens(&[]), 130);
    assert_eq!(breakdown.prunable_tokens(&["a".to_string()]), 30);
}

#[test]
fn context_text_is_one_capped_line() {
    assert_eq!(context_text(" a\nb\t c "), "a b  c");
    let long = "я".repeat(500);
    let capped = context_text(&long);
    assert_eq!(capped.chars().count(), CONTEXT_TEXT_MAX_CHARS);
    assert!(capped.ends_with('…'));
}

#[test]
fn breakdown_round_trips_through_json() {
    let breakdown = ContextBreakdown {
        items: vec![item("t:1", 7, Some("why"))],
        breakpoints: vec![CacheBreakpoint {
            label: "cache".into(),
            note: None,
            at_tokens: 7,
        }],
        total_tokens: 7,
        pruned_items: 2,
        prompt_complete: true,
    };
    let json = serde_json::to_string(&breakdown).expect("serialize");
    assert_eq!(
        serde_json::from_str::<ContextBreakdown>(&json).expect("parse"),
        breakdown
    );
}
