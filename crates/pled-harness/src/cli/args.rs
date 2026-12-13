//! The clap types: the top-level flags, the subcommands and their actions.

use std::path::PathBuf;

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{Parser, Subcommand};

use super::{I18nAction, ServiceAction, SetupAction};

pub const HELP_TEMPLATE: &str = "\x20▄▄▄▄▄
█ ▀ ██
███▀
 ▀▀▀▀▀
pled v{version} — a coding agent that eats your backlog

{usage-heading}
  {usage}

{all-args}{after-help}
";

pub fn cli_styles() -> Styles {
    Styles::styled()
        .header(AnsiColor::Yellow.on_default() | Effects::BOLD)
        .usage(Effects::BOLD.into())
        .literal(AnsiColor::Cyan.on_default())
        .placeholder(Effects::DIMMED.into())
}

#[derive(Parser, Debug)]
#[command(
    name = "pled",
    version = pled_harness_config::DISPLAY_VERSION,
    about = "a coding agent that eats your backlog",
    styles = cli_styles(),
    help_template = HELP_TEMPLATE,
)]
pub struct Cli {
    /// Prompt to send immediately upon launch.
    pub prompt: Option<String>,

    /// Resume an existing session by ID.
    #[arg(short = 's', long = "session", alias = "resume", value_name = "ID")]
    pub session: Option<String>,

    /// Continue the most recent session whose directory is exactly this one
    /// (a new session if there is none).
    #[arg(short = 'c', long = "continue", conflicts_with = "session")]
    pub continue_latest: bool,

    /// Model override in provider/model format (e.g. bubna/gemini-3.8-flash).
    #[arg(long, value_name = "MODEL")]
    pub model: Option<String>,

    /// Reasoning effort override (low, medium, high, max).
    #[arg(long, value_name = "EFFORT")]
    pub effort: Option<String>,

    /// Permission mode override (build, auto, plan, bypass).
    #[arg(long, value_name = "MODE")]
    pub mode: Option<String>,

    /// Working directory for the session.
    #[arg(short = 'C', long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// Path to the daemon Unix domain socket.
    #[arg(long, value_name = "PATH")]
    pub socket: Option<PathBuf>,

    /// Enable `/analyze`: the per-session reading of where the tokens went and
    /// whether the model's context held up. Off by default because the records
    /// behind it are fed on the turn path, and a client that never opens the
    /// page should not pay to build them.
    #[arg(long)]
    pub analyze_mode: bool,

