use super::*;

fn file(cut: bool) -> InstructionFile {
    InstructionFile {
        path: "/p/AGENTS.md".into(),
        tokens: 100,
        cut,
    }
}

#[test]
fn small_whole_instructions_are_not_oversized() {
    let info = InstructionsInfo {
        files: vec![file(false)],
        tokens: INSTRUCTIONS_WARN_TOKENS,
        ..InstructionsInfo::default()
    };
    assert!(!info.oversized());
}

#[test]
fn each_reason_makes_instructions_oversized() {
    let over = InstructionsInfo {
        tokens: INSTRUCTIONS_WARN_TOKENS + 1,
        ..InstructionsInfo::default()
    };
    let cut_file = InstructionsInfo {
        files: vec![file(true)],
        ..InstructionsInfo::default()
    };
    let cut_total = InstructionsInfo {
        total_cut: true,
        ..InstructionsInfo::default()
    };
    assert!(over.oversized() && cut_file.oversized() && cut_total.oversized());
}

#[test]
fn validate_holds_the_lists_to_their_caps() {
    let many = InstructionsInfo {
        files: vec![file(false); INSTRUCTIONS_MAX_FILES + 1],
        ..InstructionsInfo::default()
    };
    assert!(many.validate().is_err());
    assert!(InstructionsInfo::default().validate().is_ok());
}

#[test]
fn an_old_snapshot_without_the_cost_fields_parses() {
    let info: InstructionsInfo = serde_json::from_str(
        r#"{"files":[],"disabled":[],"tokens":0,"file_cap_chars":1,"total_cap_chars":2}"#,
    )
    .unwrap();
    assert_eq!(info.request_cost_usd, None);
    assert!(!info.total_cut && !info.cache_rate);
}
