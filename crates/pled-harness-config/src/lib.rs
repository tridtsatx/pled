//! Paths, config loading and the file logger.
//!
//! Layout (XDG, all overridable by `PLED_HOME` which then holds everything):
//! - config:  `~/.config/pled/config.toml`   (`PLED_CONFIG` overrides the file),
//!   plus `providers.toml` (`[providers]`) and `keybindings.toml` (`[keys]`)
//!   next to it — merged on load, later files win. A legacy `config.toml`
//!   carrying `[providers]`/`[keys]` is migrated once and kept as `config.toml.bak`.
//! - data:    `~/.local/share/pled/`  → `pled.db`
//! - state:   `~/.local/state/pled/`  → `daemon.log`, `tasks/<id>.out`, `tool-output/`
//! - cache:   `~/.cache/pled/`        → `mcp/<server>.json`
//! - runtime: `$XDG_RUNTIME_DIR/pled/` → `daemon.sock` (fallback `$TMPDIR/pled/` on macOS,
//!   else `/tmp/pled-<uid>/`; a socket path over the OS limit moves to `/tmp/pled-<uid>/`)
//!
//! macOS uses the same XDG layout under `$HOME` (`~/.config/pled`, ...), not `~/Library`.
//! Windows uses the Known Folders: config in `%APPDATA%\Pled\`, data, state and cache in
//! `%LOCALAPPDATA%\Pled\{data,state,cache}`, runtime (pid file) in `%LOCALAPPDATA%\Pled\run`;
//! the daemon listens on a named pipe derived from that path (`pled-harness-ipc`).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod builtin_providers;
mod check;
mod edit;
pub mod logging;
pub mod paths;
pub mod prefs;
pub mod registry;
pub mod socket;
pub mod theme;
pub mod watcher;

pub use builtin_providers::{BuiltinProviderMeta, builtin_id_for_base_url, builtin_provider_metas};
pub use check::{ConfigIssue, ConfigIssueKind, ConfigReport, MAX_CONFIG_ISSUES};
pub use edit::{
    remove_config_value, rollback_custom_provider, update_config_value, update_custom_provider,
    update_provider_overrides,
};
pub use paths::Paths;
pub use prefs::{Prefs, load_prefs, save_prefs};
pub use theme::theme_dir;
pub use toml;
pub use watcher::ConfigWatcher;

use pled_harness_i18n::t;
use pled_harness_types::{Config, Effort, Mode, ProviderConfig};

/// The release version string used by the updater (`1.3.1` or `1.3.1-nightly.20261229`).
pub const RELEASE_VERSION: &str = env!("PLED_RELEASE_VERSION");
/// The version the client sends and the daemon reports: the crate's semver
/// with the build as semver metadata, `1.1.0+8e7dc6b` (`.dirty` for an
/// uncommitted tree), or the bare semver when git was unavailable at build
/// time. Stamped by `build.rs`.
pub const APP_VERSION: &str = env!("PLED_APP_VERSION");
/// [`APP_VERSION`] for people: `1.1.0 (8e7dc6b)`.
pub const DISPLAY_VERSION: &str = env!("PLED_DISPLAY_VERSION");
/// Which published release this binary is: `v3`, `v4` or `musl`, set by
/// `scripts/release.sh` through `PLED_BUILD_VARIANT`, or `macos` (`scripts/release-macos.sh`); `dev` for any other build,
/// which never replaces itself.
pub const BUILD_VARIANT: &str = match option_env!("PLED_BUILD_VARIANT") {
    Some(variant) => variant,
    None => "dev",
};
/// Build channel baked into this binary (`stable` or `nightly`), set by
/// `scripts/release.sh` through `PLED_BUILD_CHANNEL`.
pub const BUILD_CHANNEL: pled_harness_types::UpdateChannel = match option_env!("PLED_BUILD_CHANNEL")
{
    Some(ch) if ch.len() == 7 && matches!(ch.as_bytes(), b"nightly") => {
        pled_harness_types::UpdateChannel::Nightly
    }
    _ => pled_harness_types::UpdateChannel::Stable,
};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{}", t!("config-read", path = .path.display().to_string(), error = .source.to_string()))]
    Read {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("{}", t!("config-write", path = .path.display().to_string(), error = .source.to_string()))]
    Write {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("{}", t!("config-parse", path = .path.display().to_string(), error = .message))]
    Parse {
        path: std::path::PathBuf,
        message: String,
    },
    #[error("{}", t!("config-provider-edit", path = .path.display().to_string(), id = .id, reason = pled_harness_i18n::tr(.reason)))]
    ProviderEdit {
        path: std::path::PathBuf,
        id: String,
        reason: &'static str,
    },
    #[error("{}", t!("config-env", var = .var, value = .value))]
    Env { var: String, value: String },
}

