//! Resolution: global `[sandbox]` config + the project's `.pled/sandbox.toml`
//! (consent-gated) + the built-in lists → one [`SandboxPolicy`] per session.
//!
//! How the layers combine:
//! - **Global config** and the built-ins always apply.
//! - **Project file, narrowing** (`deny_read`, `deny_write`) always applies: it
//!   can only take access away.
//! - **Project file, widening** (`allow_read`, `allow_write`, `network_allow`)
//!   applies only if the [`ConsentStore`] holds an approval for this project
//!   root, file content and resolved grants; otherwise it is reported as
//!   [`Resolved::pending_consent`] and has no effect.
//! - **Deny beats allow**, always: nothing re-opens a denied path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pled_harness_types::config::SandboxMode;
use pled_harness_types::config::sandbox_config::MAX_LIST_ENTRIES;
use pled_harness_types::{NetworkPolicy, ReadScope, SandboxPolicy, SandboxPreset};
use pled_harness_types::{SandboxConfig, SandboxNetwork};

use crate::consent::ConsentStore;
use crate::defaults::{
    DENY_LOCAL, DENY_ROAMING, SOCKETS_AGENT, SOCKETS_BUS, SOCKETS_DOCKER, SocketGroup,
    builtin_deny_read, system_read_roots,
};
use crate::fsresolve::{PathError, is_within, resolve_path};
use crate::gitdir::git_layout;
use crate::lists::{EntryOrigin, Lists, ResolveWarning, dedup, prune_covered};
use crate::presets::preset_paths;
use crate::project::{PROJECT_FILE_REL, load_project_file};

/// The platform whose built-in lists apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    Linux,
    Macos,
    Windows,
}

impl HostOs {
    /// The OS this binary was built for.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Linux
        }
    }

    /// Whether the default file system compares names case-insensitively.
    pub fn case_insensitive_paths(self) -> bool {
        match self {
            Self::Macos | Self::Windows => true,
            Self::Linux => false,
        }
    }
}

/// Everything about the machine and the running pled that resolution needs,
/// handed in so tests (and a daemon with `PLED_HOME`) control it.
#[derive(Clone, Debug)]
pub struct ResolveEnv {
    /// The user's home (`~`).
    pub home: PathBuf,
    /// Variables available to `$VAR` in the user's config.
    pub vars: BTreeMap<String, String>,
    pub os: HostOs,
    /// pled's credential files (`providers.toml`, `auth.json`): unreadable
    /// and unwritable. Not whole directories: spooled tool output lives in the
    /// state dir and the agent must keep reading it.
    pub own_secret_files: Vec<PathBuf>,
    /// pled's own settings (`config.toml`, the consent file): readable but
    /// not writable, so a command cannot switch the sandbox off or approve
    /// itself when the project root is the home directory.
    pub own_protected_files: Vec<PathBuf>,
    /// Directories the agent must read although `strict` hides everything else
    /// (task spool, tool-output spool).
    pub own_read_dirs: Vec<PathBuf>,
}

impl ResolveEnv {
    /// The home directory, process environment and current OS; the `own_*` lists
    /// are empty and the daemon fills them from its `Paths`.
    pub fn from_process() -> Result<Self, ResolveError> {
        #[cfg(not(windows))]
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .ok_or(ResolveError::NoHome)?;
        let vars = std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        #[cfg(windows)]
        let (home, vars) = windows_env(
            vars,
            dirs::home_dir(),
            dirs::config_dir(),
            dirs::data_local_dir(),
        )?;
        Ok(Self {
            home,
            vars,
            os: HostOs::current(),
            own_secret_files: Vec::new(),
            own_protected_files: Vec::new(),
            own_read_dirs: Vec::new(),
        })
    }
}

/// The Windows profile, not a possibly unrelated Git Bash HOME, anchors `~`.
#[cfg(any(windows, test))]
fn windows_env(
    mut vars: BTreeMap<String, String>,
    profile: Option<PathBuf>,
    roaming: Option<PathBuf>,
    local: Option<PathBuf>,
) -> Result<(PathBuf, BTreeMap<String, String>), ResolveError> {
    let home = profile
        .into_iter()
        .chain(
            ["USERPROFILE", "HOME"]
                .into_iter()
                .filter_map(|key| vars.get(key).map(PathBuf::from)),
        )
        .find(|path| path.is_absolute())
        .ok_or(ResolveError::NoHome)?;
    for (name, dir) in [
        ("HOME", Some(home.as_path())),
        ("USERPROFILE", Some(home.as_path())),
        ("APPDATA", roaming.as_deref()),
        ("LOCALAPPDATA", local.as_deref()),
    ] {
        if let Some(path) = dir.and_then(Path::to_str) {
            vars.insert(name.into(), path.into());
        }
    }
    Ok((home, vars))
}

