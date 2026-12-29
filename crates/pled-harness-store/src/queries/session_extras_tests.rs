use pled_harness_types::{FusionPick, ModelRoute};

use super::SessionExtras;

fn pick() -> FusionPick {
    FusionPick {
        lead: ModelRoute::new("devin", "claude-opus-5"),
        sidekick: ModelRoute::new("devin", "swe-2"),
    }
}

#[test]
fn a_row_written_before_fusion_existed_has_no_extras() {
    // `meta_json` was always NULL until Fusion started using it.
    assert!(SessionExtras::from_json(None).fusion.is_none());
    // A document without the key, as a future writer of another key would leave it.
    assert!(SessionExtras::from_json(Some("{}")).fusion.is_none());
    assert!(
        SessionExtras::from_json(Some(r#"{"other":1}"#))
            .fusion
            .is_none()
    );
}

#[test]
fn nothing_to_store_is_sql_null() {
    assert_eq!(SessionExtras::default().to_json(), None);
}

#[test]
fn the_pair_round_trips_through_the_document() {
    let extras = SessionExtras {
        fusion: Some(pick()),
        ..SessionExtras::default()
    };
    let json = extras.to_json().expect("a pair is stored");
    assert_eq!(SessionExtras::from_json(Some(&json)).fusion, Some(pick()));
}

#[test]
fn a_damaged_document_reads_as_empty_instead_of_losing_the_row() {
    assert!(SessionExtras::from_json(Some("{not json")).fusion.is_none());
    // A pair with a missing half is damaged too, not half a pair.
    let half = r#"{"fusion":{"lead":{"provider":"devin","model":"m"}}}"#;
    assert!(SessionExtras::from_json(Some(half)).fusion.is_none());
}

#[test]
fn attached_paths_are_stored_alone_and_beside_a_pair() {
    let attached = SessionExtras {
        attached: vec!["/srv/inbox".to_owned(), "/home/u/a.pdf".to_owned()],
        ..SessionExtras::default()
    };
    let json = attached.to_json().expect("attached paths are stored");
    let back = SessionExtras::from_json(Some(&json));
    assert_eq!(back.attached, attached.attached);
    assert!(back.fusion.is_none());

    let both = SessionExtras {
        fusion: Some(pick()),
        attached: vec!["/x".to_owned()],
        ..SessionExtras::default()
    };
    let back = SessionExtras::from_json(both.to_json().as_deref());
    assert_eq!(back.fusion, Some(pick()));
    assert_eq!(back.attached, vec!["/x".to_owned()]);
    // A row from before the key existed has none.
    assert!(SessionExtras::from_json(Some("{}")).attached.is_empty());
}

#[tokio::test]
async fn a_stored_session_keeps_what_was_attached_to_it() {
    use pled_harness_types::{SessionId, SessionMeta};

    let store = crate::Store::open_in_memory().expect("store");
    let mut meta = SessionMeta::new(
        SessionId::new("ses_attached"),
        std::path::PathBuf::from("/work"),
        ModelRoute::new("mock", "m"),
    );
    meta.attached = vec!["/srv/inbox".to_owned()];
    store.upsert_session(&meta).await.expect("save");

    let loaded = store
        .get_session(&meta.id)
        .await
        .expect("load")
        .expect("there");
    assert_eq!(loaded.attached, vec!["/srv/inbox".to_owned()]);

    // Never sent to a client: the wire form leaves it out.
    let wire = serde_json::to_value(&loaded).expect("json");
    assert!(wire.get("attached").is_none(), "{wire}");
}

#[tokio::test]
async fn a_stored_session_keeps_auto_effort_and_update_message_json_works() {
    use pled_harness_types::{
        AgentId, AutoEffortMode, Effort, EffortUpdate, Message, SessionId, SessionMeta,
    };

    let store = crate::Store::open_in_memory().expect("store");
    let mut meta = SessionMeta::new(
        SessionId::new("ses_auto_effort"),
        std::path::PathBuf::from("/work"),
        ModelRoute::new("anthropic", "claude-opus-5"),
    );
    meta.auto_effort = AutoEffortMode::Decider;
    store.upsert_session(&meta).await.expect("save");

    let loaded = store
        .get_session(&meta.id)
        .await
        .expect("load")
        .expect("there");
    assert_eq!(loaded.auto_effort, AutoEffortMode::Decider);

    let mut msg = Message::user("hello world");
    store
        .append_message(&meta.id, &AgentId::main(), 0, &msg)
        .await
        .expect("append");
    msg.meta.effort_before = Some(EffortUpdate {
        from: Effort::Medium,
        to: Effort::High,
    });
    store
        .update_message_json(&meta.id, &AgentId::main(), 0, std::sync::Arc::new(msg))
        .await
        .expect("update_message_json");

    let rows = store
        .load_messages(&meta.id, &AgentId::main())
        .await
        .expect("load messages");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].message.meta.effort_before,
        Some(EffortUpdate {
            from: Effort::Medium,
            to: Effort::High,
        })
    );
}
