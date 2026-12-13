use super::*;
use pled_harness_types::{
    AgentId, CallId, PermissionId, QuestionId, QuestionOption, QuestionOrigin,
};

fn sample_permission(
    tool: &str,
    title: &str,
    detail: &str,
    risk: Option<RiskLevel>,
    project_rule: Option<&str>,
) -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::new("perm_1"),
        agent: AgentId::main(),
        agent_name: "main".to_string(),
        call_id: CallId::new("call_1"),
        tool: tool.to_string(),
        title: title.to_string(),
        detail: detail.to_string(),
        risk,
        created_at_ms: 1,
        project_rule: project_rule.map(str::to_string),
    }
}

fn sample_question(multi_select: bool, recommended: Option<usize>) -> Question {
    let mut options = vec![
        QuestionOption::new("Option A", "First choice"),
        QuestionOption::new("Option B", "Second choice"),
        QuestionOption::new("Option C", "Third choice"),
    ];
    if let Some(idx) = recommended {
        options[idx] = options[idx].clone().recommended();
    }
    Question::new(
        QuestionId::new("qst_1"),
        QuestionOrigin::new(AgentId::main(), "main", CallId::new("call_1")),
        "Choice",
        "Which approach should we use?",
        options,
        multi_select,
        1,
    )
    .expect("valid sample question")
}

#[test]
fn default_permission_action_by_risk_level() {
    assert_eq!(risk_tone_for_request(Some(RiskLevel::Safe)), RiskTone::Safe);
    assert_eq!(risk_tone_for_request(Some(RiskLevel::Low)), RiskTone::Safe);
    assert_eq!(
        risk_tone_for_request(Some(RiskLevel::Confirm)),
        RiskTone::Caution
    );
    assert_eq!(risk_tone_for_request(None), RiskTone::Caution);
    assert_eq!(
        risk_tone_for_request(Some(RiskLevel::Catastrophic)),
        RiskTone::Dangerous
    );

    assert_eq!(
        default_permission_decision(RiskTone::Safe),
        PermissionDecision::AllowOnce
    );
    assert_eq!(
        default_permission_decision(RiskTone::Caution),
        PermissionDecision::AllowOnce
    );
    assert_eq!(
        default_permission_decision(RiskTone::Dangerous),
        PermissionDecision::Deny
    );
}

#[test]
fn permission_options_respect_danger_and_project_rule() {
    let caution_no_rule = sample_permission(
        "bash",
        "Bash: cargo build --release",
        "cargo build --release",
        Some(RiskLevel::Confirm),
        None,
    );
    let opts = permission_options(&caution_no_rule);
    assert_eq!(
        opts.iter()
            .map(|o| (o.decision, o.key_digit, o.is_default))
            .collect::<Vec<_>>(),
        vec![
            (PermissionDecision::AllowOnce, 1, true),
            (PermissionDecision::AllowSession, 2, false),
            (PermissionDecision::Deny, 3, false),
        ]
    );

    let caution_with_rule = sample_permission(
        "bash",
        "Bash: cargo test",
        "cargo test",
        Some(RiskLevel::Confirm),
        Some("bash:cargo test *"),
    );
    let opts_rule = permission_options(&caution_with_rule);
    assert_eq!(
        opts_rule
            .iter()
            .map(|o| (o.decision, o.key_digit, o.is_default))
            .collect::<Vec<_>>(),
        vec![
            (PermissionDecision::AllowOnce, 1, true),
            (PermissionDecision::AllowSession, 2, false),
            (PermissionDecision::AllowProject, 3, false),
            (PermissionDecision::Deny, 4, false),
        ]
    );

    let dangerous = sample_permission(
        "bash",
        "Bash: git push --force origin main",
        "git push --force origin main",
        Some(RiskLevel::Catastrophic),
        Some("bash:git push *"),
    );
    let opts_danger = permission_options(&dangerous);
    assert_eq!(
        opts_danger
            .iter()
            .map(|o| (o.decision, o.key_digit, o.is_default))
            .collect::<Vec<_>>(),
        vec![
            (PermissionDecision::Deny, 1, true),
            (PermissionDecision::AllowOnce, 2, false),
        ]
    );
}