/// Inputs of [`resolve_policy`].
pub struct ResolveRequest<'a> {
    pub config: &'a SandboxConfig,
    /// The session's working directory.
    pub project_root: &'a Path,
    pub consent: &'a ConsentStore,
    pub env: &'a ResolveEnv,
    /// The session's private tmp dir (see [`crate::private_tmp_path`]); it may
    /// not exist yet.
    pub tmp_dir: &'a Path,
}

#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[cfg_attr(windows, error("no absolute Windows profile directory is available"))]
    #[cfg_attr(not(windows), error("HOME is not set to an absolute path"))]
    NoHome,
    #[error("project root {path}: {source}")]
    ProjectRoot { path: PathBuf, source: PathError },
    #[error("project root {0} is not a directory")]
    ProjectRootNotDir(PathBuf),
    #[error("session tmp dir {path}: {source}")]
    TmpDir { path: PathBuf, source: PathError },
}

/// What the project file asks for beyond the user's own configuration and the
/// user has not approved yet. Paths are the resolved ones, i.e. exactly what an
/// approval would grant. The prompt must show all three lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingConsent {
    pub project_root: PathBuf,
    pub file: PathBuf,
    /// Approval key for this project, file content and resolved grants.
    pub sha256: String,
    pub allow_read: Vec<PathBuf>,
    pub allow_write: Vec<PathBuf>,
    pub network_allow: Vec<String>,
}

impl PendingConsent {
    /// Record the user's approval of this exact request. The caller
    /// saves the store and re-resolves.
    pub fn approve_in(&self, store: &mut ConsentStore) {
        store.approve(self.project_root.clone(), self.sha256.clone());
    }
}

/// The outcome of a resolution.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub policy: SandboxPolicy,
    /// Entries dropped and other oddities, for a visible notice.
    pub warnings: Vec<ResolveWarning>,
    /// A project file asking for wider access nobody approved; `None` when the
    /// project has no file, asks for nothing wider, or was approved.
    pub pending_consent: Option<PendingConsent>,
    /// The project file's wider access is approved and applied.
    pub consent_approved: bool,
}

/// What the project file contributes after the consent decision.
#[derive(Default)]
struct ProjectLayer {
    deny_read: Vec<PathBuf>,
    deny_write: Vec<PathBuf>,
    allow_read: Vec<PathBuf>,
    allow_write: Vec<PathBuf>,
    network_allow: Vec<String>,
    pending: Option<PendingConsent>,
    approved: bool,
}

