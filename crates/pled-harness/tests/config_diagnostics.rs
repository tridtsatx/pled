use std::process::Command;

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
