//! The clap types: the top-level flags, the subcommands and their actions.

use std::path::PathBuf;

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{Parser, Subcommand, ValueHint};

use super::{DocAction, I18nAction, ServiceAction, SetupAction, ShellArg};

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
    #[arg(value_hint = ValueHint::Other)]
    pub prompt: Option<String>,

    /// Resume an existing session by ID.
    #[arg(short = 's', long = "session", alias = "resume", value_name = "ID", value_hint = ValueHint::Other)]
    pub session: Option<String>,

    /// Continue the most recent session whose directory is exactly this one
    /// (a new session if there is none).
    #[arg(short = 'c', long = "continue", conflicts_with = "session")]
    pub continue_latest: bool,

    /// Model override in provider/model format (e.g. bubna/gemini-3.8-flash).
    #[arg(long, value_name = "MODEL", value_hint = ValueHint::Other)]
    pub model: Option<String>,

    /// Reasoning effort override (low, medium, high, xhigh, max).
    #[arg(long, value_name = "EFFORT", value_hint = ValueHint::Other)]
    pub effort: Option<String>,

    /// Permission mode override (build, auto, plan, bypass).
    #[arg(long, value_name = "MODE", value_hint = ValueHint::Other)]
    pub mode: Option<String>,

    /// Working directory for the session.
    #[arg(short = 'C', long, value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub dir: Option<PathBuf>,

    /// Path to the daemon Unix domain socket.
    #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
    pub socket: Option<PathBuf>,

    /// Open the desktop app on another machine's sessions through the relay.
    /// Use the host paired as NAME (or the only paired one); a new host asks for
    /// the code printed by `pled remote pair` there. Starts no local daemon.
    #[arg(
        long,
        value_name = "NAME",
        value_hint = ValueHint::Other,
        num_args = 0..=1,
        conflicts_with_all = ["continue_latest", "model", "effort", "mode", "dir", "socket"]
    )]
    pub remote: Option<Option<String>>,

    /// Subcommand to execute instead of launching the desktop GUI.
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Start the background daemon server to manage sessions and agents.
    Serve {
        /// Detach and run as a background daemon process.
        #[arg(long)]
        detach: bool,

        /// Path to listen on for client connections.
        #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
        socket: Option<PathBuf>,

        /// Loopback TCP address (`ip:port`, port `0` allowed) for local pairing/control.
        #[arg(long = "local-listen", env = "PLED_LOCAL_LISTEN", value_name = "ADDR")]
        local_listen: Option<String>,

        /// Force using the embedded shell worker (`rush-p` + coreutils) on Android.
        #[arg(long = "embedded-shell", env = "PLED_EMBEDDED_SHELL")]
        embedded_shell: bool,
    },

    /// Execute one prompt without opening the desktop app.
    Run {
        /// Prompt to execute; `-` or omitted reads it from stdin until EOF.
        #[arg(value_hint = ValueHint::Other)]
        prompt: Option<String>,

        /// Run the prompt in an existing session by ID.
        #[arg(short = 's', long = "session", value_name = "ID", value_hint = ValueHint::Other)]
        session: Option<String>,

        /// Run the prompt in the most recent session whose directory is exactly this one.
        #[arg(short = 'c', long = "continue", conflicts_with = "session")]
        continue_latest: bool,

        /// Output stream events as newline-delimited JSON.
        #[arg(long)]
        json: bool,

        /// Model override in provider/model format.
        #[arg(long, value_name = "MODEL", value_hint = ValueHint::Other)]
        model: Option<String>,

        /// Reasoning effort override (low, medium, high, xhigh, max).
        #[arg(long, value_name = "EFFORT", value_hint = ValueHint::Other)]
        effort: Option<String>,

        /// Permission mode override (build, auto, plan, bypass).
        #[arg(long, value_name = "MODE", value_hint = ValueHint::Other)]
        mode: Option<String>,

        /// Working directory for execution.
        #[arg(short = 'C', long, value_name = "DIR", value_hint = ValueHint::DirPath)]
        dir: Option<PathBuf>,

        /// Maximum number of turns allowed for a new session.
        #[arg(long = "max-turns", value_name = "N")]
        max_turns: Option<u32>,

        /// Maximum budget in USD allowed for a new session.
        #[arg(long = "max-budget-usd", value_name = "USD")]
        max_budget_usd: Option<f64>,

        /// Overall wall-clock timeout in seconds.
        #[arg(long, value_name = "SECS")]
        timeout: Option<u64>,

        /// Attach a file or folder path to the prompt (repeatable).
        #[arg(long = "attach", value_name = "PATH", value_hint = ValueHint::AnyPath)]
        attach: Vec<PathBuf>,

        /// Validate the final assistant JSON output against a Draft-7 schema file or inline JSON.
        #[arg(long = "output-schema", value_name = "PATH_OR_JSON", value_hint = ValueHint::FilePath)]
        output_schema: Option<String>,

        /// Prompt profile override for a new session (full, standard, compact, minimal, freehand).
        #[arg(long, value_name = "VARIANT", value_hint = ValueHint::Other)]
        profile: Option<String>,

        /// Use the minimal `freehand` prompt profile for a new session.
        #[arg(long, conflicts_with = "profile")]
        freehand: bool,
    },

    /// Generate one or more images from a text prompt.
    Image {
        /// Text prompt describing the image.
        #[arg(value_hint = ValueHint::Other)]
        prompt: String,

        /// Model override in provider/model format.
        #[arg(long, value_name = "MODEL", value_hint = ValueHint::Other)]
        model: Option<String>,

        /// Output image dimensions (e.g. 1024x1024).
        #[arg(long, value_name = "SIZE", value_hint = ValueHint::Other)]
        size: Option<String>,

        /// Output aspect ratio (e.g. 16:9).
        #[arg(long = "aspect-ratio", value_name = "RATIO", value_hint = ValueHint::Other)]
        aspect_ratio: Option<String>,

        /// Number of images to generate.
        #[arg(long, value_name = "N")]
        count: Option<u8>,

        /// Reference image path or URL (repeatable).
        #[arg(long = "ref", value_name = "PATH_OR_URL", value_hint = ValueHint::Other)]
        reference_images: Vec<String>,

        /// Destination file path or directory.
        #[arg(long = "out", value_name = "PATH", value_hint = ValueHint::AnyPath)]
        output_path: Option<String>,

        /// Emit the result as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Generate a video from a text prompt.
    Video {
        /// Text prompt describing the video.
        #[arg(value_hint = ValueHint::Other)]
        prompt: String,

        /// Model override in provider/model format.
        #[arg(long, value_name = "MODEL", value_hint = ValueHint::Other)]
        model: Option<String>,

        /// Output video dimensions (e.g. 1280x720).
        #[arg(long, value_name = "SIZE", value_hint = ValueHint::Other)]
        size: Option<String>,

        /// Output aspect ratio (e.g. 16:9).
        #[arg(long = "aspect-ratio", value_name = "RATIO", value_hint = ValueHint::Other)]
        aspect_ratio: Option<String>,

        /// Video duration in seconds.
        #[arg(long = "duration", value_name = "SECS")]
        duration_secs: Option<u32>,

        /// Reference image path or URL (repeatable).
        #[arg(long = "ref", value_name = "PATH_OR_URL", value_hint = ValueHint::Other)]
        reference_images: Vec<String>,

        /// Destination file path or directory.
        #[arg(long = "out", value_name = "PATH", value_hint = ValueHint::AnyPath)]
        output_path: Option<String>,

        /// Emit the result as JSON.
        #[arg(long)]
        json: bool,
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

    /// Build, validate, or read PDF and Office documents (`.pdf`, `.docx`, `.pptx`, `.xlsx`, `.xlsm`, `.xls`, `.ods`, `.csv`).
    Doc {
        /// Action to perform (`build`, `check`, or `read`).
        #[command(subcommand)]
        action: DocAction,
    },

    /// Sign in to a model provider.
    Login {
        /// Provider identifier to sign in to (e.g. devin, openai).
        #[arg(long, value_name = "ID", value_hint = ValueHint::Other)]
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
        #[arg(value_name = "FILE|URL", value_hint = ValueHint::FilePath, required = true)]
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
        #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath)]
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

        /// Release channel to check/install (`stable` or `nightly`).
        #[arg(long, value_enum)]
        channel: Option<UpdateChannelArg>,
    },

    /// Query status or request shutdown of the background daemon.
    Daemon {
        /// Daemon action to perform.
        #[command(subcommand)]
        action: DaemonAction,
    },

    /// Run as an ACP (Agent Client Protocol) agent over stdio.
    Acp,

    /// Remote control from a terminal: pair a phone with this machine, list and revoke devices.
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },

    /// Send an anonymous, privacy-checked bug report (or preview the exact payload with `--dry-run`).
    Bugreport {
        /// Short summary of the bug.
        #[arg(short = 't', long, value_name = "TEXT", value_hint = ValueHint::Other)]
        title: Option<String>,

        /// Bug description; `-` or omitted reads piped stdin until EOF.
        #[arg(short = 'd', long, value_name = "TEXT", value_hint = ValueHint::Other)]
        description: Option<String>,

        /// Bug category.
        #[arg(long, value_enum, default_value_t = BugCategoryArg::General)]
        category: BugCategoryArg,

        /// Omit system metadata, tool buckets, crashes, and scrubbed logs.
        #[arg(long)]
        no_diagnostics: bool,

        /// Build and privacy-check the payload without sending it.
        #[arg(long)]
        dry_run: bool,

        /// Output the result or preview as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Send anonymous feature or improvement feedback (or preview with `--dry-run`).
    Feedback {
        /// Feedback message; `-` or omitted reads piped stdin until EOF.
        #[arg(value_hint = ValueHint::Other)]
        message: Option<String>,

        /// Feedback category.
        #[arg(long, value_enum, default_value_t = FeedbackCategoryArg::Improvement)]
        category: FeedbackCategoryArg,

        /// Build and privacy-check the payload without sending it.
        #[arg(long)]
        dry_run: bool,

        /// Output the result or preview as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Start the daemon with your user: a systemd user service on Linux, a logon task
    /// in Task Scheduler on Windows.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },

    /// Generate shell completion scripts (`sh`, `bash`, `zsh`, `fish`, `powershell`, `elvish`).
    Completions {
        /// Target shell (`sh`, `bash`, `zsh`, `fish`, `powershell`, `elvish`).
        #[arg(value_enum)]
        shell: ShellArg,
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
        #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
        socket: PathBuf,
    },

    /// Run one command in the embedded shell: the `bash` tool's worker on Windows and Android.
    #[command(hide = true, name = "shell-worker")]
    ShellWorker {
        /// The command line, as for `bash -c`.
        #[arg(short = 'c', value_name = "COMMAND", allow_hyphen_values = true)]
        command: String,
    },

    /// Sandboxed PDF and Office reader invoked by the `read` tool over stdin/stdout.
    #[command(hide = true, name = "doc-worker")]
    DocWorker,

    /// Register this pled.exe with Windows or remove it (PATH, Start menu, `pled://`,
    /// "Installed apps"): what install.ps1 and the "Installed apps" entry run.
    #[cfg(windows)]
    #[command(hide = true, name = "windows-integration")]
    WindowsIntegration {
        #[command(subcommand)]
        action: super::win_integration::WinIntegrationAction,
    },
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
        #[arg(value_hint = ValueHint::Other)]
        id: String,
    },
}

/// Bug report categories exposed on `pled bugreport --category`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BugCategoryArg {
    General,
    Crash,
    Ui,
    Tools,
    Provider,
    Remote,
    Performance,
    Other,
}