/// Resolve the policy of one session. See the module docs for the layering.
pub fn resolve_policy(req: &ResolveRequest<'_>) -> Result<Resolved, ResolveError> {
    let root = resolve_path(req.project_root).map_err(|source| ResolveError::ProjectRoot {
        path: req.project_root.to_path_buf(),
        source,
    })?;
    if !root.is_dir() {
        return Err(ResolveError::ProjectRootNotDir(root));
    }
    let tmp = resolve_path(req.tmp_dir).map_err(|source| ResolveError::TmpDir {
        path: req.tmp_dir.to_path_buf(),
        source,
    })?;
    let config = req.config;
    if config.mode == SandboxMode::Off {
        return Ok(Resolved {
            policy: SandboxPolicy::off(root, tmp),
            warnings: Vec::new(),
            pending_consent: None,
            consent_approved: false,
        });
    }

    let env = req.env;
    let fold = env.os.case_insensitive_paths();
    // Keep distinct Windows spellings, especially in missing tails. Dropping
    // both case variants of a deny would lose protection when a file appears.
    let prune = |paths| prune_covered(paths, env.os == HostOs::Macos);
    let mut lists = Lists::new(env, &root);
    let project = project_layer(&mut lists, &root, req.consent);
    let git = git_layout(&root);
    lists.warnings.extend(git.warning);

    // Presets: toolchains add paths in both modes, credential presets lift
    // their entry of the built-in secret list.
    let mut preset_read = Vec::new();
    let mut preset_write = Vec::new();
    let mut unprotected = Vec::new();
    for preset in config.presets.enabled() {
        let paths = preset_paths(preset, env.os);
        preset_read.extend(lists.builtin(paths.read.iter().copied()));
        preset_write.extend(lists.builtin(paths.write.iter().copied()));
        unprotected.extend(lists.builtin(paths.unprotect.iter().copied()));
    }

    let mut windows_denied = Vec::new();
    if env.os == HostOs::Windows {
        let folder = |key: &str, fallback: &str| {
            env.vars
                .get(key)
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| env.home.join(fallback))
        };
        let roaming = folder("APPDATA", "AppData/Roaming");
        let local = folder("LOCALAPPDATA", "AppData/Local");
        let secrets: Vec<_> = DENY_ROAMING
            .iter()
            .map(|name| roaming.join(name))
            .chain(DENY_LOCAL.iter().map(|name| local.join(name)))
            .collect();
        windows_denied = lists.given(&secrets, "credentials");
        for (preset, path) in [
            (SandboxPreset::GithubCli, roaming.join("GitHub CLI")),
            (SandboxPreset::GithubCli, roaming.join("gh")),
            (SandboxPreset::NpmAuth, local.join("pnpm/config/auth.ini")),
        ] {
            let paths = lists.given(&[path], "credentials");
            if !config.presets.is_enabled(preset) {
                windows_denied.extend(paths);
            } else if preset == SandboxPreset::GithubCli {
                preset_write.extend(paths);
            } else {
                preset_read.extend(paths);
            }
        }
    }

    let mut writable = vec![root.clone(), tmp.clone()];
    writable.extend(lists.paths(&config.allow_write, EntryOrigin::Config, "allow_write"));
    writable.extend(preset_write);
    writable.extend(git.writable);
    writable.extend(project.allow_write.iter().cloned());
    let writable = prune(writable);

    let read_scope = match config.mode {
        SandboxMode::Strict => ReadScope::Listed,
        SandboxMode::Default | SandboxMode::Off => ReadScope::Everywhere,
    };
    // Windows checks the capability SID on reads too, so that deny-read ACEs
    // work. Even default needs explicit grants for private toolchains and dirs.
    let read_only = if read_scope == ReadScope::Listed || env.os == HostOs::Windows {
        let mut visible: Vec<PathBuf> = lists
            .builtin(system_read_roots(env.os).iter().copied())
            .into_iter()
            .filter(|path| path.exists())
            .collect();
        visible.extend(lists.given(&env.own_read_dirs, "own_read_dirs"));
        visible.extend(preset_read.into_iter().filter(|path| path.exists()));
        visible.extend(lists.paths(&config.allow_read, EntryOrigin::Config, "allow_read"));
        visible.extend(project.allow_read.iter().cloned());
        visible.retain(|path| !writable.iter().any(|rw| is_within(path, rw, fold)));
        prune(visible)
    } else {
        Vec::new()
    };

    let mut denied_read = lists.builtin(builtin_deny_read(env.os));
    // A preset lifts exactly its own built-in entries; the user's and the
    // project's denies below stay.
    denied_read.retain(|rule| {
        !unprotected
            .iter()
            .any(|lifted| is_within(rule, lifted, fold) && is_within(lifted, rule, fold))
    });
    denied_read.extend(windows_denied);
    // Host sockets stay masked unless their preset is on; then, in strict
    // mode, an existing one is also made visible (connecting needs no write mount).
    let mut read_only = read_only;
    if env.os != HostOs::Windows {
        for (group, preset) in [
            (&SOCKETS_DOCKER, Some(SandboxPreset::Docker)),
            (&SOCKETS_AGENT, Some(SandboxPreset::SshAgent)),
            (&SOCKETS_BUS, None),
        ] {
            let mut entries = socket_entries(group, env);
            if preset == Some(SandboxPreset::SshAgent)
                && let Some(sock) = env.vars.get("SSH_AUTH_SOCK").filter(|s| s.starts_with('/'))
            {
                entries.push(sock.clone());
            }
            let paths = lists.paths(&entries, EntryOrigin::Builtin, "sockets");
            if !preset.is_some_and(|preset| config.presets.is_enabled(preset)) {
                denied_read.extend(paths);
            } else if config.mode == SandboxMode::Strict {
                read_only.extend(paths.into_iter().filter(|path| path.exists()));
            }
        }
    }
    let read_only = prune(read_only);
    denied_read.extend(lists.given(&env.own_secret_files, "own_secret_files"));
    denied_read.extend(lists.paths(&config.deny_read, EntryOrigin::Config, "deny_read"));
    denied_read.extend(project.deny_read.iter().cloned());
    let denied_read = prune(denied_read);

    let mut protected = git.protected;
    protected.push(root.join(PROJECT_FILE_REL));
    let mut denied_write = lists.given(&protected, "protected");
    denied_write.extend(lists.given(&env.own_protected_files, "own_protected_files"));
    denied_write.extend(project.deny_write.iter().cloned());
    let denied_write = prune(denied_write);

    if let Some(rule) = denied_read.iter().find(|rule| is_within(&root, rule, fold)) {
        lists.warn(ResolveWarning::ProjectRootDenied {
            root: root.clone(),
            rule: rule.clone(),
        });
    }

    let network = match config.mode {
        SandboxMode::Strict => match config.network {
            SandboxNetwork::Off => NetworkPolicy::Blocked,
            SandboxNetwork::Allowlist => {
                let mut hosts =
                    lists.domains(&config.network_allow, EntryOrigin::Config, "network_allow");
                hosts.extend(project.network_allow.iter().cloned());
                let mut hosts = dedup(hosts);
                hosts.truncate(MAX_LIST_ENTRIES);
                if hosts.is_empty() {
                    NetworkPolicy::Blocked
                } else {
                    NetworkPolicy::Allowlist(hosts)
                }
            }
        },
        SandboxMode::Default | SandboxMode::Off => NetworkPolicy::Full,
    };

    Ok(Resolved {
        policy: SandboxPolicy {
            mode: config.mode,
            project_root: root.clone(),
            tmp_dir: tmp,
            writable_roots: writable,
            read_only_roots: read_only,
            read_scope,
            denied_read,
            denied_write,
            network,
            daemon_socket: None,
            case_insensitive_paths: fold,
        },
        warnings: lists.warnings,
        pending_consent: project.pending,
        consent_approved: project.approved,
    })
}

