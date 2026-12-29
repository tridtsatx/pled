//! Slash commands typed in the prompt.
//!
//! Commands that mutate shared client state or send daemon requests execute
//! directly here; commands that open a picker or menu or change the theme
//! return [`CommandEffect::Ui`] for the GUI to handle.

use std::collections::BTreeMap;

use pled_harness_i18n::t;
use pled_harness_types::Request;
use pled_harness_types::model::Effort;
use pled_harness_types::state::{Mode, ToastLevel};

use crate::action::Action;
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

pub mod copy;
pub mod export;
pub mod instructions;
mod model;
mod registry;
pub mod reset_usage;
pub mod telemetry;
pub mod templates;

pub use registry::{
    COMMANDS, SlashCommand, all_commands, clear_dynamic_commands, dynamic_commands, find_command,
    is_plugin_command, is_plugin_command_in, is_skill, matching, rebuild_dynamic_commands,
    register_mcp_prompt, register_mcp_servers, register_plugin_command, register_plugins,
    register_skills, restore_dynamic_commands,
};

/// Which menu or submenu a slash command asks the frontend to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    Root,
    Sessions,
    Mcp,
    Plugins { discover: bool },
    Keys,
    Import,
    Help,
}

/// Frontend-owned UI action requested by a slash command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiCommand {
    /// Open the provider sign-in / login flow (`/login` with no argument).
    LoginPicker,
    /// Open the model picker, optionally pre-filled with a search `query`.
    ModelPicker {
        query: Option<String>,
    },
    /// Open the reasoning-effort picker, pre-selected at `current_index`.
    EffortPicker {
        current_index: usize,
    },
    /// Open the permission-mode picker, pre-selected at `current_index`.
    ModePicker {
        current_index: usize,
    },
    /// Open the theme picker (`/theme` with no argument).
    ThemePicker,
    /// Apply a named theme (`/theme <name>`).
    SetTheme(String),
    /// Open a menu/submenu (`/menu`, `/sessions`, `/mcp`, `/plugins`, `/keys`, `/import`, `/help`).
    OpenMenu(MenuTarget),
    /// Open the settings screen (`/config`, `/settings`).
    OpenSettings,
    /// Open the remote-control pairing page (`/remote`).
    OpenRemote,
    /// Open the usage, quotas, and spend overview (`/usage`).
    OpenUsage,
    /// Copy `text` to the system clipboard and confirm it (`/copy`, `/copy code`).
    CopyText {
        text: String,
        code_only: bool,
    },
    /// Open the anonymous bug-report dialog (`/bug [description]`).
    OpenBugReport {
        initial_text: Option<String>,
    },
    /// Open the anonymous feedback dialog (`/feedback [message]`).
    OpenFeedback {
        initial_text: Option<String>,
    },
    /// `/instructions enable`: add `files` to `[context] instruction_files` and, with
    /// `foreign`, turn on `discover_foreign_instructions`; see
    /// [`instructions::enable_writes`].
    EnableInstructions {
        files: Vec<String>,
        foreign: bool,
    },
    /// `/new` left the active session on [`ClientState`]; the frontend should reset
    /// its own per-session UI state.
    SessionLeft,
    Quit,
}

/// Result of executing a slash command via [`execute`].
#[derive(Clone, Debug, PartialEq)]
pub enum CommandEffect {
    Action(Action),
    Ui(UiCommand),
}

