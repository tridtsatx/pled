use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pled_harness_config::Paths;
use pled_harness_exec::TaskManager;
use pled_harness_mcp::McpPool;
use pled_harness_plugin::PluginHost;
use pled_harness_plugin::marketplace::{HttpFetcher, Marketplace, cache};
use pled_harness_provider::media::MediaGenRequest;
use pled_harness_provider::{
    CompletionRequest, EventStream, Provider, ProviderError, ProviderRegistry,
};
use pled_harness_skills::SkillRegistry;
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
use pled_harness_types::config::MediaConfig;
use pled_harness_types::media::{MediaGenResult, MediaKind};
use pled_harness_types::{Config, ExecConfig, ModelInfo, ModelKind, ModelRoute};

use super::{
    DEFAULT_MEDIA_SUBDIR, MediaParams, build_request, generate, resolve_output_dir,
    resolve_reference_images,
};
use crate::core::network::NetworkMode;
use crate::core::{Core, CoreDeps};

struct FakeMediaProvider {
    id: String,
    seen: Arc<Mutex<Vec<MediaGenRequest>>>,
}

#[async_trait]
impl Provider for FakeMediaProvider {
    fn id(&self) -> &str {
        &self.id
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Config("unused".into()))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![self.model_info("img-1")])
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        ModelInfo {
            route: ModelRoute::new(&self.id, model),
            display_name: model.to_string(),
            kind: ModelKind::Image,
            ..ModelInfo::default()
        }
    }

    fn supports_media(&self, _kind: MediaKind) -> bool {
        true
    }

    async fn generate_media(&self, req: MediaGenRequest) -> Result<MediaGenResult, ProviderError> {
        let route = ModelRoute::new(&self.id, &req.model);
        let path = req.output_dir.join("out.png");
        self.seen.lock().expect("lock").push(req);
        Ok(MediaGenResult {
            kind: MediaKind::Image,
            route,
            paths: vec![path.to_string_lossy().into_owned()],
            revised_prompt: None,
            duration_ms: 12,
            width: Some(1024),
            height: Some(1024),
            video_duration_secs: None,
            cost_usd: None,
        })
    }
}

async fn make_core(
    dir: &Path,
    config: Config,
    providers: ProviderRegistry,
    network: NetworkMode,
) -> Arc<Core> {
    let store = Store::open(&dir.join("pled.db")).expect("store");
    let deps = CoreDeps {
        config: Arc::new(config),
        paths: Paths {
            config_file: dir.join("config.toml"),
            data_dir: dir.join("data"),
            state_dir: dir.join("state"),
            cache_dir: dir.join("cache"),
            runtime_dir: dir.join("run"),
        },
        providers: Arc::new(providers),
        tools: ToolRegistry::default(),
        tasks: TaskManager::new(dir.join("spool"), ExecConfig::default()),
        mcp: McpPool::new(BTreeMap::new(), None, None),
        plugins: Arc::new(PluginHost::new()),
        marketplace: Arc::new(Marketplace::new(
            Arc::new(HttpFetcher::new()),
            dir.join("mkt"),
            dir.join("plugins"),
            cache::DEFAULT_TTL_SECS,
        )),
        store,
        app_version: "test".to_string(),
        skills: Arc::new(SkillRegistry::default()),
    };
    Core::with_network(deps, network).await
}

#[test]
fn output_dir_and_reference_images_resolve_against_cwd() {
    let cwd = Path::new("/tmp/session");
    let mut cfg = MediaConfig::default();
    assert_eq!(
        resolve_output_dir(cwd, &cfg),
        cwd.join(DEFAULT_MEDIA_SUBDIR)
    );

    cfg.output_dir = Some("artifacts/images".to_string());
    assert_eq!(resolve_output_dir(cwd, &cfg), cwd.join("artifacts/images"));

    let refs = resolve_reference_images(
        cwd,
        vec![
            "ref.png".to_string(),
            "https://example.com/a.png".to_string(),
            "data:image/png;base64,AAAA".to_string(),
        ],
    );
    assert_eq!(
        refs,
        vec![
            "/tmp/session/ref.png",
            "https://example.com/a.png",
            "data:image/png;base64,AAAA",
        ]
    );

    cfg.default_image_size = Some("1024x1024".to_string());
    cfg.default_video_duration_secs = 8;
    let img = build_request(
        cwd,
        &cfg,
        MediaParams {
            kind: MediaKind::Image,
            prompt: "a cat".to_string(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: Some(1),
            reference_images: Vec::new(),
            output_path: Some("out/cat.png".to_string()),
        },
    );
    assert_eq!(img.size.as_deref(), Some("1024x1024"));
    assert_eq!(img.output_path.as_deref(), Some("/tmp/session/out/cat.png"));

    let vid = build_request(
        cwd,
        &cfg,
        MediaParams {
            kind: MediaKind::Video,
            prompt: "waves".to_string(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: None,
            reference_images: Vec::new(),
            output_path: None,
        },
    );
    assert_eq!(vid.duration_secs, Some(8));
}

#[tokio::test]
async fn generate_routes_configured_model_and_blocks_isolated_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut registry = ProviderRegistry::offline();
    registry.insert(Arc::new(FakeMediaProvider {
        id: "fake-media".to_string(),
        seen: Arc::clone(&seen),
    }));

    let mut cfg = Config::default();
    cfg.media.image_model = Some("fake-media/img-1".to_string());
    cfg.media.default_image_size = Some("512x512".to_string());

    let core = make_core(dir.path(), cfg.clone(), registry, NetworkMode::Online).await;
    let res = generate(
        &core,
        dir.path(),
        MediaParams {
            kind: MediaKind::Image,
            prompt: "sunset".to_string(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: None,
            reference_images: Vec::new(),
            output_path: None,
        },
    )
    .await
    .expect("generated");
    assert_eq!(res.route, ModelRoute::new("fake-media", "img-1"));
    assert_eq!(res.paths.len(), 1);
    {
        let calls = seen.lock().expect("lock");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].model, "img-1");
        assert_eq!(calls[0].size.as_deref(), Some("512x512"));
        assert_eq!(calls[0].output_dir, dir.path().join(DEFAULT_MEDIA_SUBDIR));
    }

    let err = generate(
        &core,
        dir.path(),
        MediaParams {
            kind: MediaKind::Image,
            prompt: "   ".to_string(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: None,
            reference_images: Vec::new(),
            output_path: None,
        },
    )
    .await
    .expect_err("empty prompt");
    assert!(err.to_string().contains("empty"), "{err}");
    core.shutdown().await;

    let isolated = make_core(
        dir.path(),
        cfg,
        ProviderRegistry::offline(),
        NetworkMode::Isolated { relay: None },
    )
    .await;
    let err = generate(
        &isolated,
        dir.path(),
        MediaParams {
            kind: MediaKind::Image,
            prompt: "sunset".to_string(),
            model: None,
            size: None,
            aspect_ratio: None,
            duration_secs: None,
            count: None,
            reference_images: Vec::new(),
            output_path: None,
        },
    )
    .await
    .expect_err("isolated");
    assert!(
        err.to_string().to_lowercase().contains("unreachable"),
        "{err}"
    );
    isolated.shutdown().await;
}
