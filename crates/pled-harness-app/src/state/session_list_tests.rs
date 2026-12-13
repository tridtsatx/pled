use std::path::PathBuf;

use pled_harness_types::{ModelRoute, SessionCursor, SessionId, SessionMeta, SessionSearchHit};

use super::*;

fn meta(id: &str, updated: u64) -> SessionMeta {
    SessionMeta {
        updated_at_ms: updated,
        ..SessionMeta::new(
            SessionId::new(id),
            PathBuf::from("/w"),
            ModelRoute::new("p", "m"),
        )
    }
}

fn cursor(id: &str, updated: u64) -> SessionCursor {
    SessionCursor {
        updated_at_ms: updated,
        id: SessionId::new(id),
    }
}

fn ids(rows: &[SessionMeta]) -> Vec<&str> {
    rows.iter().map(|s| s.id.as_str()).collect()
}

fn here() -> Option<PathBuf> {
    Some(PathBuf::from("/w"))
}

#[test]
fn pages_append_only_onto_the_list_they_continue() {
    let mut list = SessionList::default();
    // Nothing asked for yet: an attach refresh does not fill the level.
    list.apply_page(vec![meta("x", 1)], None, None, None);
    assert!(list.rows.is_empty());
    assert!(!list.holds(None));

    list.asked(here());
    list.apply_page(
        vec![meta("a", 3), meta("b", 2)],
        here(),
        None,
        Some(cursor("b", 2)),
    );
    assert!(list.holds(here().as_deref()));
    assert_eq!(list.next, Some(cursor("b", 2)));

    // A page of another scope, or after another cursor, is not ours; nor
    // is a late first page of a scope the level no longer asks for.
    list.apply_page(vec![meta("x", 1)], None, Some(cursor("b", 2)), None);
    list.apply_page(vec![meta("y", 1)], here(), Some(cursor("zz", 9)), None);
    list.apply_page(vec![meta("late", 9)], None, None, None);
    assert_eq!(ids(&list.rows), ["a", "b"]);

    // The continuation appends (a repeated row once) and ends the paging.
    list.apply_page(
        vec![meta("b", 2), meta("c", 1)],
        here(),
        Some(cursor("b", 2)),
        None,
    );
    assert_eq!(ids(&list.rows), ["a", "b", "c"]);
    assert_eq!(list.next, None);

    // The tab switch's first page replaces everything.
    list.asked(None);
    list.apply_page(vec![meta("z", 9)], None, None, None);
    assert_eq!(ids(&list.rows), ["z"]);
    assert!(list.holds(None));
}

#[test]
fn paging_stops_at_the_cap() {
    let mut list = SessionList::default();
    list.asked(None);
    let page: Vec<SessionMeta> = (0..MAX_LOADED + 5)
        .map(|i| meta(&format!("s{i}"), 1))
        .collect();
    list.apply_page(page, None, None, Some(cursor("s9", 1)));
    assert_eq!(list.rows.len(), MAX_LOADED);
    assert_eq!(list.next, None, "no more row past the cap");
}

#[test]
fn one_search_in_flight_and_the_latest_query_follows_its_answer() {
    let mut search = SessionSearch::default();
    assert_eq!(search.want("so", None), None, "too short");
    assert_eq!(search.want(" soc ", None), Some(("soc".into(), None)));
    // Typing on while "soc" is out sends nothing yet.
    assert_eq!(search.want("sock", None), None);
    assert_eq!(search.want("socke", None), None);

    let hit = SessionSearchHit {
        meta: meta("a", 1),
        snippet: "the \u{1}socket\u{2} race".into(),
    };
    assert!(search.apply("soc".into(), None, vec![hit.clone()], None));
    assert_eq!(search.query(), "soc");
    // The answer frees the slot: the latest query goes out, once.
    assert_eq!(search.want("socke", None), Some(("socke".into(), None)));
    assert_eq!(search.want("socke", None), None);

    // A failed answer frees it too and says why.
    assert!(search.apply("socke".into(), None, Vec::new(), Some("too slow".into())));
    assert_eq!(search.failed.as_deref(), Some("too slow"));
    assert!(search.hits.is_empty());

    // Backing under the threshold forgets everything; an answer still on
    // its way then lands on nothing.
    assert_eq!(search.want("so", None), None);
    assert!(!search.apply("socke".into(), None, vec![hit], None));
    assert!(search.hits.is_empty());
    assert_eq!(search.want("sock", None), Some(("sock".into(), None)));
}

#[test]
fn delete_and_rename_reach_every_held_copy() {
    let mut list = SessionList::default();
    let mut global = vec![meta("a", 2), meta("b", 1)];
    list.rows = vec![meta("a", 2)];
    list.search.want("word", None);
    list.search.apply(
        "word".into(),
        None,
        vec![SessionSearchHit {
            meta: meta("a", 2),
            snippet: String::new(),
        }],
        None,
    );
    let mut renamed = meta("a", 2);
    renamed.name = Some("socket race".into());
    list.replace(&mut global, &renamed);
    assert_eq!(global[0].name.as_deref(), Some("socket race"));
    assert_eq!(list.rows[0].name.as_deref(), Some("socket race"));
    assert_eq!(
        list.search.hits[0].meta.name.as_deref(),
        Some("socket race")
    );

    list.confirm_delete = Some(SessionId::new("a"));
    list.remove(&mut global, &SessionId::new("a"));
    assert_eq!(ids(&global), ["b"]);
    assert!(list.rows.is_empty());
    assert!(list.search.hits.is_empty());
    assert_eq!(list.confirm_delete, None);
}

#[test]
fn plain_snippet_drops_only_the_match_markers() {
    assert_eq!(
        plain_snippet("we fixed \u{1}a[0]\u{2} in the \u{1}socket\u{2}"),
        "we fixed a[0] in the socket"
    );
}

fn refusal(id: &str, why: &str) -> BulkSessionFailure {
    BulkSessionFailure {
        session: SessionId::new(id),
        message: why.to_string(),
    }
}

#[test]
fn a_bulk_summary_is_one_line_per_outcome() {
    use BulkSessionOp::{Archive, Delete};

    assert_eq!(
        bulk_summary(Archive, 3, &[]),
        (ToastLevel::Success, "archived 3 sessions".to_string())
    );
    assert_eq!(
        bulk_summary(Delete, 1, &[]),
        (ToastLevel::Success, "deleted 1 session".to_string())
    );
    let busy = [
        refusal("a", "session a is open in a client"),
        refusal("b", "x"),
    ];
    assert_eq!(
        bulk_summary(Delete, 2, &busy),
        (
            ToastLevel::Warn,
            "deleted 2 sessions, 2 failed: session a is open in a client".to_string()
        )
    );
    assert_eq!(
        bulk_summary(Archive, 0, &busy[..1]),
        (
            ToastLevel::Error,
            "could not archive 1 session: session a is open in a client".to_string()
        )
    );
}