/// Execute a submitted `/command args` line against [`ClientState`].
pub fn execute<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    line: &str,
) -> Vec<CommandEffect> {
    let trimmed = line.trim();
    let without_slash = trimmed.strip_prefix('/').unwrap_or(trimmed);
    // Templates and skills take the rest verbatim (newlines included); the
    // built-ins take it with whitespace collapsed.
    let (cmd, raw_arg) = without_slash
        .split_once(char::is_whitespace)
        .map_or((without_slash, ""), |(cmd, rest)| (cmd, rest.trim()));
    let arg = raw_arg.split_whitespace().collect::<Vec<_>>().join(" ");

    match cmd {
        "login" => {
            if arg.is_empty() {
                vec![CommandEffect::Ui(UiCommand::LoginPicker)]
            } else {
                vec![CommandEffect::Action(Action::Send(Request::Login {
                    provider: arg,
                }))]
            }
        }
        "model" => model::run(state, &arg),
        "effort" => {
            // A model whose catalog entry lists no effort levels has no
            // reasoning effort control at all.
            if state
                .supported_efforts()
                .is_some_and(|levels| levels.is_empty())
            {
                state.push_notice_with_level(ToastLevel::Info, t!("app-cmd-effort-no-control"));
                vec![]
            } else if arg.is_empty() {
                let current_index = Effort::ALL
                    .iter()
                    .position(|e| *e == state.effort())
                    .unwrap_or(1);
                vec![CommandEffect::Ui(UiCommand::EffortPicker { current_index })]
            } else if let Some(auto_mode) = pled_harness_types::AutoEffortMode::parse(&arg) {
                if auto_mode.is_enabled() && !state.supports_effort_updates() {
                    state.push_notice_with_level(
                        ToastLevel::Warn,
                        t!("shell-effort-auto-unsupported"),
                    );
                    vec![]
                } else {
                    vec![CommandEffect::Action(Action::Send(
                        Request::SetAutoEffort { mode: auto_mode },
                    ))]
                }
            } else if let Some(eff) = Effort::parse(&arg) {
                if !state.effort_supported(eff) {
                    state.push_notice_with_level(
                        ToastLevel::Warn,
                        t!("app-cmd-effort-unsupported", effort = eff.to_string()),
                    );
                    vec![]
                } else {
                    vec![CommandEffect::Action(Action::Send(Request::SetEffort {
                        effort: eff,
                    }))]
                }
            } else {
                state.push_notice_with_level(
                    ToastLevel::Warn,
                    t!(
                        "app-cmd-effort-invalid",
                        arg = &arg,
                        valid = Effort::ALL.map(|e| e.to_string()).join(", ")
                    ),
                );
                vec![]
            }
        }
        "mode" => {
            if arg.is_empty() {
                let current_index = Mode::CYCLE
                    .iter()
                    .position(|m| *m == state.mode())
                    .unwrap_or(0);
                vec![CommandEffect::Ui(UiCommand::ModePicker { current_index })]
            } else if let Some(m) = Mode::parse(&arg) {
                vec![CommandEffect::Action(Action::Send(Request::SetMode {
                    mode: m,
                }))]
            } else {
                state.push_notice_with_level(
                    ToastLevel::Warn,
                    t!("app-cmd-mode-invalid", arg = &arg),
                );
                vec![]
            }
        }
        "theme" => {
            if arg.is_empty() {
                vec![CommandEffect::Ui(UiCommand::ThemePicker)]
            } else {
                vec![CommandEffect::Ui(UiCommand::SetTheme(arg))]
            }
        }
        "menu" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Root))],
        "config" | "settings" => vec![CommandEffect::Ui(UiCommand::OpenSettings)],
        "remote" => vec![CommandEffect::Ui(UiCommand::OpenRemote)],
        "telemetry" => telemetry::run(state, &arg),
        "bug" => vec![CommandEffect::Ui(UiCommand::OpenBugReport {
            initial_text: (!raw_arg.is_empty()).then(|| raw_arg.to_owned()),
        })],
        "feedback" => vec![CommandEffect::Ui(UiCommand::OpenFeedback {
            initial_text: (!raw_arg.is_empty()).then(|| raw_arg.to_owned()),
        })],
        "instructions" => instructions::run(state, &arg),
        "reset-usage" => reset_usage::run(state, &arg),
        "usage" => vec![CommandEffect::Ui(UiCommand::OpenUsage)],
        "copy" => copy::run(state, &arg),
        "sessions" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Sessions))],
        "mcp" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Mcp))],
        "plugins" => {
            // `/plugins adapt [path]` loads the bundled `adapt-plugin` skill;
            // `/plugins <source>` points the Discover tab at a marketplace and
            // remembers it; `/plugins` alone uses the configured one.
            let (sub, rest) = raw_arg
                .split_once(char::is_whitespace)
                .map_or((raw_arg, ""), |(s, r)| (s, r.trim()));
            if sub == "adapt" {
                return send_text(skill_prompt("adapt-plugin", rest));
            }
            let source = arg.trim();
            let discover = !source.is_empty();
            if discover {
                state.config.plugins.marketplace = source.to_string();
                state.save_pref_marketplace(source);
            }
            vec![CommandEffect::Ui(UiCommand::OpenMenu(
                MenuTarget::Plugins { discover },
            ))]
        }
        "keys" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Keys))],
        "import" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Import))],
        "compact" => vec![CommandEffect::Action(Action::Send(Request::Compact))],
        // The view resets on `Event::ContextCleared`, not here: a refused
        // clear must leave the transcript as it was, next to the error.
        "clear" => vec![CommandEffect::Action(Action::Send(Request::ClearContext))],
        "new" => new_session(state),
        "clone" => clone_or_branch_session(state, &arg, false),
        "branch" | "fork" => clone_or_branch_session(state, &arg, true),
        "export" => export::run(state, &arg)
            .into_iter()
            .map(CommandEffect::Action)
            .collect(),
        "help" => vec![CommandEffect::Ui(UiCommand::OpenMenu(MenuTarget::Help))],
        "quit" => vec![CommandEffect::Ui(UiCommand::Quit)],
        other if other.starts_with("mcp:") => {
            let parts: Vec<&str> = other.splitn(3, ':').collect();
            if parts.len() == 3 {
                let server = parts[1].to_string();
                let prompt = parts[2].to_string();
                let mut args = BTreeMap::new();
                for token in arg.split_whitespace() {
                    if let Some((k, v)) = token.split_once('=') {
                        args.insert(k.to_string(), v.to_string());
                    }
                }
                vec![CommandEffect::Action(Action::Send(Request::GetMcpPrompt {
                    server,
                    name: prompt,
                    args,
                }))]
            } else {
                state.push_notice_with_level(
                    ToastLevel::Warn,
                    t!("app-cmd-mcp-invalid-format", cmd = other),
                );
                vec![]
            }
        }
        other if is_plugin_command(state, other) => {
            vec![CommandEffect::Action(Action::Send(
                Request::RunPluginCommand {
                    name: other.to_string(),
                    args: arg,
                },
            ))]
        }
        other => run_local(state, other, raw_arg, trimmed),
    }
}

