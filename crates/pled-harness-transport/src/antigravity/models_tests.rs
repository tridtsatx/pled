use pled_harness_types::Effort;

use super::*;

fn live_agy_models() -> Vec<AcpAvailableModel> {
    let pairs = [
        ("gemini-4-neon-high", "Gemini 4 Neon (High)"),
        ("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"),
        ("gemini-4-neon-medium", "Gemini 4 Neon (Medium)"),
        ("gemini-4-neon-low", "Gemini 4 Neon (Low)"),
        ("gemini-4-carbon-medium", "Gemini 4 Carbon (Medium)"),
        ("gemini-4-carbon-high", "Gemini 4 Carbon (High)"),
        ("gemini-4-carbon-low", "Gemini 4 Carbon (Low)"),
        ("gemini-4-hydrogen-high", "Gemini 4 Hydrogen (High)"),
        ("gemini-4-hydrogen-xhigh", "Gemini 4 Hydrogen (XHigh)"),
        ("gemini-4-hydrogen-medium", "Gemini 4 Hydrogen (Medium)"),
        ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen (Low)"),
        ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
        ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
        ("gemini-pro-orchestrator-argon", "Orchestrator (Argon)"),
        ("claude-opus-5-5-low", "Claude Opus 5.5 (Low)"),
        ("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)"),
        ("claude-opus-5-5-high", "Claude Opus 5.5 (High)"),
        ("claude-sonnet-5-5-low", "Claude Sonnet 5.5 (Low)"),
        ("claude-sonnet-5-5-medium", "Claude Sonnet 5.5 (Medium)"),
        ("claude-sonnet-5-5-high", "Claude Sonnet 5.5 (High)"),
    ];
    pairs
        .into_iter()
        .map(|(id, name)| AcpAvailableModel {
            model_id: id.to_string(),
            name: name.to_string(),
        })
        .collect()
}

#[test]
fn fold_live_agy_catalog() {
    let folded = fold_models(&live_agy_models(), Some("gemini-4-neon-high"));
    let ids: Vec<&str> = folded.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "gemini-4-neon",
            "gemini-4-carbon",
            "gemini-4-hydrogen",
            "gemini-pro-orchestrator-neon",
            "gemini-pro-orchestrator",
            "gemini-pro-orchestrator-argon",
            "claude-opus-5-5",
            "claude-sonnet-5-5",
        ]
    );

    let neon = &folded[0];
    assert_eq!(neon.display_name, "Gemini 4 Neon");
    assert_eq!(
        neon.efforts,
        vec![Effort::Low, Effort::Medium, Effort::High, Effort::XHigh]
    );
    assert_eq!(neon.default_effort, Some(Effort::High));

    let carbon = &folded[1];
    assert_eq!(carbon.display_name, "Gemini 4 Carbon");
    assert_eq!(
        carbon.efforts,
        vec![Effort::Low, Effort::Medium, Effort::High]
    );
    assert_eq!(carbon.default_effort, Some(Effort::Medium));

    let orch_neon = &folded[3];
    assert_eq!(orch_neon.display_name, "Orchestrator (Neon)");
    assert!(orch_neon.efforts.is_empty());
    assert_eq!(orch_neon.default_effort, None);

    let opus = &folded[6];
    assert_eq!(opus.display_name, "Claude Opus 5.5");
    assert_eq!(
        opus.efforts,
        vec![Effort::Low, Effort::Medium, Effort::High]
    );
    assert_eq!(opus.default_effort, Some(Effort::Medium));
}

#[test]
fn resolve_model_id_both_ways_with_and_without_catalog() {
    let catalog = fold_models(&live_agy_models(), Some("gemini-4-neon-high"));

    // Standard base + effort -> suffixed id.
    assert_eq!(
        resolve_model_id("gemini-4-neon", Some(Effort::High), Some(&catalog)),
        "gemini-4-neon-high"
    );
    assert_eq!(
        resolve_model_id("gemini-4-neon", Some(Effort::XHigh), Some(&catalog)),
        "gemini-4-neon-xhigh"
    );
    // Max clamps down to XHigh (highest supported by neon).
    assert_eq!(
        resolve_model_id("gemini-4-neon", Some(Effort::Max), Some(&catalog)),
        "gemini-4-neon-xhigh"
    );
    // None uses default_effort (High for neon, Medium for claude-opus-5-5).
    assert_eq!(
        resolve_model_id("gemini-4-neon", None, Some(&catalog)),
        "gemini-4-neon-high"
    );
    assert_eq!(
        resolve_model_id("claude-opus-5-5", None, Some(&catalog)),
        "claude-opus-5-5-medium"
    );
    // Models without effort variants pass through untouched even if effort is provided.
    assert_eq!(
        resolve_model_id(
            "gemini-pro-orchestrator",
            Some(Effort::High),
            Some(&catalog)
        ),
        "gemini-pro-orchestrator"
    );
    assert_eq!(
        resolve_model_id("gemini-pro-orchestrator-neon", None, Some(&catalog)),
        "gemini-pro-orchestrator-neon"
    );
    // Already-suffixed id with explicit effort overrides suffix cleanly.
    assert_eq!(
        resolve_model_id("gemini-4-neon-low", Some(Effort::High), Some(&catalog)),
        "gemini-4-neon-high"
    );
    // Cold cache (no catalog): never synthesize an unverified `-{effort}` suffix.
    assert_eq!(
        resolve_model_id("claude-opus-5-5", Some(Effort::Low), None),
        "claude-opus-5-5"
    );
    assert_eq!(
        resolve_model_id("gemini-pro-orchestrator", Some(Effort::Medium), None),
        "gemini-pro-orchestrator"
    );
    assert_eq!(
        resolve_model_id("gemini-pro-orchestrator", None, None),
        "gemini-pro-orchestrator"
    );
}

#[test]
fn parses_cli_models_stdout_and_folds_helium() {
    let stdout = "\
gemini-4-neon-high            Gemini Neon (High)
gemini-4-neon-low             Gemini Neon (Low)
gemini-helium-medium          Gemini Helium (Medium)
gemini-helium-xhigh           Gemini Helium (XHigh)
gemini-pro-orchestrator-neon  Orchestrator (Neon)
--not-a-model                 Ignored
";
    let parsed = parse_cli_models_output(stdout);
    let folded = fold_models(&parsed, None);
    let ids: Vec<&str> = folded.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "gemini-4-neon",
            "gemini-helium",
            "gemini-pro-orchestrator-neon"
        ]
    );
    assert_eq!(folded[1].efforts, vec![Effort::Medium, Effort::XHigh]);
    assert!(folded[2].efforts.is_empty());
}
