use pled_harness_config::Paths;
use tempfile::tempdir;

use super::{
    EvictionNotice, EvictionNoticeState, format_eviction_message, load_eviction_notice_dismissed,
    save_eviction_notice_dismissed,
};

#[test]
fn eviction_notice_shows_once_per_run_and_persists_when_dismissed() {
    let mut state = EvictionNoticeState::new(false);
    assert!(!state.is_persisted_dismissed());
    assert!(!state.has_shown_this_run());

    // First eviction triggers dialog.
    let first = state.on_evicted("claude-sub".to_owned(), 2);
    assert_eq!(
        first,
        Some(EvictionNotice {
            provider: "claude-sub".to_owned(),
            cap: 2,
        })
    );
    assert!(state.has_shown_this_run());

    // Second eviction in same run shows nothing.
    assert_eq!(state.on_evicted("claude-sub".to_owned(), 2), None);

    // Dismissing without checking "Don't show again" does not persist.
    assert!(!state.dismiss(false));
    assert!(!state.is_persisted_dismissed());

    // Dismissing with "Don't show again" marks persisted flag and requests save once.
    assert!(state.dismiss(true));
    assert!(state.is_persisted_dismissed());
    assert!(!state.dismiss(true));
}

#[test]
fn eviction_notice_stays_suppressed_when_persisted_flag_is_set() {
    let mut state = EvictionNoticeState::new(true);
    assert_eq!(state.on_evicted("claude-sub".to_owned(), 3), None);
    assert!(!state.has_shown_this_run());
}

#[test]
fn eviction_message_matches_spec_wording() {
    assert_eq!(
        format_eviction_message("claude-sub", 2),
        "Pled Harness keeps at most 2 Claude Code processes running. The least recently used idle \
         session was paused; it resumes automatically on its next message. Change the limit in \
         Settings › Providers."
    );
}

#[test]
fn eviction_flag_persists_and_reloads_from_gui_prefs_file() {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    assert!(!load_eviction_notice_dismissed(&paths));

    save_eviction_notice_dismissed(&paths, true).expect("save dismissed flag");
    assert!(load_eviction_notice_dismissed(&paths));

    save_eviction_notice_dismissed(&paths, false).expect("reset dismissed flag");
    assert!(!load_eviction_notice_dismissed(&paths));
}
