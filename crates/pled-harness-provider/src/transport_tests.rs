use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use pled_harness_transport::{
    ANTIGRAVITY_ID, CLAUDE_ID, LoopTransport, SessionSpec, TransportError, TransportModel,
    TransportSession, TransportStatus,
};
use pled_harness_types::Effort;

use super::TransportProvider;
use crate::{CompletionRequest, Provider, ProviderError};

struct StubTransport {
    id: String,
    installed: bool,
    models: Vec<TransportModel>,
    model_calls: AtomicUsize,
}

#[async_trait]
impl LoopTransport for StubTransport {
    fn id(&self) -> &str {
        &self.id
    }

    async fn status(&self) -> TransportStatus {
        TransportStatus {
            installed: self.installed,
            version: self.installed.then(|| "1.0.0".to_string()),
            signed_in: Some(self.installed),
            detail: "stub".to_string(),
            login_hint: "stub login".to_string(),
        }
    }

    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        self.model_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.models.clone())
    }

    async fn open(&self, _spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        Err(TransportError::Unsupported("stub"))
    }
}

#[tokio::test]
async fn complete_returns_clear_config_error() {
    let transport = Arc::new(StubTransport {
        id: CLAUDE_ID.to_string(),
        installed: true,
        models: vec![],
        model_calls: AtomicUsize::new(0),
    });
    let provider = TransportProvider::new(transport);
    let err = match provider.complete(CompletionRequest::default()).await {
        Err(err) => err,
        Ok(_) => panic!("complete() must fail for loop transports"),
    };
    assert!(
        matches!(err, ProviderError::Config(ref msg) if msg.contains("loop transport")),
        "unexpected error: {err:?}"
    );
    assert!(provider.prompt_cache_ttl("claude-sonnet-5-5").is_none());
    assert!(provider.loop_transport().is_some());
}

#[test]
fn wire_tool_names_match_cli_conventions() {
    let claude = TransportProvider::new(Arc::new(StubTransport {
        id: CLAUDE_ID.to_string(),
        installed: true,
        models: vec![],
        model_calls: AtomicUsize::new(0),
    }));
    assert_eq!(claude.wire_tool_name("read"), "mcp__p__read");
    assert_eq!(claude.wire_tool_name("bash"), "mcp__p__bash");

    let agy = TransportProvider::new(Arc::new(StubTransport {
        id: ANTIGRAVITY_ID.to_string(),
        installed: true,
        models: vec![],
        model_calls: AtomicUsize::new(0),
    }));
    assert_eq!(agy.wire_tool_name("read"), "mcp_p_read");
    assert_eq!(agy.wire_tool_name("bash"), "mcp_p_bash");
}

