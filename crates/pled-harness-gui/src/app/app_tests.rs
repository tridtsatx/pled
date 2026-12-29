//! Unit tests for GUI render caches, history window bounds, session status mapping,
//! and immediate transcript updates.

use std::collections::HashSet;
use std::time::Instant;

use pled_harness_app::state::{CellKind, Transcript, TranscriptRender};
use pled_harness_types::{
    AgentId, CallId, Config, SessionId, SessionStatusKind, ToolCallDetails, TranscriptItem,
    TranscriptKind,
};

use crate::overlays::sessions::SessionStatus;
use crate::theme::ThemeMode;

use super::{
    CacheInvalidation, GuiTranscriptRender, ImageSlot, MAX_IMAGE_INPUT_BYTES, MAX_PEEK_ITEMS,
    MAX_PENDING_INVALIDATIONS, MAX_SESSION_STATUSES, MAX_TOOL_DETAILS_CACHE,
    MAX_TOOL_DETAILS_IN_FLIGHT, PeekTranscriptCache, SessionStatusMap, ToolDetailsCache,
    map_session_status, plan_images, theme_mode_for_config,
};

fn dummy_details(id: &str) -> ToolCallDetails {
    ToolCallDetails {
        agent: AgentId::main(),
        call_id: CallId::new(id),
        name: "bash".to_owned(),
        arguments: serde_json::json!({ "command": "echo hi" }),
        arguments_truncated: false,
        result: Some("hi\n".to_owned()),
        is_error: false,
        result_truncated: false,
        images: Vec::new(),
        patches: Vec::new(),
        truncated: false,
    }
}

fn user_item(seq: u64, text: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq * 1000,
        kind: TranscriptKind::User {
            text: text.to_owned(),
        },
    }
}

#[test]
fn transcript_eviction_invokes_gui_render_invalidation_and_bounds_window() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(4);
    for seq in 1..=7 {
        transcript.upsert(user_item(seq, &format!("msg {seq}")));
    }

    assert_eq!(transcript.cells.len(), 4);
    assert_eq!(transcript.cells.front().map(|c| c.id), Some(4));
    assert_eq!(transcript.cells.back().map(|c| c.id), Some(7));

    // Evictions of seq 1, 2, 3 must have flowed through `TranscriptRender::invalidate_cell`.
    assert_eq!(
        transcript.render.take_invalidation(),
        CacheInvalidation::Cells(vec![1, 2, 3])
    );
    assert_eq!(
        transcript.render.take_invalidation(),
        CacheInvalidation::None
    );

    // Reset must promote to `Cleared`.
    transcript.reset(vec![user_item(10, "fresh")], false);
    assert_eq!(
        transcript.render.take_invalidation(),
        CacheInvalidation::Cleared
    );
    assert_eq!(transcript.cells.len(), 1);
}

#[test]
fn transcript_history_prepend_enforces_window_cap_from_newest_side() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(5);
    transcript.reset(
        vec![
            user_item(10, "ten"),
            user_item(11, "eleven"),
            user_item(12, "twelve"),
        ],
        true,
    );
    let _ = transcript.render.take_invalidation();

    let older = vec![
        user_item(6, "six"),
        user_item(7, "seven"),
        user_item(8, "eight"),
        user_item(9, "nine"),
    ];
    let _ = transcript.prepend(older, false);

    // Window stays capped at 5 cells even after loading older history.
    assert!(transcript.cells.len() <= 5);
    assert!(!transcript.has_more_history);
    assert!(transcript.render.has_pending_invalidation());
}

#[test]
fn gui_transcript_render_overflow_promotes_to_cleared() {
    let mut render = GuiTranscriptRender::default();
    for id in 0..=(MAX_PENDING_INVALIDATIONS as u64) {
        render.invalidate_cell(id);
    }
    assert_eq!(render.take_invalidation(), CacheInvalidation::Cleared);
}

#[test]
fn streaming_deltas_apply_immediately_without_timers() {
    let mut transcript = Transcript::<GuiTranscriptRender>::new(32);
    transcript.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1000,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    transcript.push_delta(1, "Hello, ", false);
    transcript.push_delta(1, "world!", false);
    match &transcript.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, complete }) => {
            assert_eq!(text, "Hello, world!");
            assert!(!complete);
        }
        other => panic!("unexpected cell kind: {other:?}"),
    }
}

#[test]
fn tool_details_cache_enforces_fifo_and_in_flight_caps() {
    let mut cache = ToolDetailsCache::default();

    // Dedup + in-flight cap.
    for i in 0..MAX_TOOL_DETAILS_IN_FLIGHT {
        assert!(cache.begin_fetch(&CallId::new(format!("flight_{i}"))));
    }
    assert!(!cache.begin_fetch(&CallId::new("flight_0")));
    assert!(!cache.begin_fetch(&CallId::new("flight_overflow")));
    cache.fail_fetch(&CallId::new("flight_0"));
    assert!(cache.begin_fetch(&CallId::new("flight_overflow")));

    // FIFO entry cap.
    for i in 0..(MAX_TOOL_DETAILS_CACHE + 5) {
        cache.insert(dummy_details(&format!("call_{i}")));
    }
    assert_eq!(cache.len(), MAX_TOOL_DETAILS_CACHE);
    assert!(cache.get(&CallId::new("call_0")).is_none());
    assert!(
        cache
            .get(&CallId::new(format!("call_{}", MAX_TOOL_DETAILS_CACHE + 4)))
            .is_some()
    );

    cache.clear();
    assert!(cache.is_empty());
}

