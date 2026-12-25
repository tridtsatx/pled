//! The picker's first answer for a loop transport: static models without
//! spawning the CLI, and the persisted catalog hydrating a restarted provider.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use pled_harness_transport::{
    ANTIGRAVITY_ID, CLAUDE_ID, LoopTransport, SessionSpec, TransportError, TransportModel,
    TransportSession, TransportStatus,
};
use pled_harness_types::Effort;

use super::TransportProvider;
use crate::Provider;

struct Stub {
    id: &'static str,
    statics: Vec<TransportModel>,
    status_calls: AtomicUsize,
    model_calls: AtomicUsize,
}

fn tm(id: &str) -> TransportModel {
    TransportModel {
        id: id.to_string(),
        display_name: id.to_string(),
        efforts: vec![Effort::Low, Effort::High],
        default_effort: Some(Effort::High),
        context_window: Some(1_000_000),
    }
}

#[async_trait]
impl LoopTransport for Stub {
    fn id(&self) -> &str {
        self.id
    }

    async fn status(&self) -> TransportStatus {
        self.status_calls.fetch_add(1, Ordering::SeqCst);
        TransportStatus {
            installed: true,
            version: None,
            signed_in: Some(true),
            detail: String::new(),
            login_hint: String::new(),
        }
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        self.model_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.statics.clone())
    }

    fn static_models(&self) -> Vec<TransportModel> {
        self.statics.clone()
    }

    async fn open(&self, _spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        Err(TransportError::Unsupported("stub"))
    }
}

fn stub(id: &'static str, statics: Vec<TransportModel>) -> Arc<Stub> {
    Arc::new(Stub {
        id,
        statics,
        status_calls: AtomicUsize::new(0),
        model_calls: AtomicUsize::new(0),
    })
}

#[test]
fn fallback_is_the_static_list_and_never_touches_the_cli() {
    let transport = stub(CLAUDE_ID, vec![tm("opus"), tm("sonnet")]);
    let provider = TransportProvider::new(transport.clone());
    let shown: Vec<_> = provider
        .fallback_models()
        .into_iter()
        .map(|m| m.route.model)
        .collect();
    assert_eq!(shown, ["opus", "sonnet"], "transport order");
    assert_eq!(transport.status_calls.load(Ordering::SeqCst), 0);
    assert_eq!(transport.model_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_cli_only_it_can_enumerate_has_no_fallback_until_something_is_cached() {
    let provider = TransportProvider::new(stub(ANTIGRAVITY_ID, Vec::new()));
    assert!(provider.fallback_models().is_empty());
}

#[tokio::test]
async fn restore_catalog_hydrates_the_fallback_and_model_metadata() {
    let source = TransportProvider::new(stub(ANTIGRAVITY_ID, vec![tm("gemini-neon")]));
    let persisted = source.list_models().await.expect("list");

    // A restarted provider: nothing listed yet, then the disk copy is restored.
    let restarted = TransportProvider::new(stub(ANTIGRAVITY_ID, Vec::new()));
    assert!(restarted.fallback_models().is_empty());
    restarted.restore_catalog(&persisted);
    let shown = restarted.fallback_models();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].route.model, "gemini-neon");
    assert_eq!(
        restarted.model_info("gemini-neon").context_window,
        Some(1_000_000)
    );
}

#[tokio::test]
async fn restore_does_not_replace_a_list_the_provider_fetched_itself() {
    let provider = TransportProvider::new(stub(CLAUDE_ID, vec![tm("opus")]));
    provider.list_models().await.expect("list");
    let old = TransportModel {
        display_name: "Restored Old".to_string(),
        ..tm("old")
    };
    let stale = vec![TransportProvider::model_from_transport(CLAUDE_ID, &old)];
    provider.restore_catalog(&stale);
    assert_ne!(provider.model_info("old").display_name, "Restored Old");
}
