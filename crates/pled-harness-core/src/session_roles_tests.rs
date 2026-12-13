use std::collections::BTreeMap;

use pled_harness_types::{Config, ModelFlags, ModelRoute, ProviderConfig};

use crate::session::session_tests::setup_test_session_with;

#[tokio::test]
async fn reload_pushes_new_tiers_and_blocks_a_direct_message_before_admission() {
    use pled_harness_types::{Event, ModelConfig, ModelTier};
    let (core, mock, _tmp, id) = setup_test_session_with(|cfg| {
        cfg.provider.allowed_models = vec!["mock/*".into(), "metered/*".into()];
    })
    .await;
    let session = core.session(&id).unwrap();
    let mut events = core.subscribe(&id).unwrap();
    let mut cfg = (*core.config()).clone();
    cfg.privacy.zdr_only = true;
    cfg.providers.insert(
        "metered".into(),
        ProviderConfig {
            base_url: "https://api.example".into(),
            catalog: false,
            zdr: Some(true),
            models: vec![ModelConfig {
                id: "m".into(),
                tier: Some(ModelTier::Flash),
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    for tier in [ModelTier::Flash, ModelTier::Nano] {
        cfg.providers.get_mut("metered").unwrap().models[0].tier = Some(tier);
        core.reload_config(cfg.clone(), &BTreeMap::new()).unwrap();
        let models = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Event::ModelsUpdated { models } = events.recv().await.unwrap().1 {
                    break models;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].tier, Some(tier));
        assert_eq!(models[0].route, ModelRoute::new("metered", "m"));
    }
    assert!(!session.zdr_active());
    let err = session
        .submit_user_message("not for the unknown route".into())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("zdr_blocked"), "{err}");
    assert!(mock.requests().is_empty());
}

#[tokio::test]
async fn session_only_trust_cannot_authorize_a_different_fallback_provider() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut cfg = Config::default();
    // A broken builtin overlay keeps its configured fallback but cannot build
    // the primary transport. Only the primary was marked as retaining nothing.
    cfg.providers.insert(
        "openai-api".into(),
        ProviderConfig {
            proxy: Some("invalid-proxy-scheme://example.invalid".into()),
            zdr: Some(true),
            fallbacks: vec!["mock".into()],
            ..Default::default()
        },
    );
    session
        .providers
        .reload(&cfg, &BTreeMap::new(), None)
        .unwrap();
    session
        .set_model_flags(
            "mock/mock-model".into(),
            ModelFlags {
                zdr_capable: true,
                favorite: false,
            },
        )
        .unwrap();
    session.set_zdr(true).unwrap();
    let route = ModelRoute::new("openai-api", "other");
    assert_eq!(
        session.providers.resolve(&route).await.unwrap().id(),
        "mock"
    );
    assert!(session.route_zdr_capable("openai-api/other"));
    assert!(matches!(session.resolve_model(&route).await,
        Err(pled_harness_provider::ProviderError::Config(msg)) if msg.starts_with("zdr_blocked")));
}

#[tokio::test]
async fn session_trust_only_fills_unknowns_and_follows_live_global_policy() {
    let (core, _mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut cfg = Config::default();
    for (provider, url, manual) in [
        ("api", "https://api.example", Some(true)),
        ("logging", "https://logging.example", Some(false)),
        (
            "zai-coding",
            "https://api.z.ai/api/coding/paas/v4",
            Some(true),
        ),
        ("local", "http://localhost:9000", None),
        ("openrouter", "https://openrouter.ai/api/v1", None),
    ] {
        cfg.providers.insert(
            provider.into(),
            ProviderConfig {
                base_url: url.into(),
                zdr: manual,
                catalog: false,
                ..Default::default()
            },
        );
    }
    let trusted = ModelFlags {
        zdr_capable: true,
        favorite: false,
    };
    for key in [
        "mock/mock-model",
        "logging/m",
        "zai-coding/m",
        "claude-sub/fable",
    ] {
        session.set_model_flags(key.into(), trusted).unwrap();
    }
    for strict in [false, true, false] {
        cfg.privacy.zdr_only = strict;
        session
            .providers
            .reload(&cfg, &BTreeMap::new(), None)
            .unwrap();
        for (key, allowed) in [
            ("mock/mock-model", !strict),
            ("mock/other", false),
            ("logging/m", false),
            ("api/m", true),
            ("local/m", true),
            ("zai-coding/m", false),
            ("claude-sub/fable", false),
            ("openrouter/vendor/m", strict),
        ] {
            assert_eq!(
                session.route_zdr_capable(key),
                allowed,
                "{key}, strict={strict}"
            );
        }
        assert_eq!(session.set_zdr(true).is_ok(), !strict);
        for provider in ["logging", "zai-coding", "claude-sub"] {
            let err = session
                .set_model(ModelRoute::new(provider, "m"))
                .await
                .unwrap_err();
            assert!(err.to_string().contains("zdr_blocked"), "{err}");
        }
        assert_eq!(session.meta().model, ModelRoute::new("mock", "mock-model"));
        session.set_zdr(false).unwrap();
    }
}