#[test]
fn session_status_map_maps_wire_statuses_and_enforces_cap() {
    assert_eq!(
        map_session_status(SessionStatusKind::Idle),
        SessionStatus::Idle
    );
    assert_eq!(
        map_session_status(SessionStatusKind::Done),
        SessionStatus::Idle
    );
    assert_eq!(
        map_session_status(SessionStatusKind::Working),
        SessionStatus::Running
    );
    assert_eq!(
        map_session_status(SessionStatusKind::NeedsInput),
        SessionStatus::WaitingForInput
    );

    let mut map = SessionStatusMap::default();
    for i in 0..(MAX_SESSION_STATUSES + 10) {
        map.apply_wire_status(
            SessionId::new(format!("sess_{i}")),
            SessionStatusKind::Working,
        );
    }
    assert_eq!(map.len(), MAX_SESSION_STATUSES);

    // Idle removes entry rather than retaining noise.
    let newest = SessionId::new(format!("sess_{}", MAX_SESSION_STATUSES + 9));
    map.apply_wire_status(newest.clone(), SessionStatusKind::Idle);
    assert_eq!(map.get(&newest), SessionStatus::Idle);

    // Failed entries outside known list get pruned; live running ones survive.
    let failed_stale = SessionId::new("failed_stale");
    map.set(failed_stale.clone(), SessionStatus::Failed);
    let known: HashSet<SessionId> = HashSet::new();
    map.prune_to(&known);
    assert_eq!(map.get(&failed_stale), SessionStatus::Idle);
}

#[test]
fn peek_transcript_cache_bounds_items_and_clears_on_agent_switch() {
    let mut cache = PeekTranscriptCache::default();
    let a1 = AgentId::new("sub-1");
    let a2 = AgentId::new("sub-2");
    cache.open(a1.clone());

    let items: Vec<TranscriptItem> = (0..(MAX_PEEK_ITEMS as u64 + 10))
        .map(|seq| TranscriptItem {
            seq,
            agent: a1.clone(),
            ts_ms: seq,
            kind: TranscriptKind::Assistant {
                text: format!("msg {seq}"),
                complete: true,
            },
        })
        .collect();
    cache.set_items(&a1, items);
    assert_eq!(cache.items().len(), MAX_PEEK_ITEMS);
    assert_eq!(cache.items().first().map(|i| i.seq), Some(10));

    // Appending a delta updates the matching assistant item in place.
    assert!(cache.append_delta(&a1, MAX_PEEK_ITEMS as u64 + 9, "!", false));
    assert!(matches!(
        &cache.items().last().expect("non-empty").kind,
        TranscriptKind::Assistant { text, .. } if text.ends_with('!')
    ));

    // Switching agents clears immediately.
    cache.open(a2);
    assert!(cache.items().is_empty());
}

#[test]
fn theme_mode_resolves_from_config_name() {
    let mut cfg = Config::default();
    cfg.gui.theme = Some("graphite".to_owned());
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Dark);

    cfg.gui.theme = Some("light".to_owned());
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Light);

    cfg.gui.theme = Some("pled-light".to_owned());
    assert_eq!(theme_mode_for_config(&cfg), ThemeMode::Light);
}

#[test]
fn plan_images_prefers_path_locally_uploads_paste_and_remote_and_enforces_caps() {
    use std::path::PathBuf;
    use std::sync::Arc;

    use pled_harness_types::ImageSource;
    use pled_harness_types::protocol::PROMPT_MAX_IMAGES;

    use crate::composer::ComposerImage;

    let disk_img = ComposerImage {
        bytes: Arc::from([1u8, 2, 3, 4]),
        mime: "image/png".to_owned(),
        name: Some("shot.png".to_owned()),
        path: Some(PathBuf::from("/tmp/shot.png")),
        uploaded: None,
    };
    let paste_img = ComposerImage {
        bytes: Arc::from([9u8, 8, 7]),
        mime: String::new(),
        name: None,
        path: None,
        uploaded: None,
    };
    let uploaded_img = ComposerImage {
        bytes: Arc::from([]),
        mime: "image/webp".to_owned(),
        name: Some("recalled.webp".to_owned()),
        path: None,
        uploaded: Some("a".repeat(64)),
    };
    let empty_img = ComposerImage {
        bytes: Arc::from([]),
        mime: "image/png".to_owned(),
        name: Some("empty.png".to_owned()),
        path: None,
        uploaded: None,
    };
    let (slots, warnings) = plan_images(vec![disk_img, paste_img, uploaded_img, empty_img], false);
    assert_eq!(
        slots,
        vec![
            ImageSlot::Ready(ImageSource::Path(PathBuf::from("/tmp/shot.png"))),
            ImageSlot::UploadBytes {
                name: "image-2.png".to_owned(),
                mime: "image/png".to_owned(),
                bytes: Arc::from([9u8, 8, 7]),
            },
            ImageSlot::Ready(ImageSource::Upload {
                hash: "a".repeat(64),
                mime: "image/webp".to_owned(),
                name: "recalled.webp".to_owned(),
            }),
        ]
    );
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("empty.png"));

    // Per-image cap skips oversized images without dropping valid siblings.
    let huge = ComposerImage {
        bytes: Arc::from(vec![0u8; MAX_IMAGE_INPUT_BYTES + 1]),
        mime: "image/png".to_owned(),
        name: Some("huge.png".to_owned()),
        path: None,
        uploaded: None,
    };
    let small = ComposerImage {
        bytes: Arc::from([42u8; 4]),
        mime: "image/jpeg".to_owned(),
        name: Some("ok.jpg".to_owned()),
        path: None,
        uploaded: None,
    };
    let (slots, warnings) = plan_images(vec![huge, small], false);
    assert_eq!(slots.len(), 1);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("huge.png"));

    // Total-bytes cap stops accepting images once cumulative payload exceeds 50 MiB.
    let big_chunks: Vec<ComposerImage> = (0..5)
        .map(|i| ComposerImage {
            bytes: Arc::from(vec![1u8; 15 * 1024 * 1024]),
            mime: "image/png".to_owned(),
            name: Some(format!("chunk-{i}.png")),
            path: None,
            uploaded: None,
        })
        .collect();
    let (slots, warnings) = plan_images(big_chunks, false);
    assert_eq!(slots.len(), 3); // 3 * 15 MiB = 45 MiB <= 50 MiB; 4th would be 60 MiB
    assert_eq!(warnings.len(), 2);

    // Count cap stops at PROMPT_MAX_IMAGES.
    let many: Vec<ComposerImage> = (0..(PROMPT_MAX_IMAGES + 3))
        .map(|i| ComposerImage {
            bytes: Arc::from([1u8]),
            mime: "image/png".to_owned(),
            name: Some(format!("img-{i}.png")),
            path: None,
            uploaded: None,
        })
        .collect();
    let (slots, warnings) = plan_images(many, false);
    assert_eq!(slots.len(), PROMPT_MAX_IMAGES);
    assert_eq!(warnings.len(), 1);
}

