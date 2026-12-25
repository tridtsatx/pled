//! Filesystem layout.

#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use crate::socket;

/// Folder of the Antigravity transport's own data inside the data dir.
pub const ANTIGRAVITY_DIR_NAME: &str = "antigravity";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub state_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

/// `$HOME/.pled`: the last resort when the platform's base dirs are unknown.
fn home_pled() -> PathBuf {
    dirs::home_dir()
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".pled")
}

/// An XDG base directory: `$var` when set to an absolute path, else `$HOME/<default_rel>`.
/// Every Unix gets the same layout, macOS included (`dirs` would pick `~/Library/...` there,
/// where the docs, the memory tool and the secret-path rules all say `~/.config/pled`).
/// Falls back to the `HOME` env var when `dirs::home_dir()` returns `None` (e.g. Android).
#[cfg(unix)]
fn base_dir(var: &str, default_rel: &str) -> Option<PathBuf> {
    base_dir_from(
        std::env::var_os(var),
        dirs::home_dir(),
        std::env::var_os("HOME"),
        default_rel,
    )
}

#[cfg(unix)]
fn base_dir_from(
    xdg: Option<OsString>,
    dirs_home: Option<PathBuf>,
    env_home: Option<OsString>,
    default_rel: &str,
) -> Option<PathBuf> {
    if let Some(dir) = xdg.map(PathBuf::from).filter(|dir| dir.is_absolute()) {
        return Some(dir);
    }
    dirs_home
        .or_else(|| env_home.filter(|s| !s.is_empty()).map(PathBuf::from))
        .map(|home| home.join(default_rel))
}

/// The runtime dir: `$XDG_RUNTIME_DIR/pled`, else `private_fallback` as is (macOS:
/// `<state_dir>/run`), else `$TMPDIR/pled-<uid>` (Android/Termux has no `/tmp`),
/// else `/tmp/pled-<uid>`.
#[cfg(unix)]
fn runtime_dir_from(
    xdg_runtime: Option<OsString>,
    private_fallback: Option<PathBuf>,
    tmpdir: Option<OsString>,
    uid: u32,
) -> PathBuf {
    match xdg_runtime.filter(|s| !s.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("pled"),
        None => private_fallback.unwrap_or_else(|| {
            match tmpdir.map(PathBuf::from).filter(|dir| dir.is_absolute()) {
                Some(dir) => dir.join(format!("pled-{uid}")),
                None => PathBuf::from(format!("/tmp/pled-{uid}")),
            }
        }),
    }
}

/// The XDG layout, the same on every Unix.
#[cfg(unix)]
fn platform_paths() -> Paths {
    let home_pled = home_pled();
    let config_file = base_dir("XDG_CONFIG_HOME", ".config")
        .map(|dir| dir.join("pled").join("config.toml"))
        .unwrap_or_else(|| home_pled.join("config.toml"));
    let data_dir = base_dir("XDG_DATA_HOME", ".local/share")
        .map(|d| d.join("pled"))
        .unwrap_or_else(|| home_pled.join("data"));
    let state_dir = base_dir("XDG_STATE_HOME", ".local/state")
        .map(|d| d.join("pled"))
        .unwrap_or_else(|| home_pled.join("state"));
    let cache_dir = base_dir("XDG_CACHE_HOME", ".cache")
        .map(|d| d.join("pled"))
        .unwrap_or_else(|| home_pled.join("cache"));
    let runtime_dir = runtime_dir_from(
        std::env::var_os("XDG_RUNTIME_DIR"),
        // macOS has no XDG_RUNTIME_DIR. Its per-user `$TMPDIR` is private, but the system
        // deletes files there that sit untouched for days, which would take a long-lived
        // daemon's socket with it; the state dir is private and never swept.
        cfg!(target_os = "macos").then(|| state_dir.join("run")),
        std::env::var_os("TMPDIR"),
        socket::current_uid(),
    );
    Paths {
        config_file,
        data_dir,
        state_dir,
        cache_dir,
        runtime_dir,
    }
}

/// The Known Folders layout ([`windows_paths`]), else everything under `%USERPROFILE%\.pled`.
#[cfg(windows)]
fn platform_paths() -> Paths {
    windows_paths(dirs::config_dir(), dirs::data_local_dir())
        .unwrap_or_else(|| Paths::under(&home_pled()))
}