    /// Drive the Pled Harness on another machine through the relay: the host paired as
    /// NAME (or the only paired one); a new one asks for the code `pled remote pair`
    /// printed there. Opens the desktop GUI when this build has one and a display is
    /// reachable, the terminal UI otherwise. Starts no local daemon.
    #[arg(
        long,
        value_name = "NAME",
        num_args = 0..=1,
        conflicts_with_all = ["continue_latest", "model", "effort", "mode", "dir", "socket", "analyze_mode"]
    )]
    pub remote: Option<Option<String>>,

    /// Subcommand to execute instead of launching the desktop GUI.
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Launch the interactive terminal UI (TUI).
    Tui {
        /// Prompt to send immediately upon launch.
        prompt: Option<String>,

        /// Resume an existing session by ID.
        #[arg(short = 's', long = "session", alias = "resume", value_name = "ID")]
        session: Option<String>,

        /// Continue the most recent session whose directory is exactly this one
        /// (a new session if there is none).
        #[arg(short = 'c', long = "continue", conflicts_with = "session")]
        continue_latest: bool,

        /// Model override in provider/model format (e.g. bubna/gemini-3.8-flash).
        #[arg(long, value_name = "MODEL")]
        model: Option<String>,

        /// Reasoning effort override (low, medium, high, max).
        #[arg(long, value_name = "EFFORT")]
        effort: Option<String>,

        /// Permission mode override (build, auto, plan, bypass).
        #[arg(long, value_name = "MODE")]
        mode: Option<String>,

        /// Working directory for the session.
        #[arg(short = 'C', long, value_name = "DIR")]
        dir: Option<PathBuf>,

        /// Path to the daemon Unix domain socket.
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,

        /// Enable `/analyze`: the per-session reading of where the tokens went and
        /// whether the model's context held up.
        #[arg(long)]
        analyze_mode: bool,

        /// Drive the Pled Harness on another machine through the relay: the host
        /// paired as NAME (or the only paired one); a new one asks for the code
        /// `pled remote pair` printed there. Starts no local daemon.
        #[arg(
            long,
            value_name = "NAME",
            num_args = 0..=1,
            conflicts_with_all = ["continue_latest", "model", "effort", "mode", "dir", "socket", "analyze_mode"]
        )]
        remote: Option<Option<String>>,
    },

    /// Start the background daemon server to manage sessions and agents.
    Serve {
        /// Detach and run as a background daemon process.
        #[arg(long)]
        detach: bool,

        /// Path to listen on for client connections.
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
    },

    /// Execute a prompt in headless non-interactive mode without launching the TUI.
    Run {
        /// Prompt to execute; `-` or omitted reads it from stdin until EOF.
        prompt: Option<String>,

        /// Run the prompt in an existing session by ID.
        #[arg(short = 's', long = "session", value_name = "ID")]
        session: Option<String>,

        /// Run the prompt in the most recent session whose directory is exactly this one.
        #[arg(short = 'c', long = "continue", conflicts_with = "session")]
        continue_latest: bool,

        /// Output stream events as newline-delimited JSON.
        #[arg(long)]
        json: bool,

        /// Model override in provider/model format.
        #[arg(long, value_name = "MODEL")]
        model: Option<String>,

        /// Reasoning effort override (low, medium, high, max).
        #[arg(long, value_name = "EFFORT")]
        effort: Option<String>,

        /// Permission mode override (build, auto, plan, bypass).
        #[arg(long, value_name = "MODE")]
        mode: Option<String>,

        /// Working directory for execution.
        #[arg(short = 'C', long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },

    // Developer tool, like calibrate. Read-only JSONL; no daemon connection.
    #[command(hide = true)]
    Measurements,

    /// Report what the running daemon is holding and what it is paying:
    /// resident sessions and agents, transcript bytes, store queue and exec
    /// time, provider admit waits, and session-open cost.
    Stats {
        /// Emit the raw reading as JSON instead of a formatted report.
        #[arg(long)]
        json: bool,
    },

    /// Show the sandbox policy for the current directory without opening a session.
    #[cfg(windows)]
    Sandbox {
        #[command(subcommand)]
        action: Option<SandboxAction>,
    },

    /// List or delete recorded sessions.
    Sessions {
        /// Session action to perform (defaults to listing sessions).
        #[command(subcommand)]
        action: Option<SessionsAction>,
    },

    /// Manage Model Context Protocol (MCP) servers.
    Mcp {
        /// MCP action to perform (defaults to listing servers).
        #[command(subcommand)]
        action: Option<McpAction>,
    },

    /// Semantic memory: status, download of the local embedding model, index rebuild.
    Memory {
        /// Memory action to perform (defaults to status).
        #[command(subcommand)]
        action: Option<super::memory_cmd::MemoryAction>,
    },

    /// Manage plugins.
    Plugins {
        /// Plugin action to perform (defaults to listing plugins).
        #[command(subcommand)]
        action: Option<PluginsAction>,
    },

    /// Import MCP servers and skills from other coding agents.
    Import {
        /// Sources to import from (claude, codex, opencode, cursor, gemini, vscode, all).
        #[arg(long = "from", value_name = "SOURCE")]
        from: Vec<String>,

        /// Import MCP servers only.
        #[arg(long)]
        mcp: bool,

        /// Import skills only.
        #[arg(long)]
        skills: bool,

        /// Apply changes (default is dry-run).
        #[arg(long)]
        apply: bool,

        /// Overwrite existing servers or skill directories on conflict.
        #[arg(long)]
        force: bool,
    },

    /// Interface languages: list them, write the template for a new translation, check a
    /// translation file against English.
    I18n {
        /// What to do (defaults to listing the languages).
        #[command(subcommand)]
        action: Option<I18nAction>,
    },

    /// Sign in to a model provider.
    Login {
        /// Provider identifier to sign in to (e.g. devin, openai).
        #[arg(long, value_name = "ID")]
        provider: Option<String>,

        /// List available providers and their status.
        #[arg(long)]
        list: bool,
    },

    /// Apply a shared setup (API keys, default model, UI prefs) from a file or an
    /// https:// URL; `pled setup create` writes one to share.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Setup {
        /// `create` writes a setup file instead of applying one.
        #[command(subcommand)]
        action: Option<SetupAction>,

        /// Setup file path or https:// URL to apply.
        #[arg(value_name = "FILE|URL", required = true)]
        source: Option<String>,

        /// Apply without asking, replacing an existing default model too.
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Measure what a model's prompt cache does (lifetime, where it resumes after a cut, hit
    /// rate, prefill speed, mid-history edits) and where long-context answers degrade. Sends
    /// real requests with your credentials and spends tokens; the result is the row of
    /// `cache_priors.toml` for the route.
    #[command(hide = true)]
    Calibrate {
        /// The route to measure, `provider/model`.
        route: String,

        /// Probe the cache lifetime with gaps of 3, 6, 16, 40 and 65 minutes (about two hours).
        #[arg(long)]
        ttl: bool,

        /// Run the long-context quality test: a needle and a three-hop chain at 25, 50, 75
        /// and 90% of the window. Spends a lot of tokens.
        #[arg(long)]
        quality: bool,

        /// Where the record, profile and summary go (default: `calibration/` in the state
        /// directory).
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,

        /// Prompt size of the cache scenarios, in tokens.
        #[arg(long, value_name = "TOKENS", default_value_t = 64_000)]
        tokens: u32,

        /// Context window the quality test fills (default: the model's, at most 1M).
        #[arg(long, value_name = "TOKENS")]
        window: Option<u32>,

        /// Quality trials per fill and task.
        #[arg(long, value_name = "N", default_value_t = 3)]
        seeds: u32,

        /// Output cap of every probe request.
        #[arg(long, value_name = "TOKENS", default_value_t = 16)]
        max_output: u32,
    },

    /// Look for a newer release and install it over this binary.
    Update {
        /// Only report the current and the newest version.
        #[arg(long)]
        check: bool,

        /// Follow this build variant (needed for a build that is not a published release).
        #[arg(long, value_enum)]
        variant: Option<UpdateVariant>,
    },

    /// Query status or request shutdown of the background daemon.
    Daemon {
        /// Daemon action to perform.
        #[command(subcommand)]
        action: DaemonAction,
    },

    /// Run as an ACP (Agent Client Protocol) agent over stdio.
    #[cfg(feature = "acp")]
    Acp,

    /// Remote control from a terminal: pair a phone with this machine, list and revoke devices.
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },

    /// Start the daemon with your user: a systemd user service on Linux, a logon task
    /// in Task Scheduler on Windows.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },

    /// Open a `pled://` link the desktop handed over (registered as the URL handler by the
    /// installers): a pairing link opens the remote window with its code.
    #[command(hide = true, name = "open-url")]
    OpenUrl {
        /// The link, e.g. `pled://pair/1/<code>`.
        url: String,
    },

    /// Relay stdio MCP JSON-RPC traffic to a daemon Unix socket.
    #[command(hide = true, name = "mcp-bridge")]
    McpBridge {
        /// Path to the MCP Unix domain socket.
        #[arg(long, value_name = "PATH")]
        socket: PathBuf,
    },

    /// Network relay and init wrapper of a sandboxed command (`network = allowlist`).
    #[command(hide = true, name = "sandbox-bridge")]
    SandboxBridge {
        /// The daemon's proxy unix socket.
        #[arg(long, value_name = "PATH")]
        socket: PathBuf,
        /// Loopback port to listen on inside the sandbox.
        #[arg(long)]
        port: u16,
        /// The command to run.
        #[arg(last = true, required = true, num_args = 1..)]
        command: Vec<String>,
    },

    /// Run one command in the embedded shell: the `bash` tool's worker on Windows.
    #[command(hide = true, name = "shell-worker")]
    ShellWorker {
        /// The command line, as for `bash -c`.
        #[arg(short = 'c', value_name = "COMMAND", allow_hyphen_values = true)]
        command: String,
    },

    /// Register this pled.exe with Windows or remove it (PATH, Start menu, `pled://`,
    /// "Installed apps"): what install.ps1 and the "Installed apps" entry run.
    #[cfg(windows)]
    #[command(hide = true, name = "windows-integration")]
    WindowsIntegration {
        #[command(subcommand)]
        action: super::win_integration::WinIntegrationAction,
    },
}

