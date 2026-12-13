//! What a host tells an embedded [`HarnessPanel`](super::HarnessPanel) at construction.

use std::path::PathBuf;

use pled_harness_client::ClientOptions;
use pled_harness_config::{APP_VERSION, Paths};
use pled_harness_types::{Attach, Config};
use tokio::runtime::Handle;

use crate::GuiOptions;

/// Whether (and with what) the panel may start the Pled Harness daemon.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DaemonPolicy {
    /// Connect to a running daemon only. Nothing is started, stopped or replaced: constructing
    /// the panel never launches a process. A missing daemon shows as a connection error.
    #[default]
    ConnectOnly,
    /// Start the daemon from `binary` (`<binary> serve`) when none answers on the socket. A
    /// running daemon is never stopped or replaced, whatever its version.
    Spawn {
        binary: PathBuf,
        /// The `PLED_HOME` of the daemon: the root `paths` is laid out under
        /// (`Paths::under(home)`), so the daemon and the panel share one state. `None` leaves
        /// the environment alone and the daemon finds the user's own.
        home: Option<PathBuf>,
    },
}

/// Everything the host chooses for one panel.
#[derive(Clone, Debug)]
pub struct EmbedOptions {
    /// Where Pled Harness keeps its state: config, data, cache, the daemon's socket and logs. The host
    /// picks these so an embedded panel stays apart from the user's own (e.g. `Paths::under`).
    pub paths: Paths,
    /// The daemon's socket when it is not `paths.socket_path()`.
    pub socket: Option<PathBuf>,
    /// The runtime the daemon connection and background work run on. It must be driven by threads
    /// other than the GPUI main thread (a multi-thread runtime, or a current-thread one with its
    /// own thread): the panel waits for its connection to close when it is dropped.
    pub runtime: Handle,
    /// The project the panel's sessions work in.
    pub project_root: PathBuf,
    /// Whether the panel may start the daemon.
    pub daemon: DaemonPolicy,
    /// The configuration to start with. When `None` the panel reads it from `paths` on the
    /// runtime's blocking pool and shows nothing but its measuring element until it arrives, so
    /// construction never touches the disk on the UI thread.
    pub config: Option<Config>,
    /// The session to attach to; the latest one of `project_root` when `None`.
    pub attach: Option<Attach>,
    /// Register Pled Harness's key bindings (once per app, scoped to its key contexts). Turn off
    /// when the host binds the actions itself.
    pub register_keybindings: bool,
}

impl EmbedOptions {
    /// Options with the safe defaults: connect only, the latest session of `project_root`,
    /// key bindings on.
    pub fn new(paths: Paths, runtime: Handle, project_root: PathBuf) -> Self {
        Self {
            paths,
            socket: None,
            runtime,
            project_root,
            daemon: DaemonPolicy::ConnectOnly,
            config: None,
            attach: None,
            register_keybindings: true,
        }
    }

    /// The panel's app options (with `config`, however it was got): the same ones the standalone
    /// app starts from.
    pub(crate) fn into_gui_options(self, config: Config) -> GuiOptions {
        let mut client = ClientOptions::new(self.paths, APP_VERSION);
        client.socket = self.socket;
        match self.daemon {
            DaemonPolicy::ConnectOnly => client.spawn_daemon = false,
            DaemonPolicy::Spawn { binary, home } => {
                client.spawn_daemon = true;
                client.exe = Some(binary);
                client.daemon_home = home;
            }
        }
        // A daemon that is already there is not ours to stop.
        client.replace_outdated_daemon = false;
        let attach = self.attach.unwrap_or_else(|| Attach::Latest {
            cwd: self.project_root.clone(),
        });
        GuiOptions {
            client,
            config,
            attach,
            attach_overrides: Vec::new(),
            initial_prompt: None,
            cwd: self.project_root,
            app_version: APP_VERSION.to_owned(),
            remote: None,
            pair_code: None,
        }
    }
}

/// The user's configuration, or the defaults when it cannot be read (logged; settings still open).
pub(super) fn load_config(paths: &Paths) -> Config {
    pled_harness_config::load(paths).unwrap_or_else(|error| {
        log::error!("pled: cannot read the configuration, using defaults: {error}");
        Config::default()
    })
}

#[cfg(test)]
#[path = "options_tests.rs"]
mod options_tests;
