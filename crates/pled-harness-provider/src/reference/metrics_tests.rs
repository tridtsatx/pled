use pled_harness_types::{ModelInfo, ModelRoute, prettify_model_name};

use super::*;

fn bare(provider: &str, id: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: prettify_model_name(id),
        ..ModelInfo::default()
    }
}

#[test]
fn the_bundled_table_parses() {
    assert!(TABLE.len() > 100, "{} rows", TABLE.len());
}

/// A gateway's re-spelled id finds the vendor's scores by identity.
#[test]
fn a_gateway_spelling_finds_the_bundled_scores() {
    let mut opus = bare("bubna", "anthropic/claude-opus-5-5");
    fill(&mut opus);
    assert_eq!(opus.intelligence, Some(57.6));
    let mut scored = bare("bubna", "anthropic/claude-opus-5");
    fill(&mut scored);
    assert_eq!(scored.tokens_per_sec, Some(54.2));
    assert_eq!(scored.intelligence, Some(50.8));
    let mut dotted = bare("bubna", "openai/gpt-5.5");
    fill(&mut dotted);
    assert_eq!(dotted.tokens_per_sec, Some(91.5));
}

#[test]
fn live_values_win() {
    let mut info = ModelInfo {
        intelligence: Some(1.0),
        ..bare("bubna", "anthropic/claude-opus-5")
    };
    fill(&mut info);
    assert_eq!(info.intelligence, Some(1.0));
    assert_eq!(info.tokens_per_sec, Some(54.2), "the gap is still filled");
}

#[test]
fn a_family_word_is_not_stripped() {
    assert_eq!(lookup("gpt-5.5-pro").and_then(|m| m.tokens_per_sec), None);
    assert_eq!(lookup("local-thing"), None);
}

#[test]
fn spellings_of_one_key_merge_first_value_first() {
    let table = parse("# header\nclaude-x-1-5\t1\t\nanthropic/claude-x-1.5\t2\t30\nbroken line\n");
    assert_eq!(
        table.get("claude-x-1-5"),
        Some(&Metrics {
            intelligence: Some(1.0),
            tokens_per_sec: Some(30.0),
        })
    );
    assert_eq!(table.len(), 1);
}