impl From<BugCategoryArg> for pled_harness_types::BugCategory {
    fn from(value: BugCategoryArg) -> Self {
        match value {
            BugCategoryArg::General => Self::General,
            BugCategoryArg::Crash => Self::Crash,
            BugCategoryArg::Ui => Self::Ui,
            BugCategoryArg::Tools => Self::Tools,
            BugCategoryArg::Provider => Self::Provider,
            BugCategoryArg::Remote => Self::Remote,
            BugCategoryArg::Performance => Self::Performance,
            BugCategoryArg::Other => Self::Other,
        }
    }
}

/// Feedback categories exposed on `pled feedback --category`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackCategoryArg {
    Feature,
    Improvement,
    Ux,
    Performance,
    Other,
}

impl From<FeedbackCategoryArg> for pled_harness_types::FeedbackCategory {
    fn from(value: FeedbackCategoryArg) -> Self {
        match value {
            FeedbackCategoryArg::Feature => Self::Feature,
            FeedbackCategoryArg::Improvement => Self::Improvement,
            FeedbackCategoryArg::Ux => Self::Ux,
            FeedbackCategoryArg::Performance => Self::Performance,
            FeedbackCategoryArg::Other => Self::Other,
        }
    }
}

/// The published builds of `pled update --variant`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateVariant {
    V3,
    V4,
    Musl,
}

