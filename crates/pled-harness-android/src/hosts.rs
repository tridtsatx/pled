//! Multi-host storage layout, legacy migration, `DeviceVault` safety guards, backend safety
//! badges, default working directories, and pure helper logic for pairing deep links and session
//! filtering.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pled_harness_remote_client::hosts::{DEFAULT_NAME, REMOTES_DIR, is_valid_name};
use pled_harness_remote_client::identity_path;
use pled_harness_remote_client::open_url::pairing_code as extract_deep_link_code;
use pled_harness_types::{SessionMeta, time::now_ms};

use crate::format::new_session_cwd;
use crate::phone::{BackendProbe, Phone};

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod hosts_tests;

/// Reserved host directory ID for the local Termux daemon (spec §5.2).
pub const LOCAL_TERMUX_ID: &str = "local-termux";
/// Reserved host directory ID for the local Shizuku daemon (spec §5.2).
pub const LOCAL_SHIZUKU_ID: &str = "local-shizuku";
/// Default fixed loopback port for Termux (§2, §6.1).
pub const DEFAULT_TERMUX_PORT: u16 = 47321;
/// Default working directory for Shizuku sessions (§6.2).
pub const DEFAULT_SHIZUKU_CWD: &str = "/sdcard";
/// Copyable fallback command shown when Termux `RUN_COMMAND` cannot start/pair (§6.1).
pub const TERMUX_FALLBACK_COMMAND: &str = "curl -fsSL https://pled.sh | sh && pled serve --detach --local-listen 127.0.0.1:47321 && pled remote pair --local";
/// Android 12+ battery hint for Termux (§6.1).
pub const TERMUX_PHANTOM_PROCESS_HINT: &str = "Android 12+ may stop background Termux processes (Phantom Process Killer). Disable battery optimization for Termux and Pled if the daemon exits unexpectedly.";

