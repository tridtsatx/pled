use pled_harness_provider::mock::MockResponse;
use pled_harness_provider::{MockProvider, ProviderError};
use pled_harness_types::Message;

use super::*;

fn probe() -> Probe {
    Probe {
        system: "s".into(),
        messages: vec![Message::user("hello")],
        effort: None,
        max_output_tokens: 16,
        cache_key: "k".into(),
    }
}

#[tokio::test]
async fn a_provider_stream_becomes_a_reading() {
    let mock = Arc::new(MockProvider::new("mock"));
    mock.push(MockResponse::ReasoningThenText {
        reasoning: "think".into(),
        text: "OK".into(),
    });
    let target = ProviderTarget::new(mock.clone(), "m");
    let reading = target.send(&probe()).await.unwrap();
    assert_eq!(reading.text, "OK");
    assert_eq!(reading.reasoning.unwrap().text, "think");
    assert_eq!(reading.usage.input_tokens, 100);
    assert!(reading.ttft_ms.is_some());
    assert_eq!(target.label(), "mock/m");
    // What went out: the probe's system prompt, history, output cap and cache key.
    let sent = mock.requests();
    assert_eq!(sent[0].system_static, "s");
    assert_eq!(sent[0].max_output_tokens, Some(16));
    assert_eq!(sent[0].cache_key.as_deref(), Some("k"));
}

#[test]
fn client_errors_are_a_rejection_everything_else_a_failure() {
    let http = |status| ProviderError::Http {
        status,
        message: "no".into(),
    };
    assert!(matches!(
        SendError::from_provider(&http(400)),
        SendError::Rejected { status: 400, .. }
    ));
    assert!(matches!(
        SendError::from_provider(&http(429)),
        SendError::Failed(_)
    ));
    assert!(matches!(
        SendError::from_provider(&http(503)),
        SendError::Failed(_)
    ));
    assert!(matches!(
        SendError::from_provider(&ProviderError::Transport("x".into())),
        SendError::Failed(_)
    ));
}

#[test]
fn an_error_text_is_clipped_and_stripped_of_keys() {
    let long = format!("authorization: Bearer sk-secret-value {}", "x".repeat(1000));
    let SendError::Failed(text) = SendError::from_provider(&ProviderError::Transport(long)) else {
        panic!("a failure");
    };
    assert!(!text.contains("sk-secret-value"), "{text}");
    assert!(text.chars().count() <= MAX_ERROR_CHARS + 1);
}