/// Release channels accepted by `pled update --channel`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannelArg {
    Stable,
    Nightly,
}

impl UpdateChannelArg {
    pub fn into_channel(self) -> pled_harness_types::UpdateChannel {
        match self {
            Self::Stable => pled_harness_types::UpdateChannel::Stable,
            Self::Nightly => pled_harness_types::UpdateChannel::Nightly,
        }
    }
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
    /// Pair a phone: turn remote control on if needed, wait for the relay (or open a local
    /// loopback offer with `--local`), then show a QR code and pairing code until used.
    Pair {
        /// Open a local loopback pairing offer instead of using the external relay.
        #[arg(long)]
        local: bool,

        /// Emit the local pairing offer as JSON and exit immediately.
        #[arg(long, requires = "local")]
        json: bool,
    },

    /// List the paired devices.
    Devices,

    /// Forget a paired device and end its session.
    Revoke {
        /// The device's name or id (see `pled remote devices`).
        #[arg(value_hint = ValueHint::Other)]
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
        #[arg(long, value_name = "FILE", value_hint = ValueHint::FilePath)]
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
        #[arg(value_hint = ValueHint::Other)]
        server: String,

        /// Tool name; omitted lists the server's tools.
        #[arg(value_hint = ValueHint::Other)]
        tool: Option<String>,
    },

