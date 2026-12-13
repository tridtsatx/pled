//! One test in its own process: changing the global language cannot affect unit tests.
use pled_harness_config::{Paths, parse_with_report, registry, take_migration_notice};

#[test]
fn diagnostics_follow_the_display_language_without_reloading() {
    let (_, report) = parse_with_report(
        "[agents]\ndefault_model = 'old'\n[provider]\nmax_concurrent = 4\nmax_retries = 101\n\
         [limits]\nmax_tool_calls_per_turn = 5\n[ui]\nauto_coppy = true\nsomething_else_entirely = 42\n\
         thinking = true\n[context]\ncompaction_threshold = 7.0\n\
         tool_output_cap_chars = 500000\n[context.idle]\nwarm_for = 'forever'\n",
    )
    .unwrap();
    let (_, conflicts) = parse_with_report(
        "[provider]\nmax_concurrent = 4\n[limits]\nmax_provider_concurrency = 5\n\
         [ui]\nthinking = true\nshow_thinking = false\n",
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let invalid = [
        ("ui.show_thinking", "maybe", "invalid boolean", "логическое"),
        (
            "ui.folder_picker",
            "bad",
            "invalid option",
            "недопустимое значение",
        ),
        ("provider.max_retries", "oops", "invalid integer", "целое"),
        (
            "context.compaction_threshold",
            "oops",
            "invalid float",
            "число",
        ),
        ("ui.fusion", "oops", "invalid fusion", "пара"),
        (
            "provider.allowed_models",
            "oops",
            "invalid allowed_models",
            "allowed_models",
        ),
        ("remote.relay_url", "oops", "invalid relay", "адрес"),
        ("context.instruction_files", "a/b", "file name", "имя файла"),
        ("not.a.key", "", "unknown setting", "неизвестная настройка"),
    ]
    .map(|(key, value, en, ru)| (registry::validate(key, value).unwrap_err(), en, ru));
    let env =
        pled_harness_config::apply_env_overrides(&mut Default::default(), [("PLED_MODE", "oops")])
            .unwrap_err();
    let read = pled_harness_config::ConfigError::Read {
        path: "config.toml".into(),
        source: std::io::ErrorKind::PermissionDenied.into(),
    };
    let write = pled_harness_config::ConfigError::Write {
        path: "providers.toml".into(),
        source: std::io::ErrorKind::PermissionDenied.into(),
    };
    let socket = pled_harness_config::socket::SocketPathTooLong {
        path: "daemon.sock".into(),
        len: 150,
        max: 107,
    };
    let mut config = pled_harness_types::Config::default();
    config.provider.max_retries = 101;
    let setting = registry::validate_config(&config).unwrap_err();
    let edit = |text: &str, new| {
        std::fs::write(paths.providers_file(), text).unwrap();
        pled_harness_config::update_custom_provider(&paths, "local", "http://localhost", None, new)
            .unwrap_err()
    };
    let exists = edit("[providers.local]", true);
    let gone = edit("", false);
    let providers = edit("providers = 42", true);
    let provider = edit("[providers]\nlocal = 42", false);
    std::fs::write(paths.providers_file(), "[providers.local]\nmodels = 42").unwrap();
    let models = pled_harness_config::update_provider_overrides(
        &paths,
        "local",
        None,
        Some(("m", None, Some(true))),
    )
    .unwrap_err();
    for lang in ["en", "ru"] {
        pled_harness_i18n::set_language(lang);
        let check = |text: &str, en: &str, ru: &str| {
            let expected = if lang == "ru" { ru } else { en };
            assert!(
                text.contains(expected),
                "{lang}: {expected:?} missing in {text:?}"
            );
        };
        for (key, en, ru, args) in [
            (
                "ui.auto_coppy",
                "did you mean",
                "имели в виду",
                &["ui.auto_copy"][..],
            ),
            (
                "ui.something_else_entirely",
                "unknown key",
                "неизвестный ключ",
                &[],
            ),
            ("agents.default_model", "inherit", "наследуют", &[]),
            (
                "provider.max_concurrent",
                "deprecated",
                "устарел",
                &["limits.max_provider_concurrency = 4"],
            ),
            (
                "ui.thinking",
                "value was kept",
                "значение сохранено",
                &["ui.show_thinking"],
            ),
            (
                "limits.max_tool_calls_per_turn",
                "ignored",
                "игнорируется",
                &[],
            ),
            (
                "provider.max_retries",
                "out of range",
                "вне диапазона",
                &["101", "0..=100", "100"],
            ),
            (
                "context.compaction_threshold",
                "out of range",
                "вне диапазона",
                &["7", "0.1..=1"],
            ),
            (
                "context.tool_output_cap_chars",
                "exceeds",
                "превышает",
                &["500000", "context.default_context_window=128000"],
            ),
            (
                "context.idle.warm_for",
                "invalid duration",
                "длительность",
                &["forever", "30m"],
            ),
        ] {
            let text = report
                .issues
                .iter()
                .find(|i| i.key == key)
                .unwrap_or_else(|| panic!("missing {key}"))
                .to_string();
            assert!(text.starts_with(key));
            check(&text, en, ru);
            for arg in args {
                assert!(text.contains(arg), "{text}: missing {arg}");
            }
            if key == "provider.max_retries" {
                check(&text, "using 100", "используется 100");
            }
        }
        check(
            &env.to_string(),
            "invalid environment override PLED_MODE=oops",
            "переменной окружения PLED_MODE=oops",
        );
        check(
            &read.to_string(),
            "cannot read config.toml",
            "прочитать config.toml",
        );
        check(
            &write.to_string(),
            "cannot write providers.toml",
            "записать providers.toml",
        );
        check(&socket.to_string(), "150 bytes", "150 байт");
        check(
            &setting.to_string(),
            "invalid provider.max_retries",
            "ошибка в настройке provider.max_retries",
        );
        check(&exists.to_string(), "already exists", "уже есть");
        check(
            &gone.to_string(),
            "no longer exists",
            "больше не существует",
        );
        check(
            &providers.to_string(),
            "providers table",
            "таблица providers",
        );
        check(
            &provider.to_string(),
            "provider table",
            "таблица провайдера",
        );
        check(&models.to_string(), "array of models", "массив моделей");
        check(&conflicts.issues[0].to_string(), "in force", "действует");
        check(
            &conflicts.issues[1].to_string(),
            "remove ui.thinking",
            "удалите ui.thinking",
        );
        for (error, en, ru) in &invalid {
            check(&error.to_string(), en, ru);
        }
        std::fs::write(dir.path().join("config.toml.migrated"), "").unwrap();
        check(
            &take_migration_notice(&paths).unwrap(),
            "original kept",
            "оригинал сохранён",
        );
    }
}