/// Sibling config filename for the `[providers]` table.
pub const PROVIDERS_FILENAME: &str = "providers.toml";
/// Sibling config filename for the `[keys]` table.
pub const KEYBINDINGS_FILENAME: &str = "keybindings.toml";

/// `providers.toml` / `keybindings.toml` live next to `config.toml`.
fn sibling_file(config_path: &std::path::Path, name: &str) -> std::path::PathBuf {
    config_path
        .parent()
        .map(|p| p.join(name))
        .unwrap_or_else(|| std::path::PathBuf::from(name))
}

/// Read a TOML file into a table; `Ok(None)` when the file is missing.
fn read_table(path: &std::path::Path) -> Result<Option<toml::Table>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            toml::from_str::<toml::Table>(&text)
                .map(Some)
                .map_err(|e| ConfigError::Parse {
                    path: path.to_path_buf(),
                    message: e.to_string(),
                })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ConfigError::Read {
            path: path.to_path_buf(),
            source: err,
        }),
    }
}

fn write_table(path: &std::path::Path, table: &toml::Table) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let serialized = toml::to_string_pretty(table).map_err(|e| ConfigError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    std::fs::write(path, serialized).map_err(|e| ConfigError::Write {
        path: path.to_path_buf(),
        source: e,
    })
}