#[test]
fn app_model_from_options_preserves_client_exe_attach_overrides_and_prompt() {
    use std::path::PathBuf;

    use pled_harness_client::ClientOptions;
    use pled_harness_config::Paths;
    use pled_harness_types::{Attach, Mode, Request, SessionId};

    use crate::GuiOptions;

    use super::{AppModel, BridgeRuntime};

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let paths = Paths::under(scratch.path());
    let custom_sock = PathBuf::from("/tmp/pled-gui-opts-test.sock");
    let custom_exe = PathBuf::from("/usr/local/bin/pled");
    let mut client = ClientOptions::new(paths, "1.2.3+abc");
    client.socket = Some(custom_sock.clone());
    client.exe = Some(custom_exe.clone());
    client.spawn_daemon = false;

    let attach = Attach::Resume {
        session: SessionId::new("ses-42"),
    };
    let mut config = Config::default();
    config.gui.theme = Some("custom-theme".to_owned());
    let theme_name = config.gui.theme.as_ref().unwrap().as_ptr();
    config.ui.show_thinking = true;
    let model = AppModel::from_options(
        GuiOptions {
            client,
            config,
            attach: attach.clone(),
            attach_overrides: vec![Request::SetMode { mode: Mode::Plan }],
            initial_prompt: Some("inspect tests".to_owned()),
            cwd: PathBuf::from("/workspace"),
            app_version: "1.2.3+abc".to_owned(),
            remote: None,
            pair_code: None,
        },
        rt.handle().clone(),
    );

    assert_eq!(model.client_opts.exe.as_ref(), Some(&custom_exe));
    assert_eq!(model.client_opts.socket_path(), custom_sock);
    assert!(
        !model.client_opts.spawn_daemon,
        "the options decide whether a daemon is started (the standalone app turns it on)"
    );
    assert_eq!(model.daemon_info.socket_path, custom_sock);
    assert_eq!(model.pending_attach, attach);
    assert_eq!(model.core.app_version, "1.2.3+abc");
    assert_eq!(
        model.core.config.gui.theme.as_ref().unwrap().as_ptr(),
        theme_name,
        "the client should take ownership of the launch config rather than deep-clone it"
    );
    assert!(model.core.config.ui.show_thinking);
    assert_eq!(model.core.cwd, PathBuf::from("/workspace"));
    assert_eq!(model.core.initial_prompt.as_deref(), Some("inspect tests"));
    assert_eq!(model.core.pending_requests.len(), 1);
    drop(model);
    rt.shutdown();
}

