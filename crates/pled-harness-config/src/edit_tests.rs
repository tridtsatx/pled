//! Settings writes keep the user's file as written.

use tempfile::tempdir;

use super::*;

const USER_CONFIG: &str = r#"# my pled setup
# (hand-written, please keep)

[ui]
# the mouse breaks tmux copy for me
mouse = true   # toggled from the settings screen
ascii_only = false

[exec]
yield_after_secs = 5 # seconds
"#;

fn paths_with(text: &str) -> (Paths, tempfile::TempDir) {
    let dir = tempdir().expect("tempdir");
    let paths = Paths::under(dir.path());
    if let Some(parent) = paths.config_file.parent() {
        std::fs::create_dir_all(parent).expect("config dir");
    }
    std::fs::write(&paths.config_file, text).expect("seed config");
    (paths, dir)
}

fn read(paths: &Paths) -> String {
    std::fs::read_to_string(&paths.config_file).expect("read config")
}

#[test]
fn provider_edits_survive_reload_without_replacing_models_or_other_fields() {
    use pled_harness_types::ModelTier;

    let (paths, _dir) = paths_with("");
    std::fs::write(
        paths.providers_file(),
        r#"
[providers."my.api"]
base_url = "https://old.invalid"
catalog = false
priority = 7 # keep
[[providers."my.api".models]]
id = "else"
tier = "flash"
[[providers."my.api".models]]
id = "vendor/m"
context_window = 65536
vision = false
"#,
    )
    .unwrap();
    let load = || {
        crate::load(&paths)
            .unwrap()
            .providers
            .remove("my.api")
            .unwrap()
    };
    update_provider_overrides(
        &paths,
        "my.api",
        Some(true),
        Some(("vendor/m", Some(ModelTier::Nano), Some(false))),
    )
    .unwrap();
    update_custom_provider(
        &paths,
        "my.api",
        "https://new.invalid",
        Some("vendor/m"),
        false,
    )
    .unwrap();
    let edited = load();
    assert_eq!(edited.zdr, Some(true));
    assert_eq!(edited.base_url, "https://new.invalid");
    assert_eq!(edited.default_model(), Some("vendor/m"));
    assert!(!edited.catalog);
    assert_eq!(edited.models[1].tier, Some(ModelTier::Nano));
    assert_eq!(edited.models[1].zdr, Some(false));
    update_provider_overrides(&paths, "my.api", Some(false), None).unwrap();
    assert_eq!(load().zdr, Some(false));
    update_provider_overrides(&paths, "my.api", None, Some(("vendor/m", None, None))).unwrap();
    update_custom_provider(&paths, "my.api", "https://new.invalid", None, false).unwrap();
    let reset = load();
    assert_eq!(reset.zdr, None);
    assert_eq!(reset.default_model(), None);
    assert_eq!(reset.models[1].tier, None);
    assert_eq!(reset.models[1].zdr, None);
    assert_eq!(reset.models[1].context_window, Some(65536));
    assert_eq!(reset.models[1].vision, Some(false));
    assert_eq!(reset.models[0].tier, Some(ModelTier::Flash));
    assert!(
        std::fs::read_to_string(paths.providers_file())
            .unwrap()
            .contains("priority = 7 # keep")
    );
}