/// Deep-merge `overlay` into `base`: tables merge recursively, anything else
/// (and type mismatches) is overwritten by the overlay value.
fn deep_merge(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base_t)), toml::Value::Table(over_t)) => {
                deep_merge(base_t, over_t);
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

const DEPRECATED_AGENT_KEYS: &[&str] = &["default_model", "default_effort"];

/// Keys the runtime never read, grouped by the table they lived in. serde drops
/// them silently, which is not enough: a user who set one still believes the
/// cap is in force, so each is reported.
const DEAD_LIMITS: &[(&str, &[&str])] = &[(
    "limits",
    &[
        "max_logical_agents",
        "max_provider_queue_items",
        "max_provider_queue_bytes",
        "max_exec_calls_per_turn",
        "max_tool_calls_per_turn",
    ],
)];

fn migrate_deprecated_agent_keys(table: &mut toml::Table, report: &mut ConfigReport) {
    let Some(agents) = table.get_mut("agents").and_then(toml::Value::as_table_mut) else {
        return;
    };
    for key in DEPRECATED_AGENT_KEYS {
        if agents.remove(*key).is_some() {
            report.push(&format!("agents.{key}"), ConfigIssueKind::DeprecatedAgent);
        }
    }
}

/// `provider.max_concurrent` predates `[limits] max_provider_concurrency`, the
/// ceiling the provider governor enforces. A file that sets only the old key
/// keeps its cap: the value is copied into `[limits]` (0, "unlimited", becomes
/// the runtime's maximum). The old key itself still parses and still bounds the
/// adaptive per-provider limit, but it is deprecated, so it is reported either
/// way.
fn migrate_provider_max_concurrent(table: &mut toml::Table, report: &mut ConfigReport) {
    let Some(old) = table
        .get("provider")
        .and_then(toml::Value::as_table)
        .and_then(|provider| provider.get("max_concurrent"))
        .and_then(toml::Value::as_integer)
    else {
        return;
    };
    let limits = table
        .entry("limits")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(limits) = limits.as_table_mut() else {
        return;
    };
    const KEY: &str = "provider.max_concurrent";
    if limits.contains_key("max_provider_concurrency") {
        report.push(KEY, ConfigIssueKind::ProviderCeilingSet);
        return;
    }
    let ceiling = if old <= 0 {
        i64::from(pled_harness_types::config::MAX_PROVIDER_CONCURRENCY)
    } else {
        old
    };
    limits.insert(
        "max_provider_concurrency".to_string(),
        toml::Value::Integer(ceiling),
    );
    report.push(KEY, ConfigIssueKind::ProviderCeilingMigrated { ceiling });
}

/// `ui.thinking` was renamed `ui.show_thinking` (redesign §9). A file that
/// still says `thinking` keeps its choice; when both are present the new key
/// is the one the settings screen writes, so it wins.
fn migrate_ui_thinking(table: &mut toml::Table, report: &mut ConfigReport) {
    let Some(ui) = table.get_mut("ui").and_then(toml::Value::as_table_mut) else {
        return;
    };
    let Some(old) = ui.remove("thinking") else {
        return;
    };
    if ui.contains_key("show_thinking") {
        report.push("ui.thinking", ConfigIssueKind::ThinkingOverridden);
        return;
    }
    ui.insert("show_thinking".to_string(), old);
    report.push("ui.thinking", ConfigIssueKind::ThinkingRenamed);
}

fn report_dead_limits(table: &toml::Table, report: &mut ConfigReport) {
    for (section, keys) in DEAD_LIMITS {
        let Some(section_table) = table.get(*section).and_then(toml::Value::as_table) else {
            continue;
        };
        for key in keys.iter().filter(|key| section_table.contains_key(**key)) {
            report.push(&format!("{section}.{key}"), ConfigIssueKind::DeadLimit);
        }
    }
}

/// A value out of the registry's range is repaired to the nearest working one
/// and reported, never refused: a config written against an older Pled Harness, or
/// against bounds that have since moved, must still boot. A key the schema does
/// not know is reported too (serde would drop it without a word).
fn deserialize_config(mut table: toml::Table, report: &mut ConfigReport) -> Result<Config, String> {
    migrate_deprecated_agent_keys(&mut table, report);
    migrate_provider_max_concurrent(&mut table, report);
    migrate_ui_thinking(&mut table, report);
    theme::migrate_shared_name(&mut table);
    report.skip_unknown_dialects(&mut table);
    report_dead_limits(&table, report);
    let mut config =
        serde_ignored::deserialize(toml::Value::Table(table), |path| report.push_unknown(&path))
            .map_err(|error: toml::de::Error| error.to_string())?;
    for repair in registry::repair_config(&mut config) {
        report.push(
            repair.key,
            ConfigIssueKind::Repaired {
                reason: repair.reason,
                chosen: repair.chosen,
            },
        );
    }
    Ok(config)
}

fn log_report(report: &ConfigReport) {
    for issue in &report.issues {
        log::warn!("config {}: {:?}", issue.key, issue.kind);
    }
    if report.dropped > 0 {
        log::warn!("config: {} more issues not listed", report.dropped);
    }
}

/// One-time migration: a legacy `config.toml` carrying `[providers]` and/or
/// `[keys]` tables is split into `providers.toml`/`keybindings.toml` next to it.
/// The original is preserved as `config.toml.bak`; values already present in the
/// new files win on conflicts, legacy keys are merged in. Idempotent: once the
/// sections are gone from `config.toml` this is a no-op.
fn migrate_split_files(config_path: &std::path::Path) -> Result<(), ConfigError> {
    let Some(mut table) = read_table(config_path)? else {
        return Ok(());
    };

    let has_providers = table.contains_key("providers");
    let has_keys = table.contains_key("keys");
    if !has_providers && !has_keys {
        return Ok(());
    }

    // Back up the original first so a crash mid-migration loses nothing; an
    // existing .bak is kept (it is the oldest untouched original).
    let backup = sibling_file(config_path, "config.toml.bak");
    if !backup.exists() {
        std::fs::copy(config_path, &backup).map_err(|e| ConfigError::Write {
            path: backup.clone(),
            source: e,
        })?;
    }

    for (section, filename) in [
        ("providers", PROVIDERS_FILENAME),
        ("keys", KEYBINDINGS_FILENAME),
    ] {
        let Some(legacy) = table.remove(section) else {
            continue;
        };
        let target = sibling_file(config_path, filename);
        let mut target_table = read_table(&target)?.unwrap_or_default();
        // Merge: existing file's section wins over the legacy one.
        let merged = match (legacy, target_table.remove(section)) {
            (toml::Value::Table(mut legacy_t), Some(toml::Value::Table(existing_t))) => {
                deep_merge(&mut legacy_t, existing_t);
                toml::Value::Table(legacy_t)
            }
            (_, Some(existing)) => existing,
            (legacy, None) => legacy,
        };
        target_table.insert(section.to_string(), merged);
        write_table(&target, &target_table)?;
    }

    write_table(config_path, &table)?;
    // Marker the client consumes on next attach to toast the migration once
    // (spec §5); failing to write it only means no notice is shown.
    let _ = std::fs::write(sibling_file(config_path, "config.toml.migrated"), "");
    log::info!(
        "migrated [providers]/[keys] out of {}",
        config_path.display()
    );
    Ok(())
}

/// Older versions wrote the English toast itself instead of an empty marker.
const LEGACY_MIGRATION_NOTICE: &str = "migrated [providers]/[keys] to providers.toml/keybindings.toml; original kept as config.toml.bak";

/// One-shot notice for the config-split migration: when `load_from_path`
/// migrated a legacy `config.toml` it left a `config.toml.migrated` marker
/// next to it; the first caller to observe the marker gets the message and
/// the marker is removed, so later attaches don't repeat the toast.
pub fn take_migration_notice(paths: &Paths) -> Option<String> {
    let marker = paths
        .config_file
        .parent()
        .map(|p| p.join("config.toml.migrated"))?;
    if !marker.is_file() {
        return None;
    }
    let msg = std::fs::read_to_string(&marker)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != LEGACY_MIGRATION_NOTICE)
        .unwrap_or_else(|| t!("config-split-migrated"));
    let _ = std::fs::remove_file(&marker);
    Some(msg)
}

