use std::collections::HashMap;
use std::path::Path;

use pled_harness_types::{
    AuthState, LocalModelStatus, MemoryOutcome, MemoryScopeStatus, ModelFlags, ModelRoute,
    ProviderAuthInfo,
};

use super::*;

fn status() -> MemoryStatus {
    MemoryStatus {
        cwd: "/project/a".into(),
        revision: 1,
        busy: false,
        job_id: 0,
        embedder: MemoryEmbedder::Local,
        embedding_model: String::new(),
        local_model: "potion-base-8M".into(),
        local_models: vec![LocalModelStatus {
            id: "potion-base-8M".into(),
            bytes: 30_920_628,
            license: "MIT".into(),
            installed: false,
        }],
        active_embedder: None,
        unavailable: None,
        scopes: vec![MemoryScopeStatus {
            scope: "global".into(),
            entries: 12,
            vectors: 10,
            stale: 2,
        }],
        job: None,
        outcome: None,
    }
}

fn page(status: Option<&MemoryStatus>) -> MemoryPageModel {
    page_model(status, Path::new("/project/a"), &[])
}

fn model(provider: &str, id: &str, kind: ModelKind) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: id.to_owned(),
        kind,
        ..ModelInfo::default()
    }
}

#[test]
fn a_late_status_never_shows_another_projects_counts_or_job() {
    let mut other = status();
    other.cwd = "/project/b".into();
    other.scopes[0].entries = 999;
    other.job = Some(MemoryJob::Reindex);
    other.job_id = 42;
    other.outcome = Some(MemoryOutcome {
        ok: false,
        message: "other project".into(),
    });
    let m = page(Some(&other));
    assert!(m.index.is_empty() && m.outcome.is_none());
    assert!(!m.can_download && !m.can_reindex && m.cancel_job_id.is_none());
    assert_eq!(m, page(None));
    let matching = page_model(Some(&other), Path::new("/project/b"), &[]);
    assert!(matching.index[0].contains("999"));
    assert_eq!(matching.cancel_job_id, Some(42));
}

#[test]
fn before_the_daemon_answers_nothing_can_be_clicked() {
    let m = page(None);
    assert!(!m.can_download && !m.can_reindex && !m.show_download && m.cancel_job_id.is_none());
}

#[test]
fn a_missing_local_model_offers_the_download_with_its_size() {
    let m = page(Some(&status()));
    assert!(m.show_download && m.can_download);
    assert_eq!(m.download_label, "Download local model (≈31 MB)");
    assert!(!m.can_reindex);
    assert_eq!(m.index, ["global: 12 entries, 10 vectors, 2 stale"]);
    assert_eq!(
        m.local_model.as_deref(),
        Some("potion-base-8M · 30.9 MB · MIT · not downloaded")
    );
}

#[test]
fn a_download_in_flight_shows_progress_and_only_allows_cancel() {
    let mut s = status();
    s.job_id = 7;
    s.job = Some(MemoryJob::Download {
        model: "potion-base-8M".into(),
        file: "model.safetensors".into(),
        done: 15_460_314,
        total: 30_920_628,
    });
    let m = page(Some(&s));
    let p = m.progress.expect("progress");
    assert!((p.ratio - 0.5).abs() < 1e-6);
    assert_eq!(p.label, "50% · model.safetensors");
    assert!(!m.can_download && !m.can_reindex && !m.reindexing);
    assert_eq!(m.cancel_job_id, Some(7));
}

#[test]
fn another_projects_busy_slot_blocks_starts_but_cannot_be_cancelled() {
    let mut s = status();
    s.busy = true;
    s.active_embedder = Some("local:potion-base-8M".into());
    let m = page(Some(&s));
    assert!(m.show_download);
    assert!(!m.can_download && !m.can_reindex && m.cancel_job_id.is_none());
}