#[test]
fn entered_bridge_runtime_drives_pled_app_cache_write_and_spawns_from_foreign_thread() {
    use std::sync::mpsc as std_mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use pled_harness_app::cache::{DiskCache, ListKind, write_after_reply};
    use pled_harness_app::state::ClientState;
    use pled_harness_config::Paths;

    use super::{BridgeRuntime, GuiRenderedDiff, GuiTranscriptRender};

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let cache_dir =
        std::env::temp_dir().join(format!("pled-gui-bridge-rt-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&cache_dir).expect("create temp cache dir");

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let handle = rt.handle().clone();
    let cache_dir_worker = cache_dir.clone();

    // Simulate the GPUI main thread: a plain OS thread with no Tokio runtime of its own,
    // holding `handle.enter()` while invoking `pled-harness-app`'s spawning cache write,
    // `tokio::spawn`, and `ClientState::invalidate_cache` (`Handle::try_current()`).
    let foreign = std::thread::spawn(move || {
        let _guard = handle.enter();

        let (tx, rx) = std_mpsc::sync_channel::<u32>(1);
        tokio::spawn(async move {
            let _ = tx.send(7);
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("spawned task must run on bridge driver thread"),
            7
        );

        let scratch = tempfile::tempdir().expect("scratch dir");
        let mut paths = Paths::under(scratch.path());
        paths.cache_dir = cache_dir_worker.clone();
        let mut state: ClientState<GuiTranscriptRender, GuiRenderedDiff> =
            ClientState::with_paths(Config::default(), "1.1.0".to_owned(), paths);
        state.cache = DiskCache::new(cache_dir_worker.clone());

        // Exact path that panicked without an entered runtime (`cache/mod.rs:486`).
        write_after_reply(&state, ListKind::Models);

        // Wait for the blocking write to land on disk before testing `invalidate_cache`.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut wrote = false;
        while Instant::now() < deadline {
            if std::fs::read_dir(&cache_dir_worker)
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
            {
                wrote = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            wrote,
            "write_after_reply should persist cache file via spawn_blocking"
        );

        // Also exercises `Handle::try_current()` -> `spawn_blocking` in `state/mod.rs:478`.
        state.invalidate_cache(ListKind::Models);
    });

    foreign.join().expect("foreign thread panicked");
    rt.shutdown();
    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[test]
fn model_unavailable_error_detection_and_first_run_model_selection() {
    use pled_harness_types::{ModelInfo, ModelKind, ModelRoute};

    use super::{is_model_unavailable_error, pick_first_run_model, provider_matches_id};

    // Shared ErrorKind::ModelUnavailable -> "Choose a model" CTA mapping, including live cases.
    assert!(is_model_unavailable_error(
        "turn failed",
        Some("request failed (404): This model is no longer available")
    ));
    assert!(is_model_unavailable_error(
        "turn failed: request failed (404): This model is no longer available",
        None
    ));
    assert!(is_model_unavailable_error(
        "Model kimi-k2.7-code isn't included in OpenCode Go",
        None
    ));
    assert!(is_model_unavailable_error(
        "Model beam-free has been deprecated",
        None
    ));
    assert!(is_model_unavailable_error("Model is unavailable", None));
    assert!(is_model_unavailable_error(
        "turn failed",
        Some(
            r#"request failed: request failed (410): {"error":{"code":"ModelDeprecated","message":"Model beam-free has been deprecated"}}"#
        )
    ));
    // Non-ModelUnavailable kinds (RateLimit, Auth, Network, Other) must not trigger the CTA.
    assert!(!is_model_unavailable_error(
        "turn failed",
        Some("request failed (429): rate limit exceeded")
    ));
    assert!(!is_model_unavailable_error(
        "turn failed",
        Some("authentication failed: 401: invalid key")
    ));
    assert!(!is_model_unavailable_error(
        "turn failed",
        Some("transport: connection reset")
    ));
    assert!(!is_model_unavailable_error(
        "turn failed",
        Some("request failed (404): endpoint path not found")
    ));

    // Canonical alias matching & first-run model selection.
    assert!(provider_matches_id("opencode", "opencode-zen"));
    assert!(provider_matches_id("openai", "openai-api"));
    assert!(!provider_matches_id("anthropic", "openai"));

    let make_info = |provider: &str, model: &str, display_name: &str| ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: display_name.to_owned(),
        context_window: Some(128_000),
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        max_output: None,
        kind: ModelKind::Chat,
        intelligence: None,
        tokens_per_sec: None,
        measured_tps: None,
        tier: None,
        tier_estimated: false,
        privacy: Default::default(),
        price_kind: Default::default(),
        promo: None,
        ..Default::default()
    };
    let models = vec![
        make_info("opencode", "big-pickle", "Big Pickle"),
        make_info("openai", "gpt-5.4", "GPT-5.4"),
    ];
    let cfg = Config::default();
    assert_eq!(
        pick_first_run_model(&models, "openai-api", &cfg),
        Some(ModelRoute::new("openai", "gpt-5.4"))
    );
    assert_eq!(
        pick_first_run_model(&models, "opencode-zen", &cfg),
        Some(ModelRoute::new("opencode", "big-pickle"))
    );
    assert_eq!(
        pick_first_run_model(&models, "unknown-provider", &cfg),
        Some(ModelRoute::new("opencode", "big-pickle"))
    );
    assert_eq!(pick_first_run_model(&[], "openai", &cfg), None);
}

#[test]
fn clean_install_no_model_enters_onboarding_requests_auth_and_models_and_persists_choice() {
    use std::path::PathBuf;

    use pled_harness_app::action::Action;
    use pled_harness_client::{ClientError, ClientEventContext};
    use pled_harness_config::Paths;
    use pled_harness_types::{
        Attach, Effort, Mode, ModelRoute, Plan, Request, SessionId, SessionMeta, SessionSnapshot,
        ToastLevel, UsageTotals,
    };

    use super::{AppModel, BridgeRuntime, GuiHookContext, hooks};

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut model = AppModel::new(
        Config::default(),
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );

    // Simulate clean-install attach returning `Reply::NoModel` (`ClientError::NoModel`).
    let attach = Attach::New {
        cwd: PathBuf::from("/workspace"),
        model: None,
        effort: None,
        mode: Some(Mode::Build),
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    };
    let context = model.core.begin_attach(attach.clone());
    let token = model.core.pending_attach_token().expect("pending attach");
    model.core.attach_in_flight = true;

    let bg = super::GuiBg::AttachFinished {
        context,
        token,
        request_client_context: ClientEventContext::unscoped(),
        client_context: ClientEventContext::unscoped(),
        attach: attach.clone(),
        result: Err(ClientError::NoModel),
    };
    let (actions, effects) =
        hooks::handle_core_bg_response(bg, &mut model.core, GuiHookContext::default());

    assert!(effects.onboarding_started);
    assert!(model.needs_first_run());
    assert!(model.awaiting_model());
    assert!(!model.is_empty_session());

    // Skipped onboarding: no first-run screen (the shell shows the transcript with the "no model
    // configured" notice and the composer), and still no session to send to.
    model.onboarding_skipped = true;
    assert!(!model.needs_first_run());
    assert!(model.awaiting_model());
    model.onboarding_skipped = false;
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Send(Request::ListAuth))),
        "onboarding must fetch provider auth status"
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::Send(Request::ListModels))),
        "onboarding must fetch model catalog"
    );

    // Picking a model via `onboarding_attach` keeps `onboarding` set until the attach succeeds
    // so `finish_onboarding()` writes the chosen model into prefs.
    let route = ModelRoute::new("openai", "gpt-5.4");
    let retry_attach = model
        .core
        .onboarding_attach(&route, Some(Effort::High))
        .expect("onboarding attach");
    assert!(model.core.onboarding.is_some());

    let ctx2 = model.core.begin_attach(retry_attach.clone());
    let tok2 = model.core.pending_attach_token().expect("retry token");
    model.core.attach_in_flight = true;
    let snap = SessionSnapshot {
        meta: SessionMeta {
            id: SessionId::new("ses-first"),
            name: None,
            cwd: PathBuf::from("/workspace"),
            git_branch: None,
            git_dirty: None,
            created_at_ms: 1,
            updated_at_ms: 1,
            model: route.clone(),
            effort: Effort::High,
            auto_effort: pled_harness_types::AutoEffortMode::Off,
            mode: Mode::Build,
            first_prompt: None,
            zdr: false,
            pinned: false,
            fusion: None,
            attached: Vec::new(),
            parent_session: None,
            branched_from_seq: None,
        },
        agents: Vec::new(),
        next_agent: None,
        plan: Plan::default(),
        tasks: Vec::new(),
        usage: UsageTotals::default(),
        transcript: Vec::new(),
        has_more_history: false,
        pending_permissions: Vec::new(),
        pending_questions: Vec::new(),
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: Vec::new(),
        monitors: Vec::new(),
        instructions: Default::default(),
        seq: 1,
    };
    let _ = hooks::handle_core_bg_response(
        super::GuiBg::AttachFinished {
            context: ctx2,
            token: tok2,
            request_client_context: ClientEventContext::unscoped(),
            client_context: ClientEventContext::unscoped(),
            attach: retry_attach,
            result: Ok(snap),
        },
        &mut model.core,
        GuiHookContext::default(),
    );

    assert!(!model.needs_first_run());
    assert!(model.core.onboarding.is_none());
    let prefs = model.core.take_prefs_write().expect("prefs delta written");
    assert_eq!(prefs.model.as_deref(), Some("openai/gpt-5.4"));

    // Verify toast clearing helper drops floating error cards on user action.
    model.core.push_toast(
        ToastLevel::Error,
        "turn failed".to_owned(),
        Some("request failed (404): This model is no longer available".to_owned()),
        Instant::now(),
    );
    assert!(model.has_toasts());
    assert!(model.clear_toasts());
    assert!(!model.has_toasts());
    assert!(!model.clear_toasts());

    drop(model);
    rt.shutdown();
}

