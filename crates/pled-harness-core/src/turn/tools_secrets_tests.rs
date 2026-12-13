//! A configured API key that a tool prints never reaches history (what the
//! model is sent), the store or the clients: the label stands in its place.

use std::sync::Arc;

use pled_harness_tools::builtin::bash::BashTool;
use pled_harness_types::{CallId, Config, Event, ProviderConfig, TranscriptKind};
use tokio_util::sync::CancellationToken;

use super::execute_tool_calls;
use super::tools_tests::{test_session_with_plugins, tool_results};
use crate::turn::stream::PendingToolCall;

const KEY: &str = "sk-bubna-test-0123456789abcdef";
const LABEL: &str = "[redacted: bubna api key]";

fn bash(id: &str, command: &str) -> PendingToolCall {
    PendingToolCall {
        call_id: CallId::new(format!("call-{id}")),
        name: "bash".to_string(),
        input: serde_json::json!({"command": command, "intent": id}),
        parse_err: None,
        item_seq: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configured_api_key_is_stored_emitted_and_sent_as_its_label() {
    let mut config = Config::default();
    config.providers.insert(
        "bubna".to_string(),
        ProviderConfig {
            base_url: "https://bubna.invalid/v1".to_string(),
            api_key: Some(KEY.to_string()),
            ..ProviderConfig::default()
        },
    );
    let (temp, session, agent) = test_session_with_plugins(
        config.clone(),
        Arc::new(BashTool::default()),
        pled_harness_plugin::PluginHost::new(),
    );
    session.store.upsert_session(&session.meta()).await.unwrap();
    let auth = pled_harness_auth::store::AuthStore::new_empty(temp.path().join("auth.json"));
    session
        .tasks
        .redactor()
        .set(crate::secrets::secret_set(&config, &auth));
    std::fs::write(
        temp.path().join("providers.toml"),
        format!("[providers.bubna]\napi_key = \"{KEY}\"\n"),
    )
    .unwrap();
    let mut events = session.events.subscribe();

    // The first runs in-process, the second through a real shell and the
    // task manager.
    execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        vec![
            bash("in-process", "cat providers.toml"),
            bash("shell", "cat providers.toml && echo done"),
        ],
    )
    .await;

    let results = tool_results(&agent);
    assert_eq!(results.len(), 2, "{results:?}");
    for result in &results {
        assert!(!result.contains(KEY), "sent to the model: {result:?}");
        assert!(
            result.contains(&format!("api_key = \"{LABEL}\"")),
            "{result:?}"
        );
    }

    let rows = session
        .store
        .load_messages(&session.id, &agent.id())
        .await
        .unwrap();
    let stored =
        serde_json::to_string(&rows.iter().map(|r| &r.message).collect::<Vec<_>>()).unwrap();
    assert!(!stored.contains(KEY), "stored: {stored}");
    assert!(stored.contains(LABEL), "stored: {stored}");
    // The full-text index holds no piece of the key either.
    let hits = session.store.search("0123456789abcdef", 10).await.unwrap();
    assert!(hits.is_empty(), "indexed: {hits:?}");

    let mut labelled_cells = 0;
    while let Ok((_, event)) = events.try_recv() {
        let json = serde_json::to_string(&event).unwrap();
        assert!(!json.contains(KEY), "emitted: {json}");
        if let Event::ItemUpdated(item) = &event
            && let TranscriptKind::ToolCall { preview, .. } = &item.kind
            && preview.contains(LABEL)
        {
            labelled_cells += 1;
        }
    }
    assert!(labelled_cells > 0, "no tool cell showed the label");
}
