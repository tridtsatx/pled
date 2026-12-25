use pled_harness_app::state::Connection;
use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::super::sidebar_rows::lineage_tooltip;
use super::connection_label;
use crate::overlays::sessions::SessionEntry;

fn sample_entry(
    id: &str,
    name: Option<&str>,
    parent: Option<&str>,
    branched_from_seq: Option<u64>,
) -> SessionEntry {
    let mut meta = SessionMeta::new(
        SessionId::new(id),
        "/w".into(),
        ModelRoute::new("mock", "m"),
    );
    meta.name = name.map(str::to_owned);
    meta.parent_session = parent.map(SessionId::new);
    meta.branched_from_seq = branched_from_seq;
    SessionEntry::new(meta)
}

#[test]
fn a_remote_window_names_its_host_in_every_link_state() {
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), None),
        "1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), Some("vps")),
        "remote vps · 1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Reconnecting { attempt: 3 }, None, Some("vps")),
        "remote vps · reconnecting #3"
    );
    assert_eq!(
        connection_label(
            &Connection::Disconnected {
                reason: "relay down".to_owned()
            },
            None,
            Some("vps")
        ),
        "remote vps · disconnected"
    );
}

#[test]
fn lineage_tooltip_resolves_parent_title_or_falls_back_to_id() {
    let parent = sample_entry("ses_parent", Some("Main thread"), None, None);
    let cloned = sample_entry("ses_clone", Some("Copy"), Some("ses_parent"), None);
    let branched = sample_entry("ses_branch", Some("Alt"), Some("ses_parent"), Some(5));
    let orphan = sample_entry("ses_orphan", Some("Orphan"), Some("ses_missing"), Some(2));
    let all = vec![
        parent.clone(),
        cloned.clone(),
        branched.clone(),
        orphan.clone(),
    ];

    assert_eq!(lineage_tooltip(&parent, &all), None);
    assert_eq!(
        lineage_tooltip(&cloned, &all).as_deref(),
        Some("Cloned from Main thread")
    );
    assert_eq!(
        lineage_tooltip(&branched, &all).as_deref(),
        Some("Branched from Main thread")
    );
    assert_eq!(
        lineage_tooltip(&orphan, &all).as_deref(),
        Some("Branched from ses_missing")
    );
}
