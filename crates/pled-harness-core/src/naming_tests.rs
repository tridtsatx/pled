use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_provider::TransportProvider;
use pled_harness_provider::mock::MockResponse;
use pled_harness_transport::{
    LoopTransport, SessionSpec, TransportError, TransportModel, TransportSession, TransportStatus,
};
use pled_harness_types::{ModelFlags, SessionId};
use tokio_util::sync::CancellationToken;

use super::{begin_title, generate_title, title_from_prompt};
use crate::session::session_tests::setup_test_session_with;

struct StubLoopTransport {
    id: &'static str,
}

#[async_trait]
impl LoopTransport for StubLoopTransport {
    fn id(&self) -> &str {
        self.id
    }

    async fn status(&self) -> TransportStatus {
        TransportStatus {
            installed: true,
            version: Some("1.0.0".to_string()),
            signed_in: Some(true),
            detail: "stub".to_string(),
            login_hint: "stub".to_string(),
        }
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        Ok(Vec::new())
    }

    async fn open(&self, _spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        Err(TransportError::Unsupported("stub"))
    }
}

#[test]
fn second_claim_is_refused_until_the_guard_drops() {
    let sid = SessionId::generate();
    let first = begin_title(&sid);
    assert!(first.is_some());
    assert!(begin_title(&sid).is_none(), "request already in flight");
    assert!(
        begin_title(&SessionId::generate()).is_some(),
        "other sessions unaffected"
    );
    drop(first);
    assert!(begin_title(&sid).is_some(), "released after completion");
}

#[test]
fn title_from_prompt_trims_to_a_few_words_and_caps_length() {
    assert_eq!(title_from_prompt("   \n  \t "), None);
    assert_eq!(
        title_from_prompt("Fix the auth bug in login.rs when the token expires."),
        Some("Fix the auth bug in login.rs".to_string())
    );
    assert_eq!(
        title_from_prompt("# Explain governor slots\n\nHere is a long second paragraph."),
        Some("Explain governor slots".to_string())
    );
    let long_word = "x".repeat(70);
    let truncated = title_from_prompt(&long_word).expect("long single token");
    assert_eq!(truncated.chars().count(), 48);
}

#[tokio::test]
async fn loop_transport_uses_configured_api_title_model_when_usable() {
    let loop_provider: Arc<dyn pled_harness_provider::Provider> =
        Arc::new(TransportProvider::new(Arc::new(StubLoopTransport {
            id: "claude-sub",
        })));
    let (core, api_provider, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.session.title_model = Some("mock/gpt-4o-mini".into());
    })
    .await;
    let session = core.session(&id).unwrap();
    api_provider.push(MockResponse::Text(
        "\"Fix Login Token Refresh\"".to_string(),
    ));

    let title = generate_title(
        &session,
        &CancellationToken::new(),
        loop_provider.as_ref(),
        "claude-sonnet",
        "Investigate why login fails on refresh",
        "Found the root cause in token.rs",
    )
    .await;

    assert_eq!(title, Some("Fix Login Token Refresh".to_string()));
    let captured = api_provider.requests();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].model, "gpt-4o-mini");
}

#[tokio::test]
async fn loop_transport_falls_back_to_prompt_title_without_usable_api_model() {
    let loop_provider: Arc<dyn pled_harness_provider::Provider> =
        Arc::new(TransportProvider::new(Arc::new(StubLoopTransport {
            id: "antigravity",
        })));
    let (core, _, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let title = generate_title(
        &session,
        &CancellationToken::new(),
        loop_provider.as_ref(),
        "gemini-4",
        "Refactor the session title naming helper in core",
        "Done!",
    )
    .await;
    assert_eq!(
        title,
        Some("Refactor the session title naming helper".to_string())
    );

    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.session.title_model = Some("mock/unusable".into());
    })
    .await;
    mock.push(MockResponse::Error("unavailable".into()));
    let title_from_unusable = generate_title(
        &core.session(&id).unwrap(),
        &CancellationToken::new(),
        loop_provider.as_ref(),
        "gemini-4",
        "Debug rate limit backoff cancellation",
        "Fixed it",
    )
    .await;
    assert_eq!(
        title_from_unusable,
        Some("Debug rate limit backoff cancellation".to_string())
    );
}

#[tokio::test]
async fn session_zdr_checks_both_the_explicit_title_and_the_active_fallback() {
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.session.title_model = Some("mock/title".into());
    })
    .await;
    let session = core.session(&id).unwrap();
    session.meta.write().unwrap().zdr = true;
    mock.push(MockResponse::Text("Allowed fallback".into()));
    let cancel = CancellationToken::new();
    let _ = generate_title(
        &session,
        &cancel,
        mock.as_ref(),
        "mock-model",
        "private",
        "answer",
    )
    .await;
    assert!(
        mock.requests().is_empty(),
        "neither route may receive history"
    );
    session
        .set_model_flags(
            "mock/mock-model".into(),
            ModelFlags {
                zdr_capable: true,
                ..Default::default()
            },
        )
        .unwrap();
    // The turn's provider handle can be stale by the time the title task runs.
    let stale = pled_harness_provider::MockProvider::new("mock");
    let title = generate_title(&session, &cancel, &stale, "mock-model", "private", "answer").await;
    assert_eq!(title.as_deref(), Some("Allowed fallback"));
    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].model, "mock-model");
    assert_eq!(
        session
            .store
            .usage_with_requests(&session.id)
            .await
            .unwrap()
            .1,
        1
    );
}

#[tokio::test]
async fn closing_drains_a_pending_title_before_resume_without_waiting_for_the_provider() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    {
        let mut meta = session.meta.write().unwrap();
        meta.name = None;
        meta.first_prompt = Some("private".into());
    }
    mock.push(MockResponse::Gated {
        text: "pending title".into(),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
    });
    let provider: Arc<dyn pled_harness_provider::Provider> = mock.clone();
    super::maybe_spawn_title(
        &session,
        &session.main_agent().unwrap(),
        &provider,
        "mock-model",
        "answer",
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while mock.pending() != 0 {
            tokio::task::yield_now().await;
        }
        core.close_session(&id).await;
    })
    .await
    .unwrap();
    assert!(
        begin_title(&id).is_some(),
        "no old title may settle after close"
    );
    assert_eq!(session.store.usage_totals(&id).await.unwrap().turns, 0);
    assert!(session.meta().name.is_none());
}
