use super::*;
use futures::StreamExt;
use pled_harness_types::{ModelTier, StreamEvent};

#[test]
fn invalid_mock_scripts_explain_what_to_fix() {
    for (source, expected) in [
        ("repeet = true", "repeet"),
        ("[[models]]\nid='a'\nwindow=42", "window"),
        ("[[responses]]\nkind='photo'", "photo"),
        ("[[responses]]\nkind='text'\ntext='ok'\ndelay=3", "delay"),
        (
            "[[responses]]\nkind='tool_calls'\ncalls=[{name='read',input='{'}]",
            "JSON",
        ),
        ("[[responses]]\nkind='tool_calls'\ncalls=[]", "calls"),
        ("[[models]]\nid='fusion'", "fusion"),
        (
            "[[models]]\nid='a'\n[[models]]\nid='a'\n[[responses]]\nkind='text'\ntext='ok'",
            "duplicate",
        ),
        ("[long]\nmessages=4", "messages"),
        ("[long]\nmessages=3\nextra=true", "extra"),
        ("repeat=true\n[long]\nmessages=3", "repeat"),
    ] {
        let error = ProviderRegistry::from_mock_script(source).err().unwrap();
        assert!(error.to_string().contains(expected), "{source}: {error}");
    }
}

fn request(model: &str) -> CompletionRequest {
    CompletionRequest {
        model: model.into(),
        system_static: String::new(),
        system_dynamic: String::new(),
        messages: vec![],
        tools: vec![],
        effort: None,
        max_output_tokens: None,
        cache_key: Some("session:main".into()),
        cache_breakpoints: vec![],
        history_cut_at: None,
        wait_observer: Default::default(),
    }
}

#[tokio::test]
async fn mock_routes_keep_independent_cycles_and_pinned_catalog_metadata() {
    let registry = ProviderRegistry::from_mock_script(
        r#"
repeat = true
[[responses]]
kind = 'text'
text = 'first'
[[responses]]
kind = 'slow'
text = 'second'
delay_ms = 0
[[models]]
id = 'a'
tier = 'frontier'
context_window = 345678
[[models]]
id = 'b'
[[models.responses]]
kind = 'text'
text = 'private'
[[models]]
provider = 'other'
id = 'a'
"#,
    )
    .unwrap();
    let route = ModelRoute::new("mock", "a");
    assert_eq!(registry.default_route(), Some(route.clone()));
    assert_eq!(registry.context_window(&route), Some(345678));
    assert_eq!(registry.model_tier(&route), Some(ModelTier::Frontier));
    for (id, model, expected) in [
        ("mock", "a", "first"),
        ("mock", "b", "private"),
        ("other", "a", "first"),
        ("mock", "a", "second"),
        ("mock", "a", "first"),
    ] {
        let mut stream = registry
            .get(id)
            .unwrap()
            .complete(request(model))
            .await
            .unwrap();
        let mut text = String::new();
        while let Some(event) = stream.next().await {
            if let StreamEvent::TextDelta { text: part } = event.unwrap() {
                text.push_str(&part);
            }
        }
        assert_eq!(text, expected);
    }
}

#[test]
fn mock_long_session_example_finishes_on_the_documented_turn() {
    let source = include_str!("../../../../docs/testing/mock/long-session.toml");
    let file: Script = toml::from_str(source).unwrap();
    let mut prompts = 0;
    let mut results = 0;
    for response in file.long.unwrap().responses().unwrap() {
        match response {
            Response::ToolCalls { calls, .. } => results += calls.len(),
            Response::Text { .. } | Response::ReasoningThenText { .. } => prompts += 1,
            Response::Error { .. } | Response::Slow { .. } => panic!("unexpected long response"),
        }
    }
    assert_eq!((prompts, results), (395, 39));
}