#[test]
fn logout_auth_status_reply_updates_settings_providers_and_flips_oauth_to_sign_in() {
    use std::path::PathBuf;

    use pled_harness_config::Paths;
    use pled_harness_config::registry::SettingsTab;
    use pled_harness_types::{AuthState, ProviderAuthInfo, Reply};

    use crate::shell::overlays::build_settings_input;
    use crate::views::{ProviderRowAction, classify_provider_row};

    use super::observe::mark_bg_dirty;
    use super::{AppModel, AppUpdate, BridgeRuntime, GuiBg, GuiHookContext, hooks};

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut model = AppModel::new(
        Config::default(),
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );

    let oauth = |state: AuthState| ProviderAuthInfo {
        id: "openai".to_owned(),
        display_name: "OpenAI".to_owned(),
        auth_kind: "oauth".to_owned(),
        detail: "ChatGPT OAuth".to_owned(),
        recommended: true,
        state,
        accounts: Vec::new(),
        active: None,
    };
    let local = ProviderAuthInfo {
        id: "ollama".to_owned(),
        display_name: "Ollama".to_owned(),
        auth_kind: "local".to_owned(),
        detail: "Local Ollama instance".to_owned(),
        recommended: false,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    };

    // Initial state: OpenAI signed in, Ollama local.
    model.core.auth_providers = vec![oauth(AuthState::Configured), local.clone()];
    let before = build_settings_input(&model, SettingsTab::Providers);
    assert_eq!(
        classify_provider_row(&before.providers[0]),
        ProviderRowAction::SignedIn
    );
    assert_eq!(
        classify_provider_row(&before.providers[1]),
        ProviderRowAction::LocalNoSignIn
    );

    // Logout reply returns `Reply::AuthStatus` with OpenAI flipped to `NotConfigured`.
    let bg = GuiBg::Reply {
        scope: pled_harness_app::app::ReplyScope::Global {
            context: model.core.ui_context(),
        },
        kind: None,
        global_refresh: false,
        res: Ok(Reply::AuthStatus {
            providers: vec![oauth(AuthState::NotConfigured), local],
        }),
    };
    let mut update = AppUpdate::default();
    mark_bg_dirty(&bg, &mut update);
    let _ = hooks::handle_core_bg_response(bg, &mut model.core, GuiHookContext::default());

    assert!(update.auth);
    assert!(update.settings);
    let after = build_settings_input(&model, SettingsTab::Providers);
    assert_eq!(
        classify_provider_row(&after.providers[0]),
        ProviderRowAction::SignedOut
    );
    assert_eq!(
        classify_provider_row(&after.providers[1]),
        ProviderRowAction::LocalNoSignIn
    );

    drop(model);
    rt.shutdown();
}