/// Windows Known Folders layout: config in `%APPDATA%\Pled`, data, state, cache and the
/// runtime (pid file) under `%LOCALAPPDATA%\Pled`. Pure over the two roots so it is tested
/// on every OS; `None` when a root is unknown.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn windows_paths(roaming: Option<PathBuf>, local: Option<PathBuf>) -> Option<Paths> {
    let roaming = roaming?;
    let local = local?.join("Pled");
    Some(Paths {
        config_file: roaming.join("Pled").join("config.toml"),
        data_dir: local.join("data"),
        state_dir: local.join("state"),
        cache_dir: local.join("cache"),
        runtime_dir: local.join("run"),
    })
}

impl Paths {
    /// Resolve from the environment (see crate docs): `PLED_HOME` holds everything, else the
    /// platform layout with `PLED_CONFIG` overriding the config file. Never fails: falls back
    /// to `$HOME/.pled/...` and `/tmp/pled-<uid>` when the base dirs are unknown.
    pub fn discover() -> Paths {
        if let Some(home) = std::env::var_os("PLED_HOME").filter(|s| !s.is_empty()) {
            return Paths::under(Path::new(&home));
        }
        let paths = platform_paths();
        match std::env::var_os("PLED_CONFIG").filter(|s| !s.is_empty()) {
            Some(config) => Paths {
                config_file: PathBuf::from(config),
                ..paths
            },
            None => paths,
        }
    }

    /// Everything under `root` (tests, `PLED_HOME`).
    pub fn under(root: &Path) -> Paths {
        Paths {
            config_file: root.join("config.toml"),
            data_dir: root.join("data"),
            state_dir: root.join("state"),
            cache_dir: root.join("cache"),
            runtime_dir: root.join("run"),
        }
    }

