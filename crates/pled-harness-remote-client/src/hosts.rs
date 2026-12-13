//! Paired remote hosts, as any frontend knows them: one directory per host under
//! `<state>/remotes/<name>/`, holding the device identity (`remote-device.json`) and the
//! frontend's per-host state laid out like [`Paths::under`] (session cache, remembered
//! model, composer history, pinned projects), so two hosts never share a cache.
//!
//! A host paired before reconnects with its saved identity ([`RemoteHost::connect`]); a
//! new one pairs with the code its daemon printed ([`RemoteHost::pair`]). No local daemon
//! is involved in either.

use std::path::{Path, PathBuf};

use pled_harness_client::{Client, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_i18n::t;

use crate::RemoteClientError;

/// The directory under the state dir that holds one directory per paired remote.
pub const REMOTES_DIR: &str = "remotes";

/// The name a remote gets when none is given and none is paired yet.
pub const DEFAULT_NAME: &str = "default";

/// Longest remote name (it is a directory name and shows in the window title).
pub const MAX_NAME_CHARS: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("{}", t!("shell-remote-error-invalid-name", name = format!("{:?}", .0)))]
    InvalidName(String),
    #[error("{}", t!("shell-remote-error-ambiguous", names = .0.join(", ")))]
    Ambiguous(Vec<String>),
    #[error(
        "{}",
        t!("shell-remote-error-list", path = path.display().to_string(), error = source.to_string())
    )]
    List {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Client(#[from] RemoteClientError),
}

/// One remote host as this computer knows it: its name and its directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteHost {
    name: String,
    dir: PathBuf,
}

impl RemoteHost {
    /// The remote `name` of the installation whose paths are `local`.
    pub fn new(local: &Paths, name: &str) -> Result<Self, HostError> {
        let name = name.trim();
        if !is_valid_name(name) {
            return Err(HostError::InvalidName(name.to_owned()));
        }
        Ok(Self {
            name: name.to_owned(),
            dir: remotes_dir(local).join(name),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Where the identity and the frontend's per-host state live.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether this computer holds an identity for the host (a broken file is an error).
    pub fn is_paired(&self) -> Result<bool, HostError> {
        Ok(crate::is_paired(&self.dir)?)
    }

    /// The paths a frontend driving this host works with: its own state, cache and data
    /// under [`Self::dir`]; this computer's `config.toml` (appearance, themes) and runtime
    /// dir.
    pub fn window_paths(&self, local: &Paths) -> Paths {
        let under = Paths::under(&self.dir);
        Paths {
            config_file: local.config_file.clone(),
            runtime_dir: local.runtime_dir.clone(),
            ..under
        }
    }

    /// Pairs with the host that printed `code` (its daemon's `pled remote pair`, or
    /// Settings › Remote), saves the identity under [`Self::dir`], and returns a
    /// connected client.
    pub async fn pair(
        &self,
        code: &str,
        device_name: &str,
        app_version: &str,
    ) -> Result<(Client, EventReceiver), HostError> {
        Ok(crate::pair(&self.dir, code, device_name, app_version).await?)
    }

    /// Resumes the saved identity and returns a connected client that re-dials the relay
    /// by itself when the link drops.
    pub async fn connect(&self, app_version: &str) -> Result<(Client, EventReceiver), HostError> {
        Ok(crate::connect(&self.dir, app_version).await?)
    }
}

/// `<state>/remotes`.
pub fn remotes_dir(local: &Paths) -> PathBuf {
    local.state_dir.join(REMOTES_DIR)
}

/// Letters, digits, `.`, `-`, `_`; 1 to [`MAX_NAME_CHARS`]; not starting with `.` (so never
/// `.` or `..`, and never hidden).
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The names of the paired remotes, sorted.
pub fn paired_names(local: &Paths) -> Result<Vec<String>, HostError> {
    let dir = remotes_dir(local);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(HostError::List { path: dir, source }),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_valid_name(name))
        .filter(|name| crate::identity_path(&dir.join(name)).is_file())
        .collect();
    names.sort();
    Ok(names)
}

/// The remote `name` means: the named one (paired or not); without a name the only paired
/// one, or [`DEFAULT_NAME`] when none is. Several paired and no name: an error that lists
/// them.
pub fn choose(local: &Paths, requested: Option<&str>) -> Result<RemoteHost, HostError> {
    if let Some(name) = requested.filter(|name| !name.trim().is_empty()) {
        return RemoteHost::new(local, name);
    }
    let mut paired = paired_names(local)?;
    match paired.len() {
        0 => RemoteHost::new(local, DEFAULT_NAME),
        1 => RemoteHost::new(local, &paired.remove(0)),
        _ => Err(HostError::Ambiguous(paired)),
    }
}

/// A host for a pairing code that names none (a `pled://pair/…` link): [`DEFAULT_NAME`] while
/// that one is free, else `default-2`, `default-3`, ... so a link never lands on a host that is
/// paired already.
pub fn new_host(local: &Paths) -> Result<RemoteHost, HostError> {
    let paired = paired_names(local)?;
    let name = std::iter::once(DEFAULT_NAME.to_owned())
        .chain((2..).map(|n| format!("{DEFAULT_NAME}-{n}")))
        .find(|name| !paired.contains(name))
        .unwrap_or_else(|| DEFAULT_NAME.to_owned());
    RemoteHost::new(local, &name)
}

/// The name this computer pairs under unless the user types another: its host name.
pub fn default_device_name() -> String {
    hostname()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "desktop".to_owned())
}

#[cfg(unix)]
fn hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is valid for writes of `buf.len()` bytes, the length passed in.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&byte| byte == 0).unwrap_or(buf.len());
    Some(String::from_utf8_lossy(&buf[..end]).into_owned())
}

#[cfg(not(unix))]
fn hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod hosts_tests;
