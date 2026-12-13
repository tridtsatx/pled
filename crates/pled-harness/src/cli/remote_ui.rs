//! `pled --remote [NAME]`: drive the Pled Harness on another machine through the relay.
//! The desktop GUI opens the remote window; without a GUI (or a display) the terminal
//! UI runs against the host instead, so a Windows client can drive a daemon in WSL2 or
//! on a VPS. A host paired before reconnects with its saved identity; a new one asks for
//! the code `pled remote pair` printed on it. No local daemon starts.

use std::path::PathBuf;

use anyhow::Context as _;
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_remote_client::hosts::{self, RemoteHost};
use pled_harness_types::{Attach, Config, SessionId};

/// What `--remote` takes from the command line.
pub(super) struct RemoteArgs {
    /// `--remote NAME`; `None` for a bare `--remote` (the only paired host, or a new one).
    pub(super) name: Option<String>,
    /// `-s ID`: a session on the host.
    pub(super) session: Option<String>,
    pub(super) prompt: Option<String>,
    /// `--remote` came on `pled tui`, which asks for the terminal UI even where a GUI
    /// exists.
    pub(super) force_tui: bool,
    /// A pairing code already in hand (`pled open-url pled://pair/1/…`): pairing uses it
    /// instead of asking on the terminal, and the GUI's connect dialog starts with it.
    pub(super) pair_code: Option<String>,
}

/// The attach a remote UI starts with: a session id resumes it, otherwise the host's
/// newest session opens (`Attach::Latest`, resolved against the host's own list).
fn remote_attach(session: Option<String>) -> Attach {
    match session {
        Some(id) => Attach::Resume {
            session: SessionId::new(id),
        },
        // This computer's folder means nothing on the host.
        None => Attach::Latest {
            cwd: PathBuf::from("/"),
        },
    }
}

fn runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))
}

/// Asks for the pairing code on the terminal; a `pled://pair/1/…` link pasted whole works
/// (the parse trims it).
fn read_pairing_code() -> anyhow::Result<String> {
    use std::io::{IsTerminal as _, Write as _};
    anyhow::ensure!(
        std::io::stdin().is_terminal(),
        "{}",
        t!("cli-remote-tui-pair-no-terminal")
    );
    eprint!("{} ", t!("cli-remote-tui-pair-prompt"));
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context(t!("cli-remote-tui-pair-read-failed"))?;
    let code = line.trim().to_owned();
    anyhow::ensure!(!code.is_empty(), "{}", t!("cli-remote-tui-pair-empty"));
    Ok(code)
}

/// The folder on the host a first session starts in, when the host has none yet.
fn read_host_folder() -> anyhow::Result<PathBuf> {
    use std::io::{IsTerminal as _, Write as _};
    anyhow::ensure!(
        std::io::stdin().is_terminal(),
        "{}",
        t!("cli-remote-tui-folder-no-terminal")
    );
    eprint!("{} ", t!("cli-remote-tui-folder-prompt"));
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context(t!("cli-remote-tui-folder-read-failed"))?;
    let folder = line.trim();
    anyhow::ensure!(!folder.is_empty(), "{}", t!("cli-remote-tui-folder-empty"));
    Ok(PathBuf::from(folder))
}

/// Connects to the host, pairing first when this computer holds no identity, and picks
/// what the TUI attaches to: the named session, else the host's newest, else a new
/// session in a folder asked for on the terminal. The client is closed afterwards; the
/// TUI dials again with the saved identity.
fn remote_start(
    host: &RemoteHost,
    session: Option<String>,
    pair_code: Option<&str>,
) -> anyhow::Result<Attach> {
    if let Some(id) = session {
        ensure_paired(host, pair_code)?;
        return Ok(Attach::Resume {
            session: SessionId::new(id),
        });
    }
    let rt = runtime()?;
    let sessions: anyhow::Result<_> = rt.block_on(async {
        let (client, events) = dial(host, pair_code).await?;
        let listed = client.list_sessions(1, None).await;
        drop(events);
        client.close().await;
        Ok(listed?)
    });
    let sessions = sessions?;
    match sessions.into_iter().next() {
        Some(meta) => Ok(Attach::Resume { session: meta.id }),
        None => Ok(Attach::New {
            cwd: read_host_folder()?,
            model: None,
            effort: None,
            mode: None,
        }),
    }
}

