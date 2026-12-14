use super::diff_placeholder;
use pled_harness_i18n::t;

#[test]
fn the_diff_panel_tells_loading_from_no_changes() {
    let loading = diff_placeholder(false, None);
    let empty = diff_placeholder(true, None);
    assert_eq!(loading, t!("shell-rail-diff-loading"));
    assert_eq!(empty, t!("shell-rail-diff-empty"));
    assert_ne!(loading, empty);
    assert_eq!(
        diff_placeholder(true, Some("not a git worktree")),
        "not a git worktree"
    );
}
