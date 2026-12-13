//! Portable part of Windows uninstall. Neither an app name nor a shared profile
//! directory is proof of ownership. Keep the Unix installer's list in sync.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use pled_harness_config::Paths;

use pled_harness_update::ownership::linked;

#[derive(Clone, Copy)]
pub(super) enum Profile {
    Roaming,
    Local,
}

fn ordinary(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if linked(&meta) => Ok(None),
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn remove_empty(dir: &Path) -> io::Result<()> {
    match fs::remove_dir(dir) {
        Err(err) if err.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
        result => result,
    }
}

fn purge_dir(dir: &Path, files: &[&str], trees: &[&str]) -> io::Result<()> {
    if !ordinary(dir)?.is_some_and(|meta| meta.is_dir()) {
        return Ok(());
    }
    for name in files {
        let path = dir.join(name);
        if ordinary(&path)?.is_some_and(|meta| meta.is_file()) {
            fs::remove_file(path)?;
        }
    }
    for name in trees {
        let path = dir.join(name);
        if ordinary(&path)?.is_some_and(|meta| meta.is_dir()) {
            fs::remove_dir_all(path)?;
        }
    }
    remove_empty(dir)
}

pub(super) fn purge(root: &Path, profile: Profile) -> io::Result<()> {
    use pled_harness_config::{
        KEYBINDINGS_FILENAME, PROVIDERS_FILENAME, paths::ANTIGRAVITY_DIR_NAME,
    };

    match profile {
        Profile::Roaming => purge_dir(
            root,
            &[
                "config.toml",
                "config.toml.bak",
                "config.toml.migrated",
                PROVIDERS_FILENAME,
                KEYBINDINGS_FILENAME,
                "memory.md",
                "memory.db",
                "memory.db-wal",
                "memory.db-shm",
                "memory.db-journal",
            ],
            &["locales", "skills", "commands", "agents"],
        ),
        Profile::Local => {
            if !ordinary(root)?.is_some_and(|meta| meta.is_dir()) {
                return Ok(());
            }
            // Same layout as windows_paths; never use discover()'s arbitrary overrides.
            let paths = Paths::under(root);
            purge_dir(
                &paths.data_dir,
                &["pled.db", "pled.db-shm", "pled.db-wal", "pled.db-journal"],
                &["images", ANTIGRAVITY_DIR_NAME],
            )?;
            purge_dir(
                &paths.state_dir,
                &[
                    "auth.json",
                    "prefs.toml",
                    "gui_prefs.json",
                    "daemon.log",
                    "daemon.log.1",
                    "client.log",
                    "client.log.1",
                    "acp.log",
                    "acp.log.1",
                    "history.jsonl",
                    "dns-pick.json",
                    "update.json",
                    "http1-hosts.json",
                    "remote-device.json",
                    "telemetry-id",
                    "telemetry-state.json",
                    "telemetry-crashes.json",
                    "heartbeat-token",
                    "render-metrics.json",
                    "gui-render-metrics.json",
                ],
                &["tasks", "tool-output", "remote", "remotes", "calibration"],
            )?;
            if ordinary(&paths.cache_dir)?.is_some_and(|meta| meta.is_dir()) {
                for entry in fs::read_dir(&paths.cache_dir)? {
                    let entry = entry?;
                    let name = entry.file_name();
                    if name
                        .to_str()
                        .and_then(|name| name.strip_prefix("git-")?.strip_suffix(".v1.json"))
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                        && ordinary(&entry.path())?.is_some_and(|meta| meta.is_file())
                    {
                        fs::remove_file(entry.path())?;
                    }
                }
            }
            purge_dir(
                &paths.cache_dir,
                &[
                    "catalog.json",
                    "reference-models.json.zst",
                    "promos.json",
                    "models.v1.json",
                    "plugins.v1.json",
                    "marketplace.v1.json",
                    "mcp.v1.json",
                    "sessions.v1.json",
                    "commands.v1.json",
                ],
                &["mcp", "marketplace", "plugins"],
            )?;
            purge_dir(
                &paths.runtime_dir,
                &["daemon.pid", "logon-task.xml"],
                &["claude"],
            )?;
            remove_empty(root)
        }
    }
}
