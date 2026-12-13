use std::path::{Path, PathBuf};

use pled_harness_types::{
    AgentId, Message, ModelRoute, SESSION_SNIPPET_MAX_CHARS, SessionId, SessionMeta,
};

use super::fts_query;
use crate::Store;

fn meta(id: &str, cwd: &str, updated: u64) -> SessionMeta {
    SessionMeta {
        updated_at_ms: updated,
        ..SessionMeta::new(
            SessionId::new(id),
            PathBuf::from(cwd),
            ModelRoute::new("mock", "mock"),
        )
    }
}

async fn seed(store: &Store, id: &str, cwd: &str, texts: &[&str]) {
    store.upsert_session(&meta(id, cwd, 1)).await.unwrap();
    for (seq, text) in texts.iter().enumerate() {
        store
            .append_message(
                &SessionId::new(id),
                &AgentId::main(),
                seq as u64,
                &Message::user(*text),
            )
            .await
            .unwrap();
    }
}

#[test]
fn fts_query_quotes_every_word_as_a_prefix_term() {
    assert_eq!(fts_query("  "), None);
    assert_eq!(
        fts_query("socket race"),
        Some("\"socket\"* \"race\"*".into())
    );
    // FTS5 syntax is plain text once quoted; an inner quote is doubled.
    assert_eq!(
        fts_query("a\"b NEAR -x"),
        Some("\"a\"\"b\"* \"NEAR\"* \"-x\"*".into())
    );
}

#[tokio::test]
async fn one_hit_per_session_with_an_excerpt_and_cwd_scope() {
    let store = Store::open_in_memory().unwrap();
    seed(
        &store,
        "ses_a",
        "/w/a",
        &["we fixed the socket race", "socket again", "unrelated"],
    )
    .await;
    seed(&store, "ses_b", "/w/b", &["the sockets were closed early"]).await;
    seed(&store, "ses_c", "/w/a", &["nothing to see"]).await;

    let hits = store.search_sessions("sock", None, 0).await.unwrap();
    let mut ids: Vec<&str> = hits.iter().map(|h| h.meta.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["ses_a", "ses_b"], "a prefix matches, one row each");
    assert!(
        hits.iter()
            .all(|h| h.snippet.contains(pled_harness_types::SNIPPET_MATCH_START)),
        "{hits:?}"
    );

    let scoped = store
        .search_sessions("sock", Some(Path::new("/w/a")), 0)
        .await
        .unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].meta.id.as_str(), "ses_a");

    let capped = store.search_sessions("sock", None, 1).await.unwrap();
    assert_eq!(capped.len(), 1);

    // Syntax that would break a raw MATCH is just text.
    assert!(
        store
            .search_sessions("\"(NEAR", None, 0)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn excerpts_are_one_bounded_line() {
    let store = Store::open_in_memory().unwrap();
    let long = format!("needle\n{}", "word ".repeat(400));
    seed(&store, "ses_long", "/w", &[&long]).await;
    let hits = store.search_sessions("needle", None, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    let snippet = &hits[0].snippet;
    assert!(!snippet.contains('\n'));
    assert!(snippet.chars().count() <= SESSION_SNIPPET_MAX_CHARS);
}

#[tokio::test]
async fn delete_reports_whether_the_session_existed_and_spares_the_others() {
    let store = Store::open_in_memory().unwrap();
    seed(&store, "ses_gone", "/w", &["shared word"]).await;
    seed(&store, "ses_kept", "/w", &["shared word"]).await;

    assert!(
        store
            .delete_session(&SessionId::new("ses_gone"))
            .await
            .unwrap()
    );
    assert!(
        !store
            .delete_session(&SessionId::new("ses_gone"))
            .await
            .unwrap()
    );

    let hits = store.search_sessions("shared", None, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].meta.id.as_str(), "ses_kept");
    assert!(
        store
            .get_session(&SessionId::new("ses_kept"))
            .await
            .unwrap()
            .is_some()
    );
}

/// A file store searches on its read-only connection, off the writer, and
/// the daemon-side minimum length holds whatever a client sends.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_store_searches_on_the_reader_and_refuses_short_queries() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("pled.db")).unwrap();
    seed(&store, "ses_file", "/w", &["the socket race again"]).await;

    let hits = store.search_sessions("socket", None, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert!(
        store
            .search_sessions("so", None, 0)
            .await
            .unwrap()
            .is_empty()
    );
    store.close().await;
}

#[tokio::test]
async fn a_generated_title_names_only_an_unnamed_session_that_still_exists() {
    let store = Store::open_in_memory().unwrap();
    seed(&store, "ses_t", "/w", &[]).await;
    let id = SessionId::new("ses_t");

    assert!(store.set_generated_title(&id, "first", 5).await.unwrap());
    // Named now: a second title (or one racing a rename) changes nothing.
    assert!(!store.set_generated_title(&id, "second", 6).await.unwrap());
    let meta = store.get_session(&id).await.unwrap().unwrap();
    assert_eq!(meta.name.as_deref(), Some("first"));
    assert_eq!(meta.updated_at_ms, 5);

    // Deleted: the title cannot bring the row back.
    store.delete_session(&id).await.unwrap();
    assert!(!store.set_generated_title(&id, "late", 7).await.unwrap());
    assert!(store.get_session(&id).await.unwrap().is_none());
}