#[test]
fn permission_key_mapping_handles_enter_esc_digits_and_shortcuts() {
    let req = sample_permission(
        "bash",
        "Bash: cargo test",
        "cargo test",
        Some(RiskLevel::Confirm),
        Some("bash:cargo test *"),
    );
    let opts = permission_options(&req);

    assert_eq!(
        map_permission_key("enter", None, false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowOnce)
    );
    assert_eq!(
        map_permission_key("escape", None, false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::Deny)
    );
    assert_eq!(
        map_permission_key("1", Some("1"), false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowOnce)
    );
    assert_eq!(
        map_permission_key("2", Some("2"), false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowSession)
    );
    assert_eq!(
        map_permission_key("3", Some("3"), false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowProject)
    );
    assert_eq!(
        map_permission_key("4", Some("4"), false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::Deny)
    );
    assert_eq!(
        map_permission_key("a", Some("a"), false, false, &opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowSession)
    );
    assert_eq!(
        map_permission_key("e", Some("e"), false, false, &opts),
        PermissionKeyAction::Explain
    );
    assert_eq!(
        map_permission_key("n", Some("n"), false, false, &opts),
        PermissionKeyAction::OpenNote
    );

    let dangerous = sample_permission(
        "bash",
        "Bash: rm -rf /",
        "rm -rf /",
        Some(RiskLevel::Catastrophic),
        None,
    );
    let danger_opts = permission_options(&dangerous);
    assert_eq!(
        map_permission_key("enter", None, false, false, &danger_opts),
        PermissionKeyAction::Decide(PermissionDecision::Deny)
    );
    assert_eq!(
        map_permission_key("1", Some("1"), false, false, &danger_opts),
        PermissionKeyAction::Decide(PermissionDecision::Deny)
    );
    assert_eq!(
        map_permission_key("2", Some("2"), false, false, &danger_opts),
        PermissionKeyAction::Decide(PermissionDecision::AllowOnce)
    );
    // Session shortcut 'a' does nothing on dangerous prompts.
    assert_eq!(
        map_permission_key("a", Some("a"), false, false, &danger_opts),
        PermissionKeyAction::None
    );
    // Modifier combos never fire permission shortcuts.
    assert_eq!(
        map_permission_key("1", Some("1"), false, true, &opts),
        PermissionKeyAction::None
    );
}

#[test]
fn parses_edit_diff_and_command_risk_summary() {
    let edit = sample_permission(
        "edit",
        "Edit src/main.rs (outside workspace)",
        "@@ -1,2 +1,2 @@\n-old\n+new\n",
        None,
        None,
    );
    assert_eq!(
        parse_permission_body(&edit),
        PermissionBody::Edit {
            path: "src/main.rs".to_string(),
            patch: "@@ -1,2 +1,2 @@\n-old\n+new\n".to_string(),
        }
    );

    let cmd = sample_permission(
        "bash",
        "Bash: git push --force",
        "git push --force\n\nRisk: rewrites remote history",
        Some(RiskLevel::Catastrophic),
        None,
    );
    assert_eq!(
        parse_permission_body(&cmd),
        PermissionBody::Command {
            command: "git push --force".to_string(),
            risk_summary: Some("rewrites remote history".to_string()),
        }
    );
}