    /// Create data/state/cache/runtime dirs (runtime dir and the socket's dir mode 0700).
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.state_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.runtime_dir)?;
        // A socket that did not fit in the runtime dir lives in a short dir of its own.
        let socket_dir = self.socket_path().parent().map(Path::to_path_buf);
        if let Some(dir) = socket_dir.filter(|dir| *dir != self.runtime_dir) {
            std::fs::create_dir_all(&dir)?;
            private_dir(&dir)?;
        }
        std::fs::create_dir_all(self.spool_dir())?;
        std::fs::create_dir_all(self.tool_output_dir())?;
        std::fs::create_dir_all(self.mcp_cache_dir())?;

        private_dir(&self.runtime_dir)
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_file.clone()
    }

    /// Provider definitions live next to `config.toml` in `providers.toml`.
    pub fn providers_file(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("providers.toml"))
            .unwrap_or_else(|| PathBuf::from("providers.toml"))
    }

    /// Keyboard preferences live next to `config.toml` in `keybindings.toml`.
    pub fn keybindings_file(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("keybindings.toml"))
            .unwrap_or_else(|| PathBuf::from("keybindings.toml"))
    }

    pub fn auth_file(&self) -> PathBuf {
        self.state_dir.join("auth.json")
    }

    /// How many times each skill was loaded (`pled_harness_skills`), the "most used"
    /// half of the prompt's skill list.
    pub fn skill_usage_file(&self) -> PathBuf {
        self.state_dir.join("skill-usage.json")
    }

    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("pled.db")
    }

    /// The user's language files, `<config dir>/locales/<lang>.ftl`.
    pub fn locales_dir(&self) -> PathBuf {
        self.config_file
            .parent()
            .map_or_else(|| PathBuf::from("locales"), |dir| dir.join("locales"))
    }

    pub fn daemon_log(&self) -> PathBuf {
        self.state_dir.join("daemon.log")
    }

    pub fn client_log(&self) -> PathBuf {
        self.state_dir.join("client.log")
    }

    /// `pled acp` logs separately: Zed runs one per window.
    pub fn acp_log(&self) -> PathBuf {
        self.state_dir.join("acp.log")
    }

    /// Prompt and `!` history (`history.jsonl`, one `{ts, cwd, text}` per
    /// line), appended by the client and compacted when it loads.
    pub fn history_file(&self) -> PathBuf {
        self.state_dir.join("history.jsonl")
    }

    pub fn spool_dir(&self) -> PathBuf {
        self.state_dir.join("tasks")
    }

    pub fn tool_output_dir(&self) -> PathBuf {
        self.state_dir.join("tool-output")
    }

    /// Files `pled mcp call` writes for non-text results, one subdirectory per session
    /// (`pled_harness_mcp::blobs` bounds each). Swept when the daemon starts.
    pub fn mcp_blob_dir(&self) -> PathBuf {
        self.tool_output_dir().join("mcp")
    }

    pub fn mcp_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("mcp")
    }

    /// Content-addressed image store (`pled_harness_image::store`), shared by the daemon and
    /// the desktop client. Capped and evicted by the daemon at start.
    pub fn images_dir(&self) -> PathBuf {
        self.data_dir.join("images")
    }

    /// Files remote clients uploaded so a message can attach them
    /// (`pled_harness_core::uploads`): `<sha256>/<name>` per file, capped and evicted
    /// oldest-first by the daemon.
    pub fn uploads_dir(&self) -> PathBuf {
        self.data_dir.join("uploads")
    }

    /// The Antigravity transport's workspace and state (`pled_harness_transport::antigravity`).
    pub fn antigravity_dir(&self) -> PathBuf {
        self.data_dir.join(ANTIGRAVITY_DIR_NAME)
    }

    pub fn catalog_cache_file(&self) -> PathBuf {
        self.cache_dir.join("catalog.json")
    }

    /// The last install/sign-in probe of the external-CLI transports, so a daemon
    /// restart answers `ListAuth` with it at once (`pled_harness_core`).
    pub fn transport_status_cache_file(&self) -> PathBuf {
        self.cache_dir.join("transport-status.json")
    }

    /// The reference model catalog as fetched (`pled_harness_provider::reference`).
    pub fn reference_catalog_file(&self) -> PathBuf {
        self.cache_dir.join("reference-models.json.zst")
    }

    /// The provider promo windows read from their docs pages (`pled_harness_provider::promo`).
    pub fn promo_cache_file(&self) -> PathBuf {
        self.cache_dir.join("promos.json")
    }

    /// The last resolver measurement (`pled_harness_net`), reused for 24 h.
    pub fn dns_pick_file(&self) -> PathBuf {
        self.state_dir.join("dns-pick.json")
    }

    /// When the daemon last asked the release server and what it answered (`pled_harness_update`).
    pub fn update_state_file(&self) -> PathBuf {
        self.state_dir.join("update.json")
    }

    /// Hosts remembered as HTTP/1.1-only after an HTTP/2 stall (`pled_harness_net`).
    pub fn http1_hosts_file(&self) -> PathBuf {
        self.state_dir.join("http1-hosts.json")
    }

    /// The daemon socket: `daemon.sock` in the runtime dir, or when that path is longer than
    /// `sun_path` allows (macOS: 104 bytes), a hashed name in `/tmp/pled-<uid>/`
    /// ([`socket::fit_socket_path`]). Clients and the daemon derive the same path.
    /// On Windows this is the runtime dir path plus `daemon.sock`, used only as the address
    /// the named pipe name is derived from by `pled-harness-ipc` (no file is created).
    pub fn socket_path(&self) -> PathBuf {
        #[cfg(unix)]
        {
            socket::fit_socket_path(self.runtime_dir.join("daemon.sock"))
        }
        #[cfg(not(unix))]
        {
            self.runtime_dir.join("daemon.sock")
        }
    }

    /// Pid file next to the socket, used by `pled daemon status`.
    pub fn pid_file(&self) -> PathBuf {
        self.runtime_dir.join("daemon.pid")
    }

    /// Single-instance lock file next to the pid file. A separate file because the lock is
    /// mandatory on Windows, and clients read the pid file.
    pub fn lock_file(&self) -> PathBuf {
        self.runtime_dir.join("daemon.lock")
    }

    /// Global memory file (`~/.config/pled/memory.md` or next to `config.toml`).
    pub fn memory_file(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("memory.md"))
            .unwrap_or_else(|| PathBuf::from("memory.md"))
    }

    /// Skills directory (`~/.config/pled/skills` or next to `config.toml`).
    pub fn skills_dir(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("skills"))
            .unwrap_or_else(|| PathBuf::from("skills"))
    }

    /// User prompt templates run as `/<name>` (`~/.config/pled/commands`
    /// or next to `config.toml`), the global half of `.pled/commands`.
    pub fn commands_dir(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("commands"))
            .unwrap_or_else(|| PathBuf::from("commands"))
    }

    /// Named subagent definitions (`~/.config/pled/agents` or next to
    /// `config.toml`), the global half of `.pled/agents` discovery.
    pub fn agents_dir(&self) -> PathBuf {
        self.config_file
            .parent()
            .map(|p| p.join("agents"))
            .unwrap_or_else(|| PathBuf::from("agents"))
    }
}

/// Mode 0700 (the dir holds sockets and the pid file); a no-op off Unix.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod paths_tests;
