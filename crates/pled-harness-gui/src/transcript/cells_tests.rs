use super::{can_branch_assistant, can_branch_user, single_line_label};

#[test]
fn single_line_label_collapses_multiline_and_trims_blanks() {
    assert_eq!(single_line_label("cargo test"), "cargo test");
    assert_eq!(single_line_label("  set -e\ncargo test"), "set -e …");
    assert_eq!(single_line_label("\n\n  only\r\n\n"), "only");
    assert_eq!(single_line_label("first\r\nsecond\r\nthird"), "first …");
    assert_eq!(single_line_label("   \n\t  "), "");
    assert_eq!(single_line_label(""), "");
}

#[test]
fn branch_eligibility_requires_persisted_ids_and_completed_assistant_cells() {
    let persisted = (1u64 << 48) + 2 * (2 * (1 << 16)) + (1 << 16);
    let gap_slot = (1u64 << 48) + 2 * (2 * (1 << 16));
    let client_id = (1u64 << 63) | 9;

    assert!(can_branch_user(persisted));
    assert!(!can_branch_user(gap_slot));
    assert!(!can_branch_user(client_id));
    assert!(!can_branch_user(42));

    assert!(can_branch_assistant(persisted, true));
    assert!(!can_branch_assistant(persisted, false));
    assert!(!can_branch_assistant(gap_slot, true));
    assert!(!can_branch_assistant(client_id, true));
}