/// Load config from `path` plus its `providers.toml` / `keybindings.toml`
/// siblings, run legacy-section migration, and apply environment overrides.
/// Later files win on conflicting keys; missing files are treated as empty.
/// What the load ignored or repaired goes to the log.
pub fn load_from_path(path: &std::path::Path) -> Result<Config, ConfigError> {
    let (config, report) = load_with_report(path)?;
    log_report(&report);
    Ok(config)
}

/// [`load_from_path`] that hands back what it ignored or repaired instead of
/// logging it.
pub fn load_with_report(path: &std::path::Path) -> Result<(Config, ConfigReport), ConfigError> {
    migrate_split_files(path)?;
    let (mut cfg, report) = load_unmigrated(path)?;
    let env_vars = std::env::vars().collect::<Vec<_>>();
    apply_env_overrides(
        &mut cfg,
        env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())),
    )?;
    Ok((cfg, report))
}

/// Load the config files (missing files = defaults) and apply environment overrides:
/// `PLED_MODEL` (`provider/model`), `PLED_EFFORT`, `PLED_MODE`.
pub fn load(paths: &Paths) -> Result<Config, ConfigError> {
    load_from_path(&paths.config_file)
}

/// `path` and its siblings merged and deserialized, as the files are now.
fn load_unmigrated(path: &std::path::Path) -> Result<(Config, ConfigReport), ConfigError> {
    let mut merged = read_table(path)?.unwrap_or_default();
    for file in [
        sibling_file(path, PROVIDERS_FILENAME),
        sibling_file(path, KEYBINDINGS_FILENAME),
    ] {
        if let Some(table) = read_table(&file)? {
            deep_merge(&mut merged, table);
        }
    }
    let mut report = ConfigReport::default();
    let config = deserialize_config(merged, &mut report).map_err(|message| ConfigError::Parse {
        path: path.to_path_buf(),
        message,
    })?;
    Ok((config, report))
}