/// Pairs when unpaired (with `pair_code`, else the code read on the terminal), then returns
/// a connected client and its event stream.
async fn dial(
    host: &RemoteHost,
    pair_code: Option<&str>,
) -> anyhow::Result<(
    pled_harness_client::Client,
    pled_harness_client::EventReceiver,
)> {
    if host.is_paired()? {
        return host
            .connect(pled_harness_config::APP_VERSION)
            .await
            .map_err(|error| anyhow::anyhow!(error.to_string()));
    }
    let code = match pair_code {
        Some(code) => code.to_owned(),
        None => read_pairing_code()?,
    };
    let device = hosts::default_device_name();
    host.pair(&code, &device, pled_harness_config::APP_VERSION)
        .await
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

/// Pairs when the host has no identity yet, then drops the link.
fn ensure_paired(host: &RemoteHost, pair_code: Option<&str>) -> anyhow::Result<()> {
    if host.is_paired()? {
        return Ok(());
    }
    let rt = runtime()?;
    rt.block_on(async {
        let (client, events) = dial(host, pair_code).await?;
        drop(events);
        client.close().await;
        Ok::<(), anyhow::Error>(())
    })
}

/// The TUI against the host (`pled --remote` without a GUI, `pled tui --remote`).
fn run_tui(
    args: RemoteArgs,
    paths: Paths,
    config: Config,
    log_level: log::LevelFilter,
    timing: bool,
    t_start: std::time::Instant,
) -> anyhow::Result<()> {
    let host = hosts::choose(&paths, args.name.as_deref())?;
    let attach = remote_start(&host, args.session, args.pair_code.as_deref())?;
    let launch = super::interactive::prepare_interactive(
        super::interactive::InteractiveArgs {
            prompt: args.prompt,
            session: None,
            continue_latest: false,
            model: None,
            effort: None,
            mode: None,
            dir: None,
            socket: None,
            analyze_mode: false,
        },
        paths.clone(),
        config,
        paths.socket_path(),
        log_level,
        timing,
        t_start,
    )?;
    super::interactive::launch_tui(launch.for_remote(host, attach))
}

/// The GUI's options for a window on the remote host (pure: no window, no network).
#[cfg(feature = "gui")]
pub(super) fn gui_options(
    args: RemoteArgs,
    paths: Paths,
    config: Config,
) -> anyhow::Result<pled_harness_gui::GuiOptions> {
    let host = pled_harness_gui::remote::choose(&paths, args.name.as_deref())?;
    let cwd = PathBuf::from("/");
    let attach = remote_attach(args.session);
    let mut client =
        pled_harness_client::ClientOptions::new(paths, pled_harness_config::APP_VERSION);
    client.spawn_daemon = false;
    client.replace_outdated_daemon = false;
    Ok(pled_harness_gui::GuiOptions {
        client,
        config,
        attach,
        attach_overrides: Vec::new(),
        initial_prompt: args.prompt,
        cwd,
        app_version: pled_harness_config::APP_VERSION.to_owned(),
        remote: Some(host),
        pair_code: args.pair_code,
    })
}

/// Opens the GUI when this build has one, a window system is reachable and the user
/// did not ask for the TUI (`pled tui --remote`); the terminal UI otherwise.
pub(super) fn run(
    args: RemoteArgs,
    paths: Paths,
    config: Config,
    log_level: log::LevelFilter,
    timing: bool,
    t_start: std::time::Instant,
) -> anyhow::Result<()> {
    let force_tui = args.force_tui;
    #[cfg(feature = "gui")]
    if !force_tui && super::interactive::has_graphical_display() {
        pled_harness_config::logging::init_file_logger(&paths.client_log(), log_level)
            .context(t!("cli-client-logger-failed"))?;
        let options = gui_options(args, paths, config)?;
        log::info!(
            "pled GUI starting for remote {}",
            options.remote.as_ref().map_or("", |host| host.name())
        );
        pled_harness_gui::run(options)?;
        return Ok(());
    }
    #[cfg(not(feature = "gui"))]
    let _ = force_tui;
    run_tui(args, paths, config, log_level, timing, t_start)
}

#[cfg(test)]
#[path = "remote_ui_tests.rs"]
mod remote_ui_tests;
