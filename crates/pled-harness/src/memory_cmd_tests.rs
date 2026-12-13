use std::process::Command;

use pled_harness_memory::{Kind, MemoryError, NewEntry, Scope};

use super::*;

fn env() -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    (dir, paths)
}

#[test]
fn cli_memory_in_both_languages() {
    // Each locale gets a separate process: changing the global translator cannot race tests.
    for language in ["en", "ru"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cli::memory_cmd::memory_cmd_tests::localized_cli_child",
                "--nocapture",
            ])
            .env("PLED_MEMORY_TEST_LOCALE", language)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{language}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed;"),
            "the locale child must actually run"
        );
    }
}

struct TestEmbedder;

impl Embedder for TestEmbedder {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
    }

    fn id(&self) -> &str {
        "test-embedding-model"
    }
}

#[tokio::test]
async fn localized_cli_child() {
    let Ok(language) = std::env::var("PLED_MEMORY_TEST_LOCALE") else {
        return;
    };
    pled_harness_i18n::set_language(&language);
    let russian = language == "ru";
    let (dir, paths) = env();
    let cli_store = store_for(&paths).unwrap();
    let shared = pled_harness_tools::builtin::memory::store_for_dirs(
        paths.config_file.parent().unwrap(),
        &std::env::current_dir().unwrap(),
    );
    assert!(Arc::ptr_eq(&cli_store, &shared));
    let mut config = Config::default();
    // A missing off guard must fail before creating an HTTP client, never use the network.
    config.provider.proxy = Some("unsupported-proxy://localhost".into());
    let mut out = Vec::new();
    status(&config, &paths, &mut out).await.unwrap();
    let text = String::from_utf8(std::mem::take(&mut out)).unwrap();
    for fragment in if russian {
        ["выключен", "potion-base-8M", "не скачана"]
    } else {
        ["off", "potion-base-8M", "not downloaded"]
    } {
        assert!(text.contains(fragment), "{text}");
    }
    assert!(!local::models_dir(&paths.data_dir).exists());
    assert_eq!(
        human_bytes(30_920_628),
        if russian { "30.9 МБ" } else { "30.9 MB" }
    );
    assert_eq!(human_bytes(202), if russian { "1 КБ" } else { "1 KB" });

    let unknown = download(Some("nope".into()), &config, &paths, &mut out)
        .await
        .unwrap_err();
    assert!(
        unknown.to_string().contains(if russian {
            "неизвестная локальная модель"
        } else {
            "unknown local model"
        }),
        "{unknown}"
    );
    assert!(unknown.to_string().contains("nope"));
    for model in [None, Some("potion-base-8M".into())] {
        let err = download(model, &config, &paths, &mut out)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains(if russian {
                "выключен"
            } else {
                "is off"
            }),
            "{err}"
        );
        assert!(out.is_empty());
        assert!(!local::models_dir(&paths.data_dir).exists());
    }
    let err = reindex(&config, &paths, &mut out).await.unwrap_err();
    assert!(
        err.to_string().contains(if russian {
            "выключен"
        } else {
            "is off"
        }),
        "{err}"
    );

    config.provider.proxy = None;
    config.memory.embedder = MemoryEmbedder::Local;
    let err = reindex(&config, &paths, &mut out).await.unwrap_err();
    assert!(
        err.to_string().contains(if russian {
            "не скачана"
        } else {
            "not downloaded"
        }),
        "{err}"
    );
    assert!(!local::models_dir(&paths.data_dir).exists());
    config.memory.local_model = "unknown-local".into();
    let err = reindex(&config, &paths, &mut out).await.unwrap_err();
    assert!(
        err.to_string().contains(if russian {
            "неизвестная локальная модель"
        } else {
            "unknown local model"
        }),
        "{err}"
    );

    config.memory.embedder = MemoryEmbedder::Provider;
    config.memory.embedding_model.clear();
    let err = reindex(&config, &paths, &mut out).await.unwrap_err();
    assert!(
        err.to_string().contains(if russian {
            "не задан"
        } else {
            "is empty"
        }),
        "{err}"
    );
    // An unrecognized prefix is a bare model on the default provider, not
    // necessarily an unknown route. Resolve against an empty registry instead.
    let registry = ProviderRegistry::empty();
    let models_dir = local::models_dir(&paths.data_dir);
    let env = pled_harness_embed::ResolveEnv {
        registry: &registry,
        models_dir: &models_dir,
        runtime: tokio::runtime::Handle::current(),
    };
    let mut missing = config.memory.clone();
    missing.embedding_model = "nonexistent-provider/no-model".into();
    let err = pled_harness_embed::resolve(&missing, &env)
        .await
        .err()
        .unwrap();
    for (message, expected) in [
        (
            embed_error(&err),
            if russian {
                "неизвестный маршрут"
            } else {
                "unknown embedding model route"
            },
        ),
        (
            embed_error(&EmbedError::NotEmbeddingModel("test/image".into())),
            if russian {
                "не является embedding-моделью"
            } else {
                "is not an embedding model"
            },
        ),
        (
            local_error(&LocalError::ChecksumMismatch {
                file: "model.safetensors".into(),
                expected: "abcd".into(),
                got: "efgh".into(),
            }),
            if russian {
                "ничего не установлено"
            } else {
                "nothing was installed"
            },
        ),
        (
            provider_error(&ProviderError::ContentPolicy("filter".into())),
            if russian {
                "правилам контента: filter"
            } else {
                "content policy: filter"
            },
        ),
        (
            provider_error(&ProviderError::ContextLength("8192".into())),
            if russian {
                "размер контекста: 8192"
            } else {
                "context length exceeded: 8192"
            },
        ),
        (
            provider_error(&ProviderError::Rejected("invalid input".into())),
            if russian {
                "запрос эмбеддингов отклонён: invalid input"
            } else {
                "embedding request rejected: invalid input"
            },
        ),
        (
            provider_error(&ProviderError::Cancelled),
            if russian {
                "отменено"
            } else {
                "cancelled"
            },
        ),
    ] {
        assert!(message.contains(expected), "{message}");
    }
    out.clear();
    status(&config, &paths, &mut out).await.unwrap();
    let text = String::from_utf8(std::mem::take(&mut out)).unwrap();
    assert!(
        text.contains(if russian {
            "недоступен"
        } else {
            "unavailable"
        }),
        "{text}"
    );

    let mut help = MemoryAction::augment_subcommands(clap::Command::new("memory"));
    let text = help.render_long_help().to_string();
    assert!(
        text.contains(if russian { "Показать" } else { "Show" }),
        "{text}"
    );
    let download_help = help
        .find_subcommand_mut("download")
        .unwrap()
        .render_long_help()
        .to_string();
    assert!(
        download_help.contains(if russian {
            "Идентификатор модели"
        } else {
            "Model id"
        }),
        "{download_help}"
    );

    // Rebuilding with the same model must replace current vectors, not just fill gaps.
    let store = pled_harness_tools::builtin::memory::store_for_dirs(
        &dir.path().join("config"),
        &dir.path().join("project"),
    );
    for scope in [Scope::Global, Scope::Project] {
        store
            .write(
                scope,
                NewEntry::new(Kind::Fact, "Note", "Remember this fact"),
            )
            .unwrap();
    }
    let emb: Arc<dyn Embedder> = Arc::new(TestEmbedder);
    reindex_store(store.clone(), emb.clone(), &mut out)
        .await
        .unwrap();
    out.clear();
    reindex_store(store.clone(), emb, &mut out).await.unwrap();
    let text = String::from_utf8(std::mem::take(&mut out)).unwrap();
    assert_eq!(
        text.matches(if russian {
            "удалено векторов: 1"
        } else {
            "vectors dropped: 1"
        })
        .count(),
        2,
        "{text}"
    );
    assert!(
        text.contains(if russian {
            "Индекс построен"
        } else {
            "index built"
        }),
        "{text}"
    );
    assert!(text.contains("test-embedding-model"), "{text}");
    for fragment in if russian {
        [
            "общая память",
            "память проекта",
            "обработано: 1",
            "без вектора: 0",
        ]
    } else {
        ["global", "project", "embedded 1", "0 without a vector"]
    } {
        assert!(text.contains(fragment), "{text}");
    }
    assert!(!text.contains("stale"), "{text}");
    for state in store.index_status(Some("test-embedding-model")).unwrap() {
        assert_eq!(
            (state.entries, state.vectors, state.stale_vectors),
            (1, 1, 0)
        );
    }

    // Off also refuses an already-installed model, rather than silently accepting it.
    let spec = catalog::find("potion-base-8M").unwrap();
    let model_dir = spec.dir(&local::models_dir(&paths.data_dir));
    std::fs::create_dir_all(&model_dir).unwrap();
    for file in &spec.files {
        std::fs::File::create(model_dir.join(&file.name))
            .unwrap()
            .set_len(file.size)
            .unwrap();
    }
    config.memory.embedder = MemoryEmbedder::Local;
    download(Some(spec.id.clone()), &config, &paths, &mut out)
        .await
        .unwrap();
    let text = String::from_utf8(std::mem::take(&mut out)).unwrap();
    assert!(
        text.contains(if russian {
            "уже установлена"
        } else {
            "already installed"
        }),
        "{text}"
    );
    config.memory.embedder = MemoryEmbedder::Off;
    let err = download(Some(spec.id), &config, &paths, &mut out)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains(if russian {
            "выключен"
        } else {
            "is off"
        }),
        "{err}"
    );
    assert!(out.is_empty());
}
