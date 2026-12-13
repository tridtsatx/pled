use std::process::Command;

#[cfg(windows)]
#[test]
fn sandbox_reports_project_policy_and_windows_network_limits_without_a_session() {
    let home = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(home.path());
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join(".pled")).unwrap();
    std::fs::write(
        project.path().join(".pled/sandbox.toml"),
        "network_allow = ['pending.example.com']",
    )
    .unwrap();
    for (action, language, warning) in [
        (Some("status"), "en", "does not enforce network isolation"),
        (Some("explain"), "ru", "ОС не изолирует сеть"),
        (None, "en", "does not enforce network isolation"),
    ] {
        std::fs::write(
            &paths.config_file,
            format!("[ui]\nlanguage = '{language}'\n[sandbox]\nmode = 'strict'"),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_pled"))
            .env("PLED_HOME", home.path())
            .arg("-C")
            .arg(project.path())
            .arg("sandbox")
            .args(action)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("strict") && stdout.contains(warning),
            "{stdout}"
        );
        assert!(stdout.contains("pending.example.com"), "{stdout}");
        assert!(!paths.sandbox_consent_file().exists());
        assert!(!paths.sandbox_tmp_base().exists());
        assert!(!paths.db_file().exists());
    }
}

#[test]
fn config_load_errors_use_the_configured_language_or_the_system_fallback() {
    let root = tempfile::tempdir().unwrap();
    for (config, system, expected, detail) in [
        (
            "[ui]\nlanguage = 'ru'\nvim = 42",
            "en",
            "не удалось загрузить конфиг",
            "ошибка в конфиге",
        ),
        (
            "[ui]\nlanguage = 'en'\nvim = 42",
            "ru",
            "failed to load the config",
            "invalid config",
        ),
        #[cfg(target_os = "linux")]
        (
            "[bad",
            "ru",
            "не удалось загрузить конфиг",
            "ошибка в конфиге",
        ),
    ] {
        std::fs::write(root.path().join("config.toml"), config).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_pled"))
            .env("PLED_HOME", root.path())
            .env("LANGUAGE", system)
            .env("LC_ALL", system)
            .arg("i18n")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(expected) && stderr.contains(detail),
            "{stderr}"
        );
    }
}