/// The entries of a socket group for this machine: its absolute ones and the
/// ones under `$XDG_RUNTIME_DIR` when that is set.
fn socket_entries(group: &SocketGroup, env: &ResolveEnv) -> Vec<String> {
    let mut entries: Vec<String> = group.absolute.iter().map(|e| (*e).to_owned()).collect();
    if let Some(runtime) = env
        .vars
        .get("XDG_RUNTIME_DIR")
        .filter(|dir| dir.starts_with('/'))
    {
        let runtime = runtime.trim_end_matches('/');
        entries.extend(group.runtime.iter().map(|name| format!("{runtime}/{name}")));
    }
    entries
}

/// Load the project file and split it into what applies now and what waits for consent.
fn project_layer(lists: &mut Lists<'_>, root: &Path, consent: &ConsentStore) -> ProjectLayer {
    let file = match load_project_file(root) {
        Ok(Some(file)) => file,
        Ok(None) => return ProjectLayer::default(),
        Err(err) => {
            lists.warn(ResolveWarning::ProjectFileIgnored(err.to_string()));
            return ProjectLayer::default();
        }
    };
    let origin = EntryOrigin::ProjectFile;
    let rules = &file.rules;
    let mut layer = ProjectLayer {
        deny_read: lists.paths(&rules.deny_read, origin, "deny_read"),
        deny_write: lists.paths(&rules.deny_write, origin, "deny_write"),
        ..ProjectLayer::default()
    };
    if !rules.widens() {
        return layer;
    }
    let allow_read = lists.paths(&rules.allow_read, origin, "allow_read");
    let allow_write = lists.paths(&rules.allow_write, origin, "allow_write");
    let network_allow = lists.domains(&rules.network_allow, origin, "network_allow");
    let sha256 = ConsentStore::approval_key(
        root,
        &file.sha256,
        &allow_read,
        &allow_write,
        &network_allow,
    );
    if consent.is_approved(root, &sha256) {
        layer.allow_read = allow_read;
        layer.allow_write = allow_write;
        layer.network_allow = network_allow;
        layer.approved = true;
    } else if !(allow_read.is_empty() && allow_write.is_empty() && network_allow.is_empty()) {
        layer.pending = Some(PendingConsent {
            project_root: root.to_path_buf(),
            file: file.path,
            sha256,
            allow_read,
            allow_write,
            network_allow,
        });
    }
    layer
}

#[cfg(test)]
#[path = "resolve_consent_tests.rs"]
mod resolve_consent_tests;
#[cfg(test)]
#[path = "resolve_presets_tests.rs"]
mod resolve_presets_tests;
#[cfg(test)]
#[path = "resolve_tests.rs"]
mod resolve_tests;