#[test]
fn question_key_mapping_covers_options_and_free_text() {
    assert_eq!(
        map_question_key("1", Some("1"), false, 3, false),
        QuestionKeyAction::SelectOption(0)
    );
    assert_eq!(
        map_question_key("3", Some("3"), false, 3, false),
        QuestionKeyAction::SelectOption(2)
    );
    assert_eq!(
        map_question_key("4", Some("4"), false, 3, false),
        QuestionKeyAction::ActivateFreeText
    );
    assert_eq!(
        map_question_key("5", Some("5"), false, 3, false),
        QuestionKeyAction::None
    );
    assert_eq!(
        map_question_key("0", Some("0"), false, 3, false),
        QuestionKeyAction::None
    );
    assert_eq!(
        map_question_key("space", Some(" "), false, 3, false),
        QuestionKeyAction::None
    );
    assert_eq!(
        map_question_key("space", Some(" "), false, 3, true),
        QuestionKeyAction::ToggleFocused
    );
    assert_eq!(
        map_question_key("up", None, false, 3, false),
        QuestionKeyAction::MoveFocus(-1)
    );
    assert_eq!(
        map_question_key("down", None, false, 3, false),
        QuestionKeyAction::MoveFocus(1)
    );
    assert_eq!(
        map_question_key("enter", None, false, 3, false),
        QuestionKeyAction::SubmitOrNext
    );
    assert_eq!(
        map_question_key("escape", None, false, 3, false),
        QuestionKeyAction::Cancel
    );
}

#[test]
fn question_answer_assembly_handles_single_multi_free_text_and_skip() {
    let q_single = sample_question(false, Some(1));
    let mut draft = QuestionDraft::for_question(&q_single);
    assert_eq!(draft.selected, vec![1]);
    assert!(can_submit_question_step(&draft, 3, false));
    assert_eq!(
        assemble_question_answer(&draft, 3, false),
        QuestionAnswer::choice(1)
    );

    // Switching to free text replaces single-select pick.
    draft.using_free_text = true;
    draft.free_text = "  custom answer  ".to_string();
    assert!(can_submit_question_step(&draft, 3, false));
    assert_eq!(
        assemble_question_answer(&draft, 3, false),
        QuestionAnswer {
            selected: vec![],
            free_text: Some("custom answer".to_string()),
            cancelled: false,
        }
    );

    // Picking an option afterwards clears free-text mode.
    apply_option_pick(&mut draft, 0, 3, false);
    assert!(!draft.using_free_text);
    assert_eq!(
        assemble_question_answer(&draft, 3, false),
        QuestionAnswer::choice(0)
    );

    // Multi-select keeps insertion order, toggles, and combines with free text.
    let q_multi = sample_question(true, Some(1));
    let mut multi_draft = QuestionDraft::for_question(&q_multi);
    assert!(multi_draft.selected.is_empty());
    assert!(!can_submit_question_step(&multi_draft, 3, true));

    apply_option_pick(&mut multi_draft, 2, 3, true);
    apply_option_pick(&mut multi_draft, 0, 3, true);
    multi_draft.free_text = "also support X".to_string();
    assert!(can_submit_question_step(&multi_draft, 3, true));
    assert_eq!(
        assemble_question_answer(&multi_draft, 3, true),
        QuestionAnswer {
            selected: vec![2, 0],
            free_text: Some("also support X".to_string()),
            cancelled: false,
        }
    );

    // Toggling option 2 again removes it.
    apply_option_pick(&mut multi_draft, 2, 3, true);
    assert_eq!(
        assemble_question_answer(&multi_draft, 3, true),
        QuestionAnswer {
            selected: vec![0],
            free_text: Some("also support X".to_string()),
            cancelled: false,
        }
    );

    // Skipping produces cancelled regardless of previous selections.
    multi_draft.skipped = true;
    assert_eq!(
        assemble_question_answer(&multi_draft, 3, true),
        QuestionAnswer::cancelled()
    );
}

#[test]
fn free_text_and_deny_reason_are_trimmed_and_capped() {
    assert_eq!(cap_free_text("   \n\t "), None);
    let over_free = "a".repeat(FREE_TEXT_MAX_CHARS + 50);
    assert_eq!(
        cap_free_text(&over_free).map(|s| s.chars().count()),
        Some(FREE_TEXT_MAX_CHARS)
    );

    assert_eq!(cap_deny_reason("  "), None);
    let over_reason = "b".repeat(REASON_MAX_CHARS + 20);
    assert_eq!(
        cap_deny_reason(&over_reason).map(|s| s.chars().count()),
        Some(REASON_MAX_CHARS)
    );
}