#[test]
fn an_installed_model_can_rebuild_then_cancel_then_start_again() {
    let mut s = status();
    s.local_models[0].installed = true;
    s.active_embedder = Some("local:potion-base-8M".into());
    let m = page(Some(&s));
    assert!(!m.show_download && !m.can_download);
    assert!(m.can_reindex && m.cancel_job_id.is_none());
    s.job = Some(MemoryJob::Reindex);
    s.job_id = 9;
    let busy = page(Some(&s));
    assert!(busy.reindexing && !busy.can_reindex && busy.cancel_job_id == Some(9));
    s.job = None;
    s.job_id = 0;
    s.outcome = Some(MemoryOutcome {
        ok: false,
        message: "Cancelled".into(),
    });
    let finished = page(Some(&s));
    assert!(finished.can_reindex && finished.cancel_job_id.is_none());
    assert_eq!(finished.outcome.unwrap().text, "Cancelled");
}

#[test]
fn download_and_reindex_outcomes_preserve_success_error_and_cancel_details() {
    let mut s = status();
    for (ok, message) in [
        (true, "Installed potion-base-8M"),
        (true, "Rebuilt 12 vectors"),
        (false, "Download failed: timeout"),
        (false, "Reindex failed: denied"),
        (false, "Cancelled"),
    ] {
        s.outcome = Some(MemoryOutcome {
            ok,
            message: message.into(),
        });
        let m = page(Some(&s));
        assert_eq!(
            m.outcome,
            Some(OutcomeLine {
                ok,
                text: message.into()
            })
        );
        assert!(m.can_download && m.cancel_job_id.is_none());
    }
}

#[test]
fn off_hides_downloads_and_disables_reindex_even_with_a_stale_active_embedder() {
    let mut s = status();
    s.embedder = MemoryEmbedder::Off;
    s.active_embedder = Some("local:potion-base-8M".into());
    let m = page(Some(&s));
    assert!(!m.show_download && !m.can_download && !m.can_reindex);
    assert_eq!(m.in_use.as_deref(), Some("Recall is keyword-only"));
}

#[test]
fn embedding_choices_follow_availability_session_zdr_and_strict_zdr() {
    let mut trusted = model("openai", "trusted", ModelKind::Embedding);
    trusted.privacy.zdr = Some(true);
    let models = vec![
        model("openai", "chat", ModelKind::Chat),
        model("openai", "rerank", ModelKind::Rerank),
        trusted.clone(),
        trusted,
        model("openai", "flagged", ModelKind::Embedding),
        model("openai", "unknown", ModelKind::Embedding),
        model("signed-out", "trusted", ModelKind::Embedding),
        model("missing", "unknown", ModelKind::Embedding),
    ];
    let signed_out = ProviderAuthInfo {
        id: "signed-out".into(),
        display_name: "Signed out".into(),
        auth_kind: "api_key".into(),
        detail: String::new(),
        recommended: false,
        state: AuthState::NotConfigured,
        accounts: Vec::new(),
        active: None,
    };
    let providers = [
        ProviderAuthInfo {
            id: "openai".into(),
            state: AuthState::Configured,
            ..signed_out.clone()
        },
        signed_out,
    ];
    let mut config = Config::default();
    let flags = HashMap::from([(
        "openai/flagged".into(),
        ModelFlags {
            zdr_capable: true,
            ..ModelFlags::default()
        },
    )]);
    for (session_zdr, strict_zdr, expected) in [
        (
            false,
            false,
            vec!["", "openai/flagged", "openai/trusted", "openai/unknown"],
        ),
        (true, false, vec!["", "openai/flagged", "openai/trusted"]),
        (false, true, vec!["", "openai/trusted"]),
        (true, true, vec!["", "openai/trusted"]),
    ] {
        config.privacy.zdr_only = strict_zdr;
        let options = embedding_model_options(&models, &providers, &flags, session_zdr, &config);
        let values: Vec<&str> = options.iter().map(|o| o.value.as_ref()).collect();
        assert_eq!(values, expected);
    }
    config.privacy.zdr_only = false;
    config.zdr = ZdrMode::Always;
    config.provider.allowed_models = vec!["openai/flagged".into(), "openai/unknown".into()];
    config.memory.embedding_model = "openai/trusted".into();
    let options = embedding_model_options(&models, &providers, &flags, false, &config);
    let values: Vec<&str> = options.iter().map(|o| o.value.as_ref()).collect();
    assert_eq!(values, ["", "openai/flagged"]);
}