#[cfg(windows)]
#[derive(Subcommand, Debug)]
pub enum SandboxAction {
    /// Show the resolved policy and Windows isolation limits (default).
    Status,
    /// Explain the same policy, warnings and project access requests.
    Explain,
}

#[derive(Subcommand, Debug)]
pub enum SessionsAction {
    /// List recently active sessions.
    List {
        /// Maximum number of sessions to display.
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },

    /// Delete a session and its saved state by ID.
    Delete {
        /// Identifier of the session to delete.
        id: String,
    },
}

/// The published builds of `pled update --variant`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateVariant {
    V3,
    V4,
    Musl,
}

impl UpdateVariant {
    pub fn name(self) -> &'static str {
        match self {
            Self::V3 => "v3",
            Self::V4 => "v4",
            Self::Musl => "musl",
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum DaemonAction {
    /// Check if the daemon is currently running and responsive.
    Status,

    /// Request the daemon to shut down cleanly.
    Stop {
        /// Force immediate shutdown even if sessions are active.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum RemoteAction {
    /// Pair a phone: turn remote control on if needed, wait for the relay, then show a QR
    /// code and a pairing code until a device uses it.
    Pair,

    /// List the paired devices.
    Devices,

    /// Forget a paired device and end its session.
    Revoke {
        /// The device's name or id (see `pled remote devices`).
        device: String,
    },

    /// A developer's test client: pair as a device through the relay (with a pairing
    /// code), or reconnect with the identity saved by an earlier pairing (without), then
    /// list the host's sessions and print the events that follow.
    #[command(hide = true)]
    Connect {
        /// The pairing code shown by Settings > Remote or `/remote`.
        code: Option<String>,

        /// Name this device pairs under.
        #[arg(long, default_value = "pled test client")]
        name: String,

        /// Where the device identity is kept (default: the state directory).
        #[arg(long, value_name = "FILE")]
        identity: Option<PathBuf>,

        /// Seconds to keep printing events after the session list.
        #[arg(long, value_name = "SECS", default_value_t = 0)]
        listen: u64,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum McpAction {
    /// List configured MCP servers (inside a session: the servers it reaches
    /// through `pled mcp`, with their tool counts).
    List,

    /// Show the tools of an MCP server, or the parameters of one tool (inside
    /// a session; what the model reads instead of a tool schema).
    Describe {
        /// Server name.
        server: String,

        /// Tool name; omitted lists the server's tools.
        tool: Option<String>,
    },

    /// Call an MCP tool of the running session's pool (inside a session). The
    /// JSON arguments come from --json, else from stdin.
    Call {
        /// Server name.
        server: String,

        /// Tool name.
        tool: String,

        /// Arguments as a JSON object; without it they are read from stdin.
        #[arg(long, value_name = "JSON")]
        json: Option<String>,
    },

    /// Add or update an MCP server configuration.
    Add {
        /// Name of the MCP server.
        name: String,

        /// Command and arguments to run (for stdio transport).
        #[arg(long, conflicts_with = "url")]
        cmd: Option<String>,

        /// SSE / HTTP endpoint URL (for http transport).
        #[arg(long, conflicts_with = "cmd")]
        url: Option<String>,

        /// HTTP header in K=V format (repeatable, for http transport).
        #[arg(long = "header", value_name = "K=V")]
        headers: Vec<String>,

        /// Environment variable in K=V format (repeatable, for stdio transport).
        #[arg(long = "env", value_name = "K=V")]
        env: Vec<String>,

        /// Start server on first tool call instead of session start.
        #[arg(long, overrides_with = "no_lazy")]
        lazy: bool,

        /// Start server immediately at session start.
        #[arg(long = "no-lazy", overrides_with = "lazy")]
        no_lazy: bool,
    },

    /// Remove an MCP server configuration.
    Remove {
        /// Name of the MCP server to remove.
        name: String,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum PluginsAction {
    /// List loaded plugins.
    List,
}