#[test]
fn transport_evicted_and_rate_limit_events_fold_into_app_update_and_prefs() {
    use pled_harness_client::{ClientEvent, ClientEventContext, ClientOptions};
    use pled_harness_config::Paths;
    use pled_harness_types::{Event, RateWindowInfo};

    use crate::app::AppUpdate;

    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    crate::app::eviction::save_eviction_notice_dismissed(&paths, false).expect("save gui prefs");

    let mut rt = crate::app::BridgeRuntime::start().expect("bridge runtime");
    let mut client = ClientOptions::new(paths.clone(), "test");
    client.spawn_daemon = false;
    let mut model = crate::app::AppModel::from_options(
        crate::GuiOptions {
            client,
            config: Config::default(),
            attach: pled_harness_types::Attach::Latest {
                cwd: dir.path().to_path_buf(),
            },
            attach_overrides: Vec::new(),
            initial_prompt: None,
            cwd: dir.path().to_path_buf(),
            app_version: "test".to_owned(),
            remote: None,
            pair_code: None,
        },
        rt.handle().clone(),
    );

    let now = Instant::now();
    model.core.awaiting_snapshot = false;
    let mut update1 = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: ClientEventContext::unscoped(),
            seq: 1,
            event: Event::TransportRateLimit {
                provider: "claude-sub".to_owned(),
                windows: vec![RateWindowInfo {
                    id: "five_hour".to_owned(),
                    utilization: 0.18,
                    resets_at: Some(1_760_562_000),
                }],
            },
        },
        now,
        &mut update1,
    );
    assert!(update1.chrome);
    assert!(update1.rail);
    assert_eq!(
        model
            .core
            .transport_rate_limits
            .get("claude-sub")
            .map(Vec::len),
        Some(1)
    );

    // First TransportEvicted raises eviction_notice; second does not.
    let mut update2 = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: ClientEventContext::unscoped(),
            seq: 2,
            event: Event::TransportEvicted {
                provider: "claude-sub".to_owned(),
                cap: 2,
            },
        },
        now,
        &mut update2,
    );
    assert_eq!(
        update2.eviction_notice,
        Some(crate::app::EvictionNotice {
            provider: "claude-sub".to_owned(),
            cap: 2,
        })
    );

    let mut update3 = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: ClientEventContext::unscoped(),
            seq: 3,
            event: Event::TransportEvicted {
                provider: "claude-sub".to_owned(),
                cap: 2,
            },
        },
        now,
        &mut update3,
    );
    assert_eq!(update3.eviction_notice, None);

    drop(model);
    rt.shutdown();
}

#[test]
fn visible_session_turn_error_suppresses_toast_while_other_session_raises_toast() {
    use pled_harness_client::{ClientEvent, ClientEventContext, ClientOptions};
    use pled_harness_config::Paths;
    use pled_harness_types::{
        AgentId, Config, Effort, Event, ModelRoute, SessionId, SessionMeta, ToastLevel,
        TranscriptItem, TranscriptKind, TurnId, TurnStop,
    };

    use crate::app::AppUpdate;
    use crate::overlays::sessions::SessionStatus;

    let dir = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    let mut rt = crate::app::BridgeRuntime::start().expect("bridge runtime");
    let mut client = ClientOptions::new(paths, "test");
    client.spawn_daemon = false;
    let mut model = crate::app::AppModel::from_options(
        crate::GuiOptions {
            client,
            config: Config::default(),
            attach: pled_harness_types::Attach::Latest {
                cwd: dir.path().to_path_buf(),
            },
            attach_overrides: Vec::new(),
            initial_prompt: None,
            cwd: dir.path().to_path_buf(),
            app_version: "test".to_owned(),
            remote: None,
            pair_code: None,
        },
        rt.handle().clone(),
    );

    let visible_id = SessionId::new("ses_visible");
    let other_id = SessionId::new("ses_other");
    let mut meta = SessionMeta::new(
        visible_id.clone(),
        dir.path().to_path_buf(),
        ModelRoute::new("opencode", "beam-free"),
    );
    meta.effort = Effort::Medium;
    model.core.session.meta = Some(meta);
    model.core.event_connection_epoch = 1;
    model.core.event_session_epoch = 1;
    model.core.awaiting_snapshot = false;

    let visible_ctx = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(visible_id.clone()),
    };
    let now = Instant::now();

    // Daemon emits the inline failure notice followed by TurnEnded(Failed) for the visible session.
    let mut notice_update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: visible_ctx.clone(),
            seq: 1,
            event: Event::ItemAdded(TranscriptItem {
                seq: 1,
                agent: AgentId::main(),
                ts_ms: 100,
                kind: TranscriptKind::Notice {
                    level: ToastLevel::Error,
                    text: "turn failed: request failed: request failed (410): ModelDeprecated: Model beam-free has been deprecated".to_owned(),
                },
            }),
        },
        now,
        &mut notice_update,
    );
    assert!(notice_update.transcript);

    let mut turn_update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: visible_ctx,
            seq: 2,
            event: Event::TurnEnded {
                agent: AgentId::main(),
                turn: TurnId::new("turn_1"),
                usage: None,
                stop: TurnStop::Failed {
                    message: "request failed: request failed (410): ModelDeprecated: Model beam-free has been deprecated".to_owned(),
                },
            },
        },
        now,
        &mut turn_update,
    );
    assert!(
        !turn_update.toasts,
        "visible-session turn error must not raise a toast"
    );
    assert!(
        model.core.toasts.is_empty(),
        "visible-session turn error must leave toasts empty"
    );
    assert_eq!(model.session_status(&visible_id), SessionStatus::Failed);

    // TurnEnded(Failed) for another session (not tied to the visible transcript) MUST raise a toast.
    let other_ctx = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(other_id.clone()),
    };
    let mut other_update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: other_ctx,
            seq: 3,
            event: Event::TurnEnded {
                agent: AgentId::main(),
                turn: TurnId::new("turn_2"),
                usage: None,
                stop: TurnStop::Failed {
                    message:
                        "request failed (400): Model kimi-k2.7-code isn't included in OpenCode Go"
                            .to_owned(),
                },
            },
        },
        now,
        &mut other_update,
    );
    assert!(
        other_update.toasts,
        "other-session turn error must raise a toast"
    );
    assert_eq!(model.core.toasts.len(), 1);
    let toast = &model.core.toasts[0];
    assert_eq!(toast.level, ToastLevel::Error);
    assert_eq!(toast.title, "turn failed");
    assert_eq!(
        toast.detail.as_deref(),
        Some("request failed (400): Model kimi-k2.7-code isn't included in OpenCode Go")
    );
    assert_eq!(model.session_status(&other_id), SessionStatus::Failed);

    // Non-transcript errors (daemon / login / Event::Toast) continue to raise toasts.
    let mut toast_update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Event {
            context: ClientEventContext {
                connection_epoch: 1,
                session_epoch: 1,
                session: Some(visible_id),
            },
            seq: 4,
            event: Event::Toast {
                level: ToastLevel::Error,
                title: "Daemon warning".to_owned(),
                detail: Some("disk full".to_owned()),
            },
        },
        now,
        &mut toast_update,
    );
    assert!(toast_update.toasts);
    assert_eq!(model.core.toasts.len(), 2);

    drop(model);
    rt.shutdown();
}