/// A template, then a skill, then the not-a-command fallback.
fn run_local<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    name: &str,
    args: &str,
    line: &str,
) -> Vec<CommandEffect> {
    match templates::expand(&state.paths, &state.cwd(), name, args) {
        Some(Ok(text)) => return send_text(text),
        Some(Err(why)) => {
            state.push_notice_with_level(ToastLevel::Error, why);
            return vec![];
        }
        None => {}
    }
    if registry::is_skill(name) {
        return send_text(skill_prompt(name, args));
    }
    if !is_command_name(name) {
        return send_text(line.to_string());
    }
    state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-unknown", name = name));
    vec![]
}

/// Whether `name` could be a command someone mistyped, rather than a path
/// (`/tmp/x`) or prose (`/ hello`, `/?`).
fn is_command_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))
}

/// `/<skill> args`: a message that has the model load the skill first.
fn skill_prompt(name: &str, args: &str) -> String {
    let lead = format!("Use the skill tool to load the \"{name}\" skill, then follow it.");
    if args.is_empty() {
        lead
    } else {
        format!("{lead}\n\n{args}")
    }
}

fn send_text(text: String) -> Vec<CommandEffect> {
    vec![CommandEffect::Action(Action::Send(Request::UserMessage {
        text,
        images: Vec::new(),
        message_id: None,
        attachments: Vec::new(),
        files: Vec::new(),
    }))]
}

/// `/new` — a fresh session on the current route, effort, mode and Fusion pair, attached
/// in place of this one. The old session is detached, not closed: a turn
/// running there keeps running, and `/sessions` resumes it.
fn new_session<T: TranscriptRender, D>(state: &mut ClientState<T, D>) -> Vec<CommandEffect> {
    let dir = {
        let candidate = state.default_new_session_cwd();
        if candidate.is_dir() {
            candidate
        } else {
            state.cwd()
        }
    };
    state.cwd = dir.clone();
    let attach = state.new_session_attach(dir, None);
    // Before leaving: the pair lives in the session's meta.
    let fusion = state.new_session_fusion(None);
    log::debug!("new session from /new");
    state.leave_session();
    state.begin_attach(attach.clone());
    let mut effects = vec![
        CommandEffect::Ui(UiCommand::SessionLeft),
        CommandEffect::Action(Action::SwitchSession { attach }),
    ];
    // Queued behind the attach, so the new session starts in the same Fusion pair.
    effects.extend(fusion.map(CommandEffect::Action));
    effects
}

/// `/clone [name]` copies the full active session (including compaction and plan);
/// `/branch [name]` and `/fork [name]` branch from the latest persisted message.
fn clone_or_branch_session<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    arg: &str,
    from_latest: bool,
) -> Vec<CommandEffect> {
    let Some(session) = state.meta.as_ref().map(|meta| meta.id.clone()) else {
        let notice = if from_latest {
            t!("app-cmd-branch-no-session")
        } else {
            t!("app-cmd-clone-no-session")
        };
        state.push_notice_with_level(ToastLevel::Warn, notice);
        return vec![];
    };
    let name = (!arg.is_empty()).then(|| arg.to_owned());
    let upto_item_seq = if from_latest {
        crate::state::latest_persisted_item_seq(&state.transcript.cells)
    } else {
        None
    };
    vec![CommandEffect::Action(Action::Send(Request::CloneSession {
        session,
        upto_item_seq,
        exclusive: false,
        name,
    }))]
}

#[cfg(test)]
#[path = "clone_tests.rs"]
mod clone_tests;

#[cfg(test)]
#[path = "reports_tests.rs"]
mod reports_tests;

#[cfg(test)]
#[path = "v38_tests.rs"]
mod v38_tests;
