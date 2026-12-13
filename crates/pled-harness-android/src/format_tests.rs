use std::path::{Path, PathBuf};

use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::*;

#[test]
fn relative_time_picks_the_unit() {
    let now = 100 * DAY_MS;
    assert_eq!(relative_time(now, now - 5_000), "just now");
    assert_eq!(relative_time(now, now - 5 * MINUTE_MS), "5 min ago");
    assert_eq!(relative_time(now, now - 3 * HOUR_MS), "3 h ago");
    assert_eq!(relative_time(now, now - DAY_MS - HOUR_MS), "yesterday");
    assert_eq!(relative_time(now, now - 4 * DAY_MS), "4 d ago");
    assert_eq!(relative_time(now, now - 65 * DAY_MS), "2 mo ago");
    // A clock that runs behind the daemon's is not "in the future".
    assert_eq!(relative_time(now, now + HOUR_MS), "just now");
}

#[test]
fn short_path_keeps_two_components() {
    assert_eq!(
        short_path(Path::new("/home/mihai/zed/codeapp")),
        "…/zed/codeapp"
    );
    assert_eq!(short_path(Path::new("/home/mihai")), "/home/mihai");
    assert_eq!(short_path(Path::new("/srv")), "/srv");
    assert_eq!(short_path(Path::new("/")), "/");
}

fn meta(cwd: &str, updated: u64) -> SessionMeta {
    SessionMeta {
        updated_at_ms: updated,
        ..SessionMeta::new(
            SessionId::new(format!("s{updated}")),
            PathBuf::from(cwd),
            ModelRoute::new("mock", "mock-model"),
        )
    }
}

#[test]
fn new_sessions_start_where_the_latest_one_was() {
    let sessions = [meta("/a", 10), meta("/b", 30), meta("/c", 20)];
    assert_eq!(new_session_cwd(&sessions), Some(PathBuf::from("/b")));
    assert_eq!(new_session_cwd(&[]), None);
}

#[test]
fn clip_limits_lines_and_characters() {
    let text = "one\ntwo\nthree\nfour";
    assert_eq!(
        clip(text, 2, 100),
        Clip {
            text: "one\ntwo",
            hidden_lines: 2
        }
    );
    assert_eq!(
        clip(text, 10, 100),
        Clip {
            text,
            hidden_lines: 0
        }
    );
    assert_eq!(
        clip("héllo wörld", 5, 4),
        Clip {
            text: "héll",
            hidden_lines: 1
        }
    );
    // Exactly at the limit nothing is hidden.
    assert_eq!(clip("abcd", 5, 4).hidden_lines, 0);
}

#[test]
fn keep_tail_cuts_on_a_character_boundary() {
    let mut text = "ααααββ".to_string();
    keep_tail(&mut text, 3);
    assert_eq!(text, "αββ");
    keep_tail(&mut text, 10);
    assert_eq!(text, "αββ");
}
