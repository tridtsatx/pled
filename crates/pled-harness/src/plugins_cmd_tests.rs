use std::fs;
use std::path::PathBuf;

use pled_harness_types::Config;
use tempfile::tempdir;

use super::*;

#[tokio::test]
async fn test_plugins_list_with_echo_lua_fixture() {
    let dir = tempdir().unwrap();
    let plugin_dir = dir.path().join("echo-lua");
    fs::create_dir_all(&plugin_dir).unwrap();

    let fixture_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("pled-harness-plugin")
        .join("tests")
        .join("fixtures")
        .join("echo-lua");

    let manifest = fs::read_to_string(fixture_dir.join("plugin.toml")).unwrap();
    let script = fs::read_to_string(fixture_dir.join("main.lua")).unwrap();

    fs::write(plugin_dir.join("plugin.toml"), manifest).unwrap();
    fs::write(plugin_dir.join("main.lua"), script).unwrap();

    let mut config = Config::default();
    config.plugins.enabled = true;
    config.plugins.dirs = vec![dir.path().to_path_buf()];

    for (language, headers) in [
        (
            "en",
            ["NAME", "VERSION", "KIND", "TOOLS", "COMMANDS", "ERROR"],
        ),
        (
            "ru",
            ["ИМЯ", "ВЕРСИЯ", "ТИП", "ИНСТРУМЕНТЫ", "КОМАНДЫ", "ОШИБКА"],
        ),
    ] {
        let (localizer, _) =
            pled_harness_i18n::Localizer::load(language, &pled_harness_i18n::UserFiles::default());
        let translate = |key: &str| localizer.get(key, &[]).expect(key);
        let mut out = Vec::new();
        let has_errors = list_plugins_translated(&config, &mut out, &translate)
            .await
            .unwrap();

        assert!(!has_errors);
        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(
            out_str
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>(),
            headers
        );

        assert!(out_str.contains("echo-lua"));
        assert!(out_str.contains("0.1.0"));
        assert!(out_str.contains("lua"));
        assert!(out_str.contains("echo_tool"));
        assert!(out_str.contains("echo_cmd"));
    }
}

#[tokio::test]
async fn test_plugins_list_with_broken_plugin() {
    let dir = tempdir().unwrap();
    let broken_dir = dir.path().join("broken-plugin");
    fs::create_dir_all(&broken_dir).unwrap();

    fs::write(broken_dir.join("plugin.toml"), "invalid toml :::").unwrap();

    let mut config = Config::default();
    config.plugins.enabled = true;
    config.plugins.dirs = vec![dir.path().to_path_buf()];

    for language in ["en", "ru"] {
        let (localizer, _) =
            pled_harness_i18n::Localizer::load(language, &pled_harness_i18n::UserFiles::default());
        let translate = |key: &str| localizer.get(key, &[]).expect(key);
        let mut out = Vec::new();
        let has_errors = list_plugins_translated(&config, &mut out, &translate)
            .await
            .unwrap();

        assert!(has_errors);
        let out_str = String::from_utf8(out).unwrap();
        assert!(out_str.contains("broken-plugin"));
    }
}