#[tokio::test]
async fn antigravity_skips_model_fetch_when_not_installed() {
    let transport = Arc::new(StubTransport {
        id: ANTIGRAVITY_ID.to_string(),
        installed: false,
        models: vec![TransportModel {
            id: "gemini-4".to_string(),
            display_name: "Gemini 4".to_string(),
            efforts: vec![Effort::Low, Effort::High],
            default_effort: Some(Effort::High),
            context_window: Some(1_000_000),
        }],
        model_calls: AtomicUsize::new(0),
    });
    let provider = TransportProvider::new(Arc::clone(&transport) as Arc<dyn LoopTransport>);
    let models = provider.list_models().await.expect("list models");
    assert!(models.is_empty());
    assert_eq!(transport.model_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn list_models_maps_efforts_default_effort_and_context_window() {
    let transport = Arc::new(StubTransport {
        id: ANTIGRAVITY_ID.to_string(),
        installed: true,
        models: vec![TransportModel {
            id: "gemini-4-neon".to_string(),
            display_name: "Gemini 4 Neon".to_string(),
            efforts: vec![Effort::Low, Effort::Medium, Effort::High],
            default_effort: Some(Effort::High),
            context_window: Some(500_000),
        }],
        model_calls: AtomicUsize::new(0),
    });
    let provider = TransportProvider::new(Arc::clone(&transport) as Arc<dyn LoopTransport>);
    let models = provider.list_models().await.expect("list models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].route.provider, ANTIGRAVITY_ID);
    assert_eq!(models[0].route.model, "gemini-4-neon");
    assert_eq!(models[0].display_name, "Gemini 4 Neon");
    assert_eq!(models[0].context_window, Some(500_000));
    assert!(models[0].supports_reasoning);
    assert_eq!(
        models[0].supported_efforts,
        Some(vec![Effort::Low, Effort::Medium, Effort::High])
    );
    assert_eq!(provider.default_effort("gemini-4-neon"), Some(Effort::High));
    assert_eq!(
        provider.model_info("gemini-4-neon").context_window,
        Some(500_000)
    );
}

#[test]
fn registry_registers_both_transports_and_rebuilds_only_changed_on_reload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = pled_harness_config::Paths::under(dir.path());
    let cfg = pled_harness_types::Config::default();
    let reg = crate::ProviderRegistry::from_config_with_paths(
        &cfg,
        &std::collections::BTreeMap::new(),
        None,
        &paths,
    )
    .expect("registry builds");

    let claude_before = reg.get(CLAUDE_ID).expect("claude-sub registered");
    let agy_before = reg.get(ANTIGRAVITY_ID).expect("antigravity registered");
    assert!(claude_before.loop_transport().is_some());
    assert!(agy_before.loop_transport().is_some());
    assert_eq!(reg.loop_transports().len(), 2);

    // Unchanged reload preserves both transport instances.
    let report = reg
        .reload(&cfg, &std::collections::BTreeMap::new(), None)
        .expect("reload");
    assert!(report.rebuilt.is_empty());
    assert!(Arc::ptr_eq(&claude_before, &reg.get(CLAUDE_ID).unwrap()));
    assert!(Arc::ptr_eq(&agy_before, &reg.get(ANTIGRAVITY_ID).unwrap()));

    // Changing only claude.max_live rebuilds claude-sub and leaves antigravity alone.
    let mut updated = cfg.clone();
    updated.transports.claude.max_live = 4;
    let report = reg
        .reload(&updated, &std::collections::BTreeMap::new(), None)
        .expect("reload");
    assert!(report.rebuilt.contains(&CLAUDE_ID.to_string()));
    assert!(!report.rebuilt.contains(&ANTIGRAVITY_ID.to_string()));
    assert!(!Arc::ptr_eq(&claude_before, &reg.get(CLAUDE_ID).unwrap()));
    assert!(Arc::ptr_eq(&agy_before, &reg.get(ANTIGRAVITY_ID).unwrap()));

    // Changing any new Antigravity transport field rebuilds antigravity only.
    let mut updated_agy = updated.clone();
    updated_agy.transports.antigravity.cli_dir_name = "custom-pled".to_string();
    updated_agy.transports.antigravity.mcp_tool_timeout_secs = 7200;
    let report = reg
        .reload(&updated_agy, &std::collections::BTreeMap::new(), None)
        .expect("reload");
    assert!(report.rebuilt.contains(&ANTIGRAVITY_ID.to_string()));
    assert!(!report.rebuilt.contains(&CLAUDE_ID.to_string()));
    assert!(!Arc::ptr_eq(&agy_before, &reg.get(ANTIGRAVITY_ID).unwrap()));
}

#[test]
fn map_transport_error_handles_session_not_found_and_auth() {
    match super::map_transport_error(TransportError::SessionNotFound("gone".into())) {
        ProviderError::Rejected(msg) => assert!(msg.contains("gone"), "{msg}"),
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(matches!(
        super::map_transport_error(TransportError::NotSignedIn("login".into())),
        ProviderError::Auth(_)
    ));
    assert!(matches!(
        super::map_transport_error(TransportError::Cancelled),
        ProviderError::Cancelled
    ));
}