#[test]
fn beginner_locked_effort_prefers_xhigh_then_high_then_highest() {
    use pled_harness_types::Effort;

    assert_eq!(
        super::beginner_locked_effort(Some(&[
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::XHigh,
            Effort::Max,
        ])),
        Some(Effort::XHigh)
    );
    assert_eq!(
        super::beginner_locked_effort(Some(&[Effort::Low, Effort::Medium, Effort::High])),
        Some(Effort::High)
    );
    assert_eq!(
        super::beginner_locked_effort(Some(&[Effort::Low, Effort::Medium])),
        Some(Effort::Medium)
    );
    assert_eq!(super::beginner_locked_effort(Some(&[])), None);
    assert_eq!(super::beginner_locked_effort(None), Some(Effort::XHigh));
}

#[test]
fn failed_upload_and_user_message_restore_full_draft_and_drain_retries() {
    use std::path::PathBuf;
    use std::sync::Arc;

    use pled_harness_client::{ClientError, ClientEvent, ClientEventContext};
    use pled_harness_config::Paths;
    use pled_harness_types::{Reply, Request, SessionId, ToastLevel};

    use super::{AppModel, AppUpdate, BridgeRuntime, GuiBg, RestoredDraft, file_upload};
    use crate::composer::{ComposerFile, ComposerImage};

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut model = AppModel::new(
        Config::default(),
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );
    let session_id = SessionId::new("s-1");
    model.core.session.meta = Some(pled_harness_types::SessionMeta::new(
        session_id.clone(),
        PathBuf::from("/workspace"),
        pled_harness_types::ModelRoute::new("openai", "gpt-5"),
    ));
    model.core.event_connection_epoch = 1;
    model.core.event_session_epoch = 1;
    model.core.awaiting_snapshot = false;
    let visible_ctx = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(session_id),
    };
    let sample_draft = |label: &str| RestoredDraft {
        text: label.to_owned(),
        images: vec![ComposerImage {
            bytes: Arc::from([1u8, 2, 3]),
            mime: "image/png".to_owned(),
            name: Some(format!("{label}.png")),
            path: None,
            uploaded: None,
        }],
        files: vec![ComposerFile {
            path: None,
            name: format!("{label}.txt"),
            size_bytes: Some(5),
            is_dir: false,
            uploaded: None,
            inline_bytes: Some(Arc::from(&b"hello"[..])),
        }],
    };

    // 1. Upload failure restores full draft (text + images + files) and removes in-flight entry.
    let draft_up = sample_draft("upload-fail");
    model.record_in_flight_draft("msg-up".to_owned(), draft_up.clone());
    let mut update = AppUpdate::default();
    model.fold_uploads_done(
        file_upload::UploadsDone {
            context: model.core.session_context(),
            request: Request::UserMessage {
                text: draft_up.text.clone(),
                images: Vec::new(),
                message_id: Some("msg-up".to_owned()),
                attachments: Vec::new(),
                files: Vec::new(),
            },
            host: String::new(),
            send_now: false,
            result: Err(file_upload::UploadFailure {
                name: "upload-fail.png".to_owned(),
                error: ClientError::Daemon("boom".to_owned()),
            }),
        },
        Instant::now(),
        &mut update,
    );
    assert_eq!(update.restored_drafts, vec![draft_up]);
    assert!(model.in_flight_drafts.is_empty());
    assert!(update.toasts);

    // 2. Failed UserMessageDone drains retry_requests and restores full draft.
    let draft_fail = sample_draft("send-fail");
    model.record_in_flight_draft("msg-fail".to_owned(), draft_fail.clone());
    let req_fail = Request::UserMessage {
        text: draft_fail.text.clone(),
        images: Vec::new(),
        message_id: Some("msg-fail".to_owned()),
        attachments: Vec::new(),
        files: Vec::new(),
    };
    let ticket = model
        .core
        .session
        .begin_user_message(model.core.session_context(), req_fail);
    let mut fail_update = AppUpdate::default();
    let ctx = model.hook_context();
    let bg = GuiBg::UserMessageDone {
        ticket,
        client_context: visible_ctx.clone(),
        result: Err(ClientError::Disconnected),
    };
    let (_, effects) = super::hooks::handle_core_bg_response(bg, &mut model.core, ctx);
    model.apply_hook_effects(effects, &mut fail_update);
    assert!(model.core.session.has_retry_request());
    model.drain_failed_retries(false, Instant::now(), &mut fail_update);
    assert!(!model.core.session.has_retry_request());
    assert_eq!(fail_update.restored_drafts, vec![draft_fail]);
    assert!(model.in_flight_drafts.is_empty());

    // 3. Disconnect with an in-flight user message drains retry_requests, restores draft, and toasts.
    model.core.toasts.clear();
    let draft_dc = sample_draft("dc-fail");
    model.record_in_flight_draft("msg-dc".to_owned(), draft_dc.clone());
    let req_dc = Request::UserMessage {
        text: draft_dc.text.clone(),
        images: Vec::new(),
        message_id: Some("msg-dc".to_owned()),
        attachments: Vec::new(),
        files: Vec::new(),
    };
    let _ticket_dc = model
        .core
        .session
        .begin_user_message(model.core.session_context(), req_dc);
    let mut dc_update = AppUpdate::default();
    let prev_toasts = model.core.toasts.len();
    model.fold_client_event(
        ClientEvent::Disconnected {
            context: ClientEventContext {
                connection_epoch: 1,
                session_epoch: 1,
                session: Some(SessionId::new("s-1")),
            },
            reason: "socket closed".to_owned(),
        },
        Instant::now(),
        &mut dc_update,
    );
    assert!(!model.core.session.has_retry_request());
    assert_eq!(dc_update.restored_drafts, vec![draft_dc]);
    assert!(model.core.toasts.len() > prev_toasts);
    assert!(
        model
            .core
            .toasts
            .iter()
            .any(|t| t.level == ToastLevel::Warn)
    );

    // 4. Ok(Reply::Ok) removes the in-flight draft immediately.
    let draft_ok = sample_draft("ok");
    model.record_in_flight_draft("msg-ok".to_owned(), draft_ok.clone());
    let req_ok = Request::UserMessage {
        text: draft_ok.text,
        images: Vec::new(),
        message_id: Some("msg-ok".to_owned()),
        attachments: Vec::new(),
        files: Vec::new(),
    };
    let ticket_ok = model
        .core
        .session
        .begin_user_message(model.core.session_context(), req_ok);
    let ok_msg_id = match &ticket_ok.request {
        Request::UserMessage { message_id, .. } => message_id.clone(),
        _ => None,
    };
    let ok_ctx = model.hook_context();
    let _ = super::hooks::handle_core_bg_response(
        GuiBg::UserMessageDone {
            ticket: ticket_ok,
            client_context: visible_ctx,
            result: Ok(Reply::Ok),
        },
        &mut model.core,
        ok_ctx,
    );
    let _ = model.take_in_flight_draft(ok_msg_id.as_deref());
    assert!(model.in_flight_drafts.is_empty());

    drop(model);
    rt.shutdown();
}

