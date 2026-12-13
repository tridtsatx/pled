use pled_harness_types::PromptVariant;

use super::system_static;

/// Bytes each variant may take: shorter variants exist to save the prompt.
fn budget(variant: PromptVariant) -> usize {
    match variant {
        // 3 100: the code-comment rule (owner request, 2026-12-09) did not fit in 3 000.
        PromptVariant::Full => 3_100,
        PromptVariant::Standard => 2_100,
        PromptVariant::Compact => 1_100,
        // 550: the economy rule (grep first, read narrowly, stop when the check passes;
        // 2026-12-11) pays for itself in fewer and smaller tool results.
        PromptVariant::Minimal => 550,
    }
}

const ALL: [PromptVariant; 4] = [
    PromptVariant::Full,
    PromptVariant::Standard,
    PromptVariant::Compact,
    PromptVariant::Minimal,
];

#[test]
fn every_variant_fits_its_budget_and_is_byte_stable() {
    for variant in ALL {
        let text = system_static(variant);
        assert!(
            text.len() <= budget(variant),
            "{variant:?}: {} bytes",
            text.len()
        );
        assert_eq!(
            text.as_ptr(),
            system_static(variant).as_ptr(),
            "{variant:?}"
        );
    }
}

#[test]
fn variants_get_shorter_down_the_tiers() {
    let lens: Vec<usize> = ALL.iter().map(|v| system_static(*v).len()).collect();
    assert!(lens.windows(2).all(|pair| pair[0] > pair[1]), "{lens:?}");
}

#[test]
fn every_variant_keeps_the_core_rules() {
    for variant in ALL {
        let text = system_static(variant);
        assert!(text.contains("harness, not the user"), "{variant:?}");
        assert!(text.contains("`build`"), "{variant:?}");
        assert!(text.contains("never through the shell") || text.contains("never with `sed -i`"));
        assert!(text.contains("did not observe"), "{variant:?}");
        assert!(text.contains("pled://file/<path>"), "{variant:?}");
    }
}

/// Every variant carries the economy rule: locate before reading, stop at the check.
#[test]
fn every_variant_keeps_the_economy_rule() {
    for variant in ALL {
        let text = system_static(variant);
        assert!(text.contains("`grep`"), "{variant:?}");
        assert!(text.contains("check"), "{variant:?}");
    }
}

/// A step that only updates the plan costs a whole request: every variant that asks
/// for a plan says to update it next to real work.
#[test]
fn the_plan_is_never_updated_in_a_step_of_its_own() {
    for variant in [
        PromptVariant::Full,
        PromptVariant::Standard,
        PromptVariant::Compact,
    ] {
        let text = system_static(variant);
        assert!(text.contains("`plan`"), "{variant:?}");
        assert!(
            text.contains("never alone") || text.contains("never in a step of its own"),
            "{variant:?}"
        );
    }
}

/// The static text names no tool inventory section: the tool definitions are it.
#[test]
fn no_variant_points_at_a_tool_inventory() {
    for variant in ALL {
        assert!(
            !system_static(variant).contains("`## Tools`"),
            "{variant:?}"
        );
    }
}

/// Minimal goes to models without partial edits: it names no edit tool.
#[test]
fn the_minimal_prompt_names_no_edit_tool() {
    let text = system_static(PromptVariant::Minimal);
    assert!(!text.contains("`edit`"));
    assert!(!text.contains("multi_edit"));
}