/// What loading the config files now would ignore or repair (unknown keys,
/// no-op and deprecated keys, out-of-range values). Read-only: unlike a load
/// it migrates nothing and reads no environment overrides.
pub fn check(paths: &Paths) -> Result<ConfigReport, ConfigError> {
    load_unmigrated(&paths.config_file).map(|(_, report)| report)
}

/// Parse TOML text into a `Config` (used by `load` and by tests).
pub fn parse(text: &str) -> Result<Config, String> {
    parse_with_report(text).map(|(config, report)| {
        log_report(&report);
        config
    })
}

/// [`parse`] that hands back what it ignored or repaired.
pub fn parse_with_report(text: &str) -> Result<(Config, ConfigReport), String> {
    let table = toml::from_str::<toml::Table>(text).map_err(|error| error.to_string())?;
    let mut report = ConfigReport::default();
    let config = deserialize_config(table, &mut report)?;
    Ok((config, report))
}

/// Apply `PLED_MODEL` / `PLED_EFFORT` / `PLED_MODE` from `vars` (an iterator of
/// `(name, value)` so tests do not touch the real environment).
pub fn apply_env_overrides<'a>(
    cfg: &mut Config,
    vars: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(), ConfigError> {
    for (k, v) in vars {
        match k {
            "PLED_MODEL" => {
                cfg.provider.default = Some(v.to_string());
            }
            "PLED_EFFORT" => {
                let effort = Effort::parse(v).ok_or_else(|| ConfigError::Env {
                    var: k.to_string(),
                    value: v.to_string(),
                })?;
                cfg.provider.effort = Some(effort);
            }
            "PLED_MODE" => {
                let mode = Mode::parse(v).ok_or_else(|| ConfigError::Env {
                    var: k.to_string(),
                    value: v.to_string(),
                })?;
                cfg.permissions.default_mode = mode;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The API key for a provider: inline `api_key`, else the env var named by `api_key_env`.
pub fn resolve_api_key(cfg: &ProviderConfig) -> Option<String> {
    if let Some(key) = &cfg.api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(env_var) = &cfg.api_key_env {
        let trimmed_var = env_var.trim();
        if !trimmed_var.is_empty()
            && let Ok(val) = std::env::var(trimmed_var)
        {
            let trimmed_val = val.trim();
            if !trimmed_val.is_empty() {
                return Some(trimmed_val.to_string());
            }
        }
    }
    None
}

/// Effective effort: CLI/env override, else `[provider].effort`; `None` leaves it to
/// the model's tier profile.
pub fn effective_effort(cfg: &Config, override_effort: Option<Effort>) -> Option<Effort> {
    override_effort.or(cfg.provider.effort)
}

/// Effective mode: CLI/env override, else `[permissions].default_mode`.
pub fn effective_mode(cfg: &Config, override_mode: Option<Mode>) -> Mode {
    override_mode.unwrap_or(cfg.permissions.default_mode)
}

/// Which config file owns a dotted key: `providers.*` → `providers.toml`,
/// `keys.*` → `keybindings.toml`, everything else → `config.toml`.
pub fn file_for_key(paths: &Paths, dotted_key: &str) -> std::path::PathBuf {
    match dotted_key.split('.').next() {
        Some("providers") => paths.providers_file(),
        Some("keys") => paths.keybindings_file(),
        _ => paths.config_file.clone(),
    }
}

#[cfg(test)]
mod config_tests;