#[test]
fn a_saved_but_forbidden_route_cannot_rebuild() {
    let mut s = status();
    s.embedder = MemoryEmbedder::Provider;
    s.embedding_model = "blocked/embed".into();
    s.active_embedder = Some("blocked/embed".into());
    let mut options = vec![SelectOptionItem::from_raw("")];
    assert!(!page_model(Some(&s), &s.cwd, &options).can_reindex);
    options.push(SelectOptionItem::from_raw("blocked/embed"));
    assert!(page_model(Some(&s), &s.cwd, &options).can_reindex);
}

#[test]
fn both_locales_render_memory_states_in_an_isolated_process() {
    const CHILD: &str = "PLED_MEMORY_LOCALE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "views::settings_memory_logic::settings_memory_logic_tests::both_locales_render_memory_states_in_an_isolated_process", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    for (locale, waiting, index, state, download, off) in [
        (
            "en",
            "waiting for the daemon…",
            "global: 12 entries, 10 vectors, 2 stale",
            "not downloaded",
            "Download local model (≈31 MB)",
            "Recall is keyword-only",
        ),
        (
            "ru",
            "ждём ответа daemon…",
            "общая: 12 записей, 10 векторов, 2 устаревших",
            "не скачана",
            "Скачать локальную модель (≈31 МБ)",
            "Поиск по памяти — только по ключевым словам",
        ),
    ] {
        pled_harness_i18n::set_language(locale);
        assert_eq!(page(None).embedder, waiting);
        let mut s = status();
        let m = page(Some(&s));
        assert_eq!(m.index, [index]);
        assert!(m.local_model.unwrap().ends_with(state));
        assert_eq!(m.download_label, download);
        s.embedder = MemoryEmbedder::Off;
        assert_eq!(page(Some(&s)).in_use.as_deref(), Some(off));
        let localizer = pled_harness_i18n::Localizer::load(locale, &Default::default()).0;
        let labels = if locale == "ru" {
            [
                ("settings-memory-heading", "Семантический поиск по памяти"),
                ("settings-memory-reindex", "Перестроить индекс"),
                ("settings-memory-reindexing", "Перестраиваем…"),
                ("settings-memory-cancel", "Отменить"),
                ("settings-memory-not-set", "не задана"),
                ("settings-memory-scope-project", "проект"),
            ]
        } else {
            [
                ("settings-memory-heading", "Semantic recall"),
                ("settings-memory-reindex", "Rebuild index"),
                ("settings-memory-reindexing", "Rebuilding…"),
                ("settings-memory-cancel", "Cancel"),
                ("settings-memory-not-set", "not set"),
                ("settings-memory-scope-project", "project"),
            ]
        };
        for (key, expected) in labels {
            assert_eq!(
                localizer.get(key, &[]).as_deref(),
                Some(expected),
                "{locale}: {key}"
            );
        }
        s.scopes[0].entries = 1;
        s.scopes[0].vectors = 1;
        s.scopes[0].stale = 1;
        assert_eq!(
            page(Some(&s)).index[0],
            if locale == "ru" {
                "общая: 1 запись, 1 вектор, 1 устаревший"
            } else {
                "global: 1 entry, 1 vector, 1 stale"
            },
        );
        s.embedder = MemoryEmbedder::Provider;
        assert!(!page(Some(&s)).embedder.contains("settings-memory-"));
        s.embedding_model = "openai/embed".into();
        s.active_embedder = Some("openai/embed".into());
        assert!(page(Some(&s)).in_use.unwrap().contains("openai/embed"));
        s.active_embedder = None;
        s.unavailable = Some("diagnostic".into());
        assert!(page(Some(&s)).in_use.unwrap().contains("diagnostic"));
        s.scopes[0].scope = "project".into();
        s.scopes[0].stale = 0;
        s.local_models[0].installed = true;
        assert!(!page(Some(&s)).index[0].contains("settings-memory-"));
    }
}