#[test]
fn model_pins_roundtrip_inline_and_reset_drops_the_empty_builtin_overlay() {
    use pled_harness_types::ModelTier;

    let (paths, _dir) = paths_with("");
    std::fs::write(paths.providers_file(), r#"
[providers]
custom = { base_url = "https://example.invalid", catalog = true, models = [{ id = "m", reasoning = true }] }
"#).unwrap();
    for (provider, id) in [("custom", "m"), ("custom", "n"), ("openai-api", "m")] {
        for tier in ModelTier::ALL {
            update_provider_overrides(&paths, provider, None, Some((id, Some(tier), Some(true))))
                .unwrap();
            let config = crate::load(&paths).unwrap();
            let model = config.providers[provider]
                .models
                .iter()
                .find(|m| m.id == id)
                .unwrap();
            assert_eq!(model.tier, Some(tier));
            assert_eq!(model.zdr, Some(true));
        }
        update_provider_overrides(&paths, provider, None, Some((id, None, None))).unwrap();
    }
    let cfg = crate::load(&paths).unwrap();
    assert!(!cfg.providers.contains_key("openai-api"));
    assert_eq!(cfg.providers["custom"].models.len(), 1);
    assert_eq!(cfg.providers["custom"].models[0].reasoning, Some(true));
}

#[test]
fn failed_sign_in_can_only_roll_back_the_unchanged_new_endpoint() {
    let (paths, _dir) = paths_with("");
    let add = || update_custom_provider(&paths, "mine", "https://new.invalid", Some("m"), true);
    let rollback = || rollback_custom_provider(&paths, "mine", "https://new.invalid", Some("m"));
    add().unwrap();
    assert!(add().is_err());
    rollback().unwrap();
    assert!(!crate::load(&paths).unwrap().providers.contains_key("mine"));
    add().unwrap();
    update_provider_overrides(&paths, "mine", Some(true), None).unwrap();
    rollback().unwrap();
    assert_eq!(
        crate::load(&paths).unwrap().providers["mine"].zdr,
        Some(true)
    );
}

#[test]
fn malformed_models_do_not_get_overwritten_by_a_partial_save() {
    let (paths, _dir) = paths_with("");
    let original = "[providers.test]\nmodels = 'invalid'\n";
    std::fs::write(paths.providers_file(), original).unwrap();
    assert!(
        update_provider_overrides(&paths, "test", Some(true), Some(("m", None, Some(true))))
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(paths.providers_file()).unwrap(),
        original
    );
}

#[test]
fn an_update_changes_only_the_value_and_keeps_every_comment() {
    let (paths, _dir) = paths_with(USER_CONFIG);
    update_config_value(&paths, "ui.mouse", toml::Value::Boolean(false)).expect("update");
    assert_eq!(
        read(&paths),
        USER_CONFIG.replace("mouse = true   # toggled", "mouse = false   # toggled")
    );
}

#[test]
fn a_new_key_is_added_without_touching_the_rest() {
    let (paths, _dir) = paths_with(USER_CONFIG);
    update_config_value(
        &paths,
        "context.idle.warm_for",
        toml::Value::String("2h".into()),
    )
    .expect("update");
    let text = read(&paths);
    assert!(text.starts_with(USER_CONFIG), "{text}");
    // Only the leaf table gets a header.
    assert!(
        text.ends_with("[context.idle]\nwarm_for = \"2h\"\n"),
        "{text}"
    );
    assert!(!text.contains("[context]\n"), "{text}");
    let cfg = crate::load(&paths).expect("load");
    assert_eq!(cfg.context.idle.warm_for, "2h");
    assert!(cfg.ui.mouse);
}

#[test]
fn a_remove_keeps_the_neighbours_and_their_comments() {
    let (paths, _dir) = paths_with(USER_CONFIG);
    remove_config_value(&paths, "ui.ascii_only").expect("remove");
    assert_eq!(
        read(&paths),
        USER_CONFIG.replace("ascii_only = false\n", "")
    );
    // A key that is not there leaves the file alone.
    remove_config_value(&paths, "ui.nope.deeper").expect("remove missing");
    assert_eq!(
        read(&paths),
        USER_CONFIG.replace("ascii_only = false\n", "")
    );
}

#[test]
fn a_table_value_becomes_a_section_and_an_inline_parent_stays_inline() {
    let (paths, _dir) = paths_with("theme = { name = \"nord\" } # inline\n");
    let mut overrides = toml::Table::new();
    overrides.insert("accent".into(), toml::Value::String("#ff5500".into()));
    update_config_value(&paths, "theme.overrides", toml::Value::Table(overrides)).expect("update");
    let cfg = crate::load(&paths).expect("load");
    assert_eq!(cfg.theme.name, "nord");
    assert_eq!(
        cfg.theme.overrides.get("accent").map(String::as_str),
        Some("#ff5500")
    );
    assert!(read(&paths).contains("# inline"), "{}", read(&paths));
}

fn accent(overrides: &[(&str, &str)]) -> toml::Value {
    toml::Value::Table(
        overrides
            .iter()
            .map(|(k, v)| (k.to_string(), toml::Value::String(v.to_string())))
            .collect(),
    )
}

/// A missing intermediate under an inline parent goes in inline too — an
/// `[idle]` table inside `context = { .. }` would never reach the file.
#[test]
fn a_key_under_an_inline_parent_survives_a_reload() {
    let (paths, _dir) = paths_with("context = { compaction_threshold = 0.5 }\n");
    update_config_value(
        &paths,
        "context.idle.warm_for",
        toml::Value::String("2h".into()),
    )
    .expect("update");
    let cfg = crate::load(&paths).expect("load");
    assert_eq!(cfg.context.idle.warm_for, "2h", "{}", read(&paths));
    assert_eq!(cfg.context.compaction_threshold, Some(0.5));
}

/// A table value over an existing key of an inline parent is written as an
/// inline table, replacing the old one.
#[test]
fn a_table_over_an_existing_key_of_an_inline_parent_survives_a_reload() {
    let (paths, _dir) =
        paths_with("theme = { name = \"nord\", overrides = { accent = \"#000000\" } }\n");
    update_config_value(
        &paths,
        "theme.overrides",
        accent(&[("accent", "#ff5500"), ("green", "#00ff00")]),
    )
    .expect("update");
    let cfg = crate::load(&paths).expect("load");
    assert_eq!(cfg.theme.name, "nord");
    let get = |k: &str| cfg.theme.overrides.get(k).map(String::as_str);
    assert_eq!(get("accent"), Some("#ff5500"), "{}", read(&paths));
    assert_eq!(get("green"), Some("#00ff00"), "{}", read(&paths));
}

/// Replacing an `[x.y]` section keeps the comment above it and its place in
/// the file.
#[test]
fn a_replaced_section_keeps_its_comment_and_position() {
    let original =
        "# picked by hand\n[theme.overrides]\naccent = \"#111111\"\n\n[ui]\nmouse = true\n";
    let (paths, _dir) = paths_with(original);
    update_config_value(&paths, "theme.overrides", accent(&[("accent", "#222222")]))
        .expect("update");
    let after = read(&paths);
    assert!(
        after.starts_with("# picked by hand\n[theme.overrides]\naccent = \"#222222\"\n"),
        "{after}"
    );
    assert!(after.ends_with("[ui]\nmouse = true\n"), "{after}");
}

/// The write lands whole through a rename, keeps a private file private and
/// leaves no temp file behind.
#[cfg(unix)]
#[test]
fn a_write_is_atomic_and_keeps_the_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let (paths, _dir) = paths_with(USER_CONFIG);
    std::fs::set_permissions(&paths.config_file, std::fs::Permissions::from_mode(0o600))
        .expect("chmod");
    update_config_value(&paths, "ui.mouse", toml::Value::Boolean(false)).expect("update");
    let mode = std::fs::metadata(&paths.config_file)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let config_dir = paths.config_file.parent().expect("config dir");
    let leftovers: Vec<_> = std::fs::read_dir(config_dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

/// A dotfiles setup links `config.toml` elsewhere: the write goes to the link's
/// target and the link stays a link.
#[cfg(unix)]
#[test]
fn a_symlinked_config_is_written_through_and_stays_a_link() {
    let (paths, dir) = paths_with("");
    let dotfiles = dir.path().join("dotfiles");
    std::fs::create_dir_all(&dotfiles).expect("dotfiles dir");
    let real = dotfiles.join("pled.toml");
    std::fs::write(&real, USER_CONFIG).expect("seed real config");
    std::fs::remove_file(&paths.config_file).expect("drop seed");
    std::os::unix::fs::symlink(&real, &paths.config_file).expect("symlink");

    update_config_value(&paths, "ui.mouse", toml::Value::Boolean(false)).expect("update");

    let meta = std::fs::symlink_metadata(&paths.config_file).expect("link metadata");
    assert!(meta.file_type().is_symlink(), "the link was replaced");
    assert_eq!(
        std::fs::read_to_string(&real).expect("read target"),
        USER_CONFIG.replace("mouse = true   # toggled", "mouse = false   # toggled")
    );
}