static NEXT_MESSAGE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostKind {
    LocalTermux,
    LocalShizuku { uid: Option<u32> },
    RemotePc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEntry {
    pub id: String,
    pub label: String,
    pub kind: HostKind,
    pub paired: bool,
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    Local,
    Warning,
    Danger,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyBadge {
    pub label: String,
    pub tone: BadgeTone,
}

/// `<state_dir>/remotes/<id>` matching `pled-harness-remote-client::hosts`.
pub fn host_dir(state_dir: &Path, id: &str) -> PathBuf {
    state_dir.join(REMOTES_DIR).join(id)
}

/// `<state_dir>/remotes/<id>/remote-device.json`.
pub fn host_identity_path(state_dir: &Path, id: &str) -> PathBuf {
    identity_path(&host_dir(state_dir, id))
}

/// One-time atomic migration from legacy `<state_dir>/remote-device.json` to
/// `<state_dir>/remotes/default/remote-device.json`, preserving ciphertext byte-for-byte.
///
/// Returns `Ok(true)` when a migration occurred, `Ok(false)` when there was no legacy file or the
/// destination already existed (never overwrites an existing host identity).
pub fn migrate_legacy_identity(state_dir: &Path) -> io::Result<bool> {
    let legacy = identity_path(state_dir);
    if !legacy.is_file() {
        return Ok(false);
    }
    let target_dir = host_dir(state_dir, DEFAULT_NAME);
    let target = identity_path(&target_dir);
    if target.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(&target_dir)?;
    match std::fs::rename(&legacy, &target) {
        Ok(()) => Ok(true),
        Err(_) => {
            // Cross-device fallback: write temp file, fsync, atomic rename, then unlink legacy.
            let bytes = std::fs::read(&legacy)?;
            let temp = target_dir.join("remote-device.json.migrating");
            {
                let mut file = std::fs::File::create(&temp)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
            }
            std::fs::rename(&temp, &target)?;
            let _ = std::fs::remove_file(&legacy);
            Ok(true)
        }
    }
}

/// Returns sorted host IDs under `<state_dir>/remotes/` that contain a `remote-device.json`.
pub fn paired_host_ids(state_dir: &Path) -> io::Result<Vec<String>> {
    let dir = state_dir.join(REMOTES_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_valid_name(name))
        .filter(|name| identity_path(&dir.join(name)).is_file())
        .collect();
    ids.sort();
    Ok(ids)
}

/// Allocates a free remote PC host ID (`default`, `default-2`, …), skipping reserved local IDs.
pub fn next_remote_host_id(state_dir: &Path) -> String {
    let paired = paired_host_ids(state_dir).unwrap_or_default();
    std::iter::once(DEFAULT_NAME.to_owned())
        .chain((2..).map(|n| format!("{DEFAULT_NAME}-{n}")))
        .find(|name| name != LOCAL_TERMUX_ID && name != LOCAL_SHIZUKU_ID && !paired.contains(name))
        .unwrap_or_else(|| DEFAULT_NAME.to_owned())
}

/// Deletes only `id`'s identity file and empty host directory.
///
/// Safety invariant (§5.2): calls `phone.clear_key(0)` (destroying the shared Android Keystore
/// AES-256-GCM key) ONLY when zero paired hosts remain under `<state_dir>/remotes/`.
pub fn remove_host_identity(
    state_dir: &Path,
    id: &str,
    phone: &dyn Phone,
) -> Result<usize, String> {
    if !is_valid_name(id) {
        return Err(format!("invalid host id: {id:?}"));
    }
    let dir = host_dir(state_dir, id);
    let identity = identity_path(&dir);
    if let Err(error) = std::fs::remove_file(&identity)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(format!("Could not remove the pairing: {error}"));
    }
    // Best-effort cleanup of the now-empty host directory; ignore if non-empty.
    let _ = std::fs::remove_dir(&dir);

    let remaining = paired_host_ids(state_dir)
        .map_err(|error| format!("Could not inspect remaining hosts: {error}"))?
        .len();
    if remaining == 0 {
        phone.clear_key(0)?;
    }
    Ok(remaining)
}

/// Builds the host switcher entries from auto-detected local backends and paired remote hosts.
pub fn build_host_list(state_dir: &Path, probe: &BackendProbe) -> Vec<HostEntry> {
    let paired = paired_host_ids(state_dir).unwrap_or_default();
    let mut hosts = Vec::new();

    let termux_paired = paired.iter().any(|id| id == LOCAL_TERMUX_ID);
    if probe.termux.installed || termux_paired {
        hosts.push(HostEntry {
            id: LOCAL_TERMUX_ID.to_owned(),
            label: "Termux".to_owned(),
            kind: HostKind::LocalTermux,
            paired: termux_paired,
            available: probe.termux.installed,
        });
    }

    let shizuku_paired = paired.iter().any(|id| id == LOCAL_SHIZUKU_ID);
    if probe.shizuku.installed || probe.shizuku.alive || shizuku_paired {
        hosts.push(HostEntry {
            id: LOCAL_SHIZUKU_ID.to_owned(),
            label: "Shizuku".to_owned(),
            kind: HostKind::LocalShizuku {
                uid: probe.shizuku.uid,
            },
            paired: shizuku_paired,
            available: probe.shizuku.alive,
        });
    }

    for id in paired {
        if id == LOCAL_TERMUX_ID || id == LOCAL_SHIZUKU_ID {
            continue;
        }
        hosts.push(HostEntry {
            label: id.clone(),
            id,
            kind: HostKind::RemotePc,
            paired: true,
            available: true,
        });
    }

    hosts
}

/// Environment safety badge rendered in the `Sessions` and `Chat` headers (§5.3, §6.2).
pub fn safety_badge(host: Option<&HostEntry>) -> SafetyBadge {
    match host.map(|h| &h.kind) {
        Some(HostKind::LocalTermux) => SafetyBadge {
            label: "Termux".to_owned(),
            tone: BadgeTone::Local,
        },
        Some(HostKind::LocalShizuku { uid: Some(0) }) => SafetyBadge {
            label: "Shizuku · root".to_owned(),
            tone: BadgeTone::Danger,
        },
        Some(HostKind::LocalShizuku { .. }) => SafetyBadge {
            label: "Shizuku · shell".to_owned(),
            tone: BadgeTone::Warning,
        },
        Some(HostKind::RemotePc) => SafetyBadge {
            label: host.map(|h| h.label.clone()).unwrap_or_else(|| "PC".into()),
            tone: BadgeTone::Remote,
        },
        None => SafetyBadge {
            label: "Remote PC".to_owned(),
            tone: BadgeTone::Remote,
        },
    }
}

/// Default `cwd` for `New session` per host kind (§5.3, §6.2).
pub fn default_cwd(kind: &HostKind, sessions: &[SessionMeta]) -> Option<PathBuf> {
    match kind {
        HostKind::LocalTermux => new_session_cwd(sessions)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .or_else(|| Some(PathBuf::from("/data/data/com.termux/files/home"))),
        HostKind::LocalShizuku { .. } => Some(PathBuf::from(DEFAULT_SHIZUKU_CWD)),
        HostKind::RemotePc => new_session_cwd(sessions),
    }
}

/// Extracts and validates a `pled://pair/...` deep link for confirmation-gated pairing.
/// Never triggers pairing automatically.
pub fn parse_pending_deep_link(raw: &str) -> Option<String> {
    extract_deep_link_code(raw).ok()
}

/// Generates a unique, bounded idempotency `message_id` for `Request::UserMessage`.
pub fn next_message_id() -> String {
    let seq = NEXT_MESSAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("msg-{}-{seq}", now_ms())
}

/// Client-side case-insensitive filter for short queries before `SearchSessions` kicks in.
pub fn filter_sessions<'a>(items: &'a [SessionMeta], query: &str) -> Vec<&'a SessionMeta> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return items.iter().collect();
    }
    items
        .iter()
        .filter(|meta| {
            meta.title().to_ascii_lowercase().contains(&needle)
                || meta
                    .cwd
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains(&needle)
                || meta
                    .git_branch
                    .as_deref()
                    .is_some_and(|b| b.to_ascii_lowercase().contains(&needle))
        })
        .collect()
}