#[test]
fn connected_version_change_sets_toast_update_and_leaves_session_empty() {
    use std::path::PathBuf;

    use pled_harness_client::{
        ClientEvent, ClientEventContext, DaemonOutcome, DaemonVersionChange,
    };
    use pled_harness_config::Paths;
    use pled_harness_types::{Plan, SessionId, SessionMeta, SessionSnapshot, ToastLevel};

    use super::{AppModel, AppUpdate, BridgeRuntime};

    let mut rt = BridgeRuntime::start().expect("bridge runtime");
    let scratch = tempfile::tempdir().expect("scratch dir");
    let mut model = AppModel::new(
        Config::default(),
        Paths::under(scratch.path()),
        PathBuf::from("/workspace"),
        rt.handle().clone(),
    );
    let session_id = SessionId::new("ses_upd");
    let meta = SessionMeta::new(
        session_id.clone(),
        PathBuf::from("/workspace"),
        pled_harness_types::ModelRoute::new("openai", "gpt-5"),
    );
    model.core.session.meta = Some(meta.clone());
    model.core.event_connection_epoch = 1;
    model.core.event_session_epoch = 1;
    model.core.awaiting_snapshot = false;

    let ctx = ClientEventContext {
        connection_epoch: 1,
        session_epoch: 1,
        session: Some(session_id),
    };
    let now = Instant::now();
    let mut update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Connected {
            context: ctx.clone(),
            daemon_version: "1.3.0".to_owned(),
            pid: 42,
            version_change: Some(DaemonVersionChange {
                daemon_version: "1.2.1".to_owned(),
                daemon_protocol: 38,
                client_version: "1.3.0".to_owned(),
                client_protocol: 39,
                outcome: DaemonOutcome::Restarted,
            }),
        },
        now,
        &mut update,
    );
    assert!(update.toasts, "version change must trigger toast timer");
    assert_eq!(model.core.toasts.len(), 1);
    assert_eq!(model.core.toasts[0].level, ToastLevel::Info);
    assert!(model.core.toasts[0].auto_dismiss_ttl().is_some());
    assert!(model.core.session.transcript.cells.is_empty());
    assert!(model.is_empty_session());

    let mut snap_update = AppUpdate::default();
    model.fold_client_event(
        ClientEvent::Snapshot {
            context: ctx,
            snapshot: Box::new(SessionSnapshot {
                meta,
                agents: Vec::new(),
                next_agent: None,
                plan: Plan::default(),
                tasks: Vec::new(),
                usage: Default::default(),
                transcript: Vec::new(),
                has_more_history: false,
                pending_permissions: Vec::new(),
                pending_questions: Vec::new(),
                turn_active: false,
                active_turn: None,
                terminal_turn: None,
                terminal_error: None,
                cron_jobs: Vec::new(),
                monitors: Vec::new(),
                instructions: Default::default(),
                seq: 1,
            }),
        },
        now,
        &mut snap_update,
    );
    assert!(model.core.session.transcript.cells.is_empty());
    assert!(model.is_empty_session());
    assert_eq!(model.core.toasts.len(), 1);

    drop(model);
    rt.shutdown();
}
