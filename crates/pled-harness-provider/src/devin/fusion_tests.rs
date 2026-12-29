//! Devin Fusion in the catalog: the composite `fusion-*` uids are hidden and one
//! virtual "Fusion" entry stands in for them.

use pled_harness_types::{Effort, FUSION_MODEL_ID};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::catalog::is_composite_fusion_uid;
use super::devin_tests::make_catalog_test_provider;
use super::proto::Writer;
use crate::{CompletionRequest, Provider, ProviderError, shared};

#[test]
fn composite_uids_are_recognised_by_prefix_only() {
    for uid in [
        "fusion",
        "fusion-opus-swe",
        "Fusion-2",
        "fusion_x",
        " fusion-a ",
    ] {
        assert!(is_composite_fusion_uid(uid), "{uid}");
    }
    for uid in [
        "swe-2",
        "diffusion-1",
        "profusion",
        "fusionless",
        "claude-opus-5",
    ] {
        assert!(!is_composite_fusion_uid(uid), "{uid}");
    }
}

/// Serve one `GetCliModelConfigs` answer carrying `(display, uid)` rows.
async fn serve_catalog(
    rows: &'static [(&'static str, &'static str)],
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let _ = socket.read(&mut buf).await.unwrap();
        let mut resp = Writer::new();
        for (display, uid) in rows {
            let mut m = Writer::new();
            m.write_string(1, display);
            m.write_varint(18, 200_000);
            m.write_string(22, uid);
            resp.write_message(1, &m);
        }
        let bytes = resp.into_bytes();
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/proto\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            bytes.len()
        );
        socket.write_all(head.as_bytes()).await.unwrap();
        socket.write_all(&bytes).await.unwrap();
    });
    (port, server)
}

#[tokio::test]
async fn catalog_hides_composite_uids_and_lists_one_fusion_entry() {
    let (port, server) = serve_catalog(&[
        ("Claude Opus 5 High", "claude-opus-5-high"),
        ("SWE-2 Medium", "swe-2-medium"),
        ("Fusion Opus + SWE", "fusion-opus-swe"),
        ("Fusion Fast", "fusion-fast"),
    ])
    .await;
    let provider = make_catalog_test_provider(&format!("http://127.0.0.1:{port}"), None, None);

    let models = provider.list_models().await.expect("catalog");
    server.await.unwrap();

    let ids: Vec<&str> = models.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(ids, vec!["claude-opus-5", "swe-2", FUSION_MODEL_ID]);
    assert_eq!(
        ids.iter().filter(|id| id.starts_with("fusion")).count(),
        1,
        "exactly one fusion entry, and it is ours"
    );
    let fusion = models.last().expect("fusion entry");
    assert_eq!(fusion.display_name, "Fusion");
    assert_eq!(fusion.route.provider, "devin-test");
    assert_eq!(
        fusion.supported_efforts,
        Some(Vec::new()),
        "no effort of its own: the lead's ladder applies once the lead is the session model"
    );
    assert_eq!(fusion.context_window, None);
    assert!(fusion.pricing.is_none());
}

#[tokio::test]
async fn the_virtual_fusion_model_is_not_requestable() {
    let provider = make_catalog_test_provider("http://127.0.0.1:1", None, None);
    let req = CompletionRequest {
        model: FUSION_MODEL_ID.to_string(),
        system_static: String::new(),
        system_dynamic: String::new(),
        messages: shared(vec![pled_harness_types::Message::user("hi")]),
        tools: vec![],
        effort: Some(Effort::High),
        max_output_tokens: Some(16),
        cache_key: None,
        wait_observer: Default::default(),
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
    };
    match provider.complete(req).await {
        Err(ProviderError::Config(message)) => {
            assert!(message.contains("lead and a sidekick"), "{message}");
        }
        Err(other) => panic!("expected a configuration error, got {other}"),
        Ok(_) => panic!("Fusion must not reach the wire as a model"),
    }
}

fn make_provider_with_models(catalog: bool, models: &[&str], base_url: &str) -> super::Devin {
    let cfg = pled_harness_types::ProviderConfig {
        base_url: base_url.to_string(),
        catalog,
        models: models
            .iter()
            .map(|id| pled_harness_types::ModelConfig {
                id: (*id).to_string(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    super::Devin::new(
        "devin-test",
        cfg,
        pled_harness_types::ProviderDefaults::default(),
        "test-api-key",
        "test-session-token",
        base_url,
        std::collections::BTreeMap::new(),
    )
    .expect("valid provider")
}

#[tokio::test]
async fn catalog_false_and_fallback_include_one_fusion_only_when_non_empty() {
    let empty_static = make_provider_with_models(false, &[], "http://127.0.0.1:1");
    assert!(empty_static.list_models().await.expect("list").is_empty());
    assert!(empty_static.fallback_models().is_empty());

    let non_empty_static =
        make_provider_with_models(false, &["swe-2", "fusion"], "http://127.0.0.1:1");
    let listed = non_empty_static.list_models().await.expect("list");
    let ids: Vec<&str> = listed.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(ids, vec!["swe-2", FUSION_MODEL_ID]);

    let fallback = non_empty_static.fallback_models();
    let fallback_ids: Vec<&str> = fallback.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(fallback_ids, vec!["swe-2", FUSION_MODEL_ID]);
}

#[tokio::test]
async fn catalog_true_with_configured_models_does_not_duplicate_fusion() {
    let (port, server) = serve_catalog(&[("SWE-2 Medium", "swe-2-medium")]).await;
    let provider = make_provider_with_models(
        true,
        &["custom-lead", "fusion"],
        &format!("http://127.0.0.1:{port}"),
    );
    let models = provider.list_models().await.expect("catalog");
    server.await.unwrap();

    let ids: Vec<&str> = models.iter().map(|m| m.route.model.as_str()).collect();
    assert_eq!(ids, vec!["custom-lead", "swe-2", FUSION_MODEL_ID]);
    assert_eq!(ids.iter().filter(|&&id| id == FUSION_MODEL_ID).count(), 1);
}

#[tokio::test]
async fn catalog_true_empty_response_omits_fusion() {
    let (port, server) = serve_catalog(&[]).await;
    let provider = make_provider_with_models(true, &[], &format!("http://127.0.0.1:{port}"));
    let models = provider.list_models().await.expect("empty catalog");
    server.await.unwrap();
    assert!(models.is_empty());
}