    /// Call an MCP tool of the running session's pool (inside a session). The
    /// JSON arguments come from --json, else from stdin.
    Call {
        /// Server name.
        #[arg(value_hint = ValueHint::Other)]
        server: String,

        /// Tool name.
        #[arg(value_hint = ValueHint::Other)]
        tool: String,

        /// Arguments as a JSON object; without it they are read from stdin.
        #[arg(long, value_name = "JSON", value_hint = ValueHint::Other)]
        json: Option<String>,
    },

    /// Add or update an MCP server configuration.
    Add {
        /// Name of the MCP server.
        #[arg(value_hint = ValueHint::Other)]
        name: String,

        /// Command and arguments to run (for stdio transport).
        #[arg(long, conflicts_with = "url")]
        cmd: Option<String>,

        /// SSE / HTTP endpoint URL (for http transport).
        #[arg(long, value_hint = ValueHint::Url, conflicts_with = "cmd")]
        url: Option<String>,

        /// HTTP header in K=V format (repeatable, for http transport).
        #[arg(long = "header", value_name = "K=V", value_hint = ValueHint::Other)]
        headers: Vec<String>,

        /// Environment variable in K=V format (repeatable, for stdio transport).
        #[arg(long = "env", value_name = "K=V", value_hint = ValueHint::Other)]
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
        #[arg(value_hint = ValueHint::Other)]
        name: String,
    },

    /// Start interactive OAuth login for an HTTP MCP server.
    Auth {
        /// Name of the MCP server to authenticate.
        #[arg(value_hint = ValueHint::Other)]
        server: String,
    },

    /// Clear stored OAuth tokens for an MCP server.
    Logout {
        /// Name of the MCP server to sign out of.
        #[arg(value_hint = ValueHint::Other)]
        server: String,
    },
}

#[derive(Subcommand, Debug, PartialEq)]
pub enum PluginsAction {
    /// List loaded plugins.
    List,

    /// Statically validate a plugin directory without executing Lua code.
    Check {
        /// Plugin directory to validate (defaults to the current directory).
        #[arg(value_name = "DIR", value_hint = ValueHint::DirPath)]
        dir: Option<PathBuf>,
    },
}
