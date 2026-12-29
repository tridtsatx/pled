//! The slash-command registry: the built-in table, plugin commands and MCP
//! prompts the daemon reports (cached on disk), and the commands local to
//! this client — prompt templates and the session's skills (never cached:
//! both are per project and cheap to rebuild).

use std::borrow::Cow;
use std::sync::{Arc, LazyLock, RwLock};

use pled_harness_i18n::{key, t};
use pled_harness_types::{McpServerInfo, PluginInfo, SkillInfo};

use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashCommand {
    pub name: Cow<'static, str>,
    pub usage: Cow<'static, str>,
    pub help: Cow<'static, str>,
    pub arg_hint: Cow<'static, str>,
}

/// The cache file stores owned strings; `Cow<'static>` cannot derive
/// `Deserialize` for non-`'static` inputs, so a shadow struct does the
/// translation (every restored field lands as `Cow::Owned`).
#[derive(serde::Serialize, serde::Deserialize)]
struct SlashCommandSerde {
    name: String,
    usage: String,
    help: String,
    arg_hint: String,
}

impl serde::Serialize for SlashCommand {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        SlashCommandSerde {
            name: self.name.to_string(),
            usage: self.usage.to_string(),
            help: self.help.to_string(),
            arg_hint: self.arg_hint.to_string(),
        }
        .serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for SlashCommand {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let r = SlashCommandSerde::deserialize(d)?;
        Ok(SlashCommand {
            name: Cow::Owned(r.name),
            usage: Cow::Owned(r.usage),
            help: Cow::Owned(r.help),
            arg_hint: Cow::Owned(r.arg_hint),
        })
    }
}

pub const COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: Cow::Borrowed("model"),
        usage: Cow::Borrowed("/model"),
        help: Cow::Borrowed(key!("app-cmd-model-help")),
        arg_hint: Cow::Borrowed("[provider/model]"),
    },
    SlashCommand {
        name: Cow::Borrowed("effort"),
        usage: Cow::Borrowed("/effort"),
        help: Cow::Borrowed(key!("app-cmd-effort-help")),
        arg_hint: Cow::Borrowed("[low|medium|high|xhigh|max]"),
    },
    SlashCommand {
        name: Cow::Borrowed("mode"),
        usage: Cow::Borrowed("/mode"),
        help: Cow::Borrowed(key!("app-cmd-mode-help")),
        arg_hint: Cow::Borrowed("[build|auto|plan|bypass]"),
    },
    SlashCommand {
        name: Cow::Borrowed("theme"),
        usage: Cow::Borrowed("/theme"),
        help: Cow::Borrowed(key!("app-cmd-theme-help")),
        arg_hint: Cow::Borrowed("[name]"),
    },
    SlashCommand {
        name: Cow::Borrowed("menu"),
        usage: Cow::Borrowed("/menu"),
        help: Cow::Borrowed(key!("app-cmd-menu-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("config"),
        usage: Cow::Borrowed("/config"),
        help: Cow::Borrowed(key!("app-cmd-config-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("settings"),
        usage: Cow::Borrowed("/settings"),
        help: Cow::Borrowed(key!("app-cmd-settings-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("remote"),
        usage: Cow::Borrowed("/remote"),
        help: Cow::Borrowed(key!("app-cmd-remote-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("telemetry"),
        usage: Cow::Borrowed("/telemetry"),
        help: Cow::Borrowed(key!("app-cmd-telemetry-help")),
        arg_hint: Cow::Borrowed("[on|off]"),
    },
    SlashCommand {
        name: Cow::Borrowed("bug"),
        usage: Cow::Borrowed("/bug [description]"),
        help: Cow::Borrowed(key!("app-cmd-bug-help")),
        arg_hint: Cow::Borrowed("[description]"),
    },
    SlashCommand {
        name: Cow::Borrowed("feedback"),
        usage: Cow::Borrowed("/feedback [message]"),
        help: Cow::Borrowed(key!("app-cmd-feedback-help")),
        arg_hint: Cow::Borrowed("[message]"),
    },
    SlashCommand {
        name: Cow::Borrowed("instructions"),
        usage: Cow::Borrowed("/instructions"),
        help: Cow::Borrowed(key!("app-cmd-instructions-help")),
        arg_hint: Cow::Borrowed("[enable]"),
    },
    SlashCommand {
        name: Cow::Borrowed("reset-usage"),
        usage: Cow::Borrowed("/reset-usage"),
        help: Cow::Borrowed(key!("app-cmd-reset-usage-help")),
        arg_hint: Cow::Borrowed("[confirm]"),
    },
    SlashCommand {
        name: Cow::Borrowed("usage"),
        usage: Cow::Borrowed("/usage"),
        help: Cow::Borrowed(key!("app-cmd-usage-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("copy"),
        usage: Cow::Borrowed("/copy [code]"),
        help: Cow::Borrowed(key!("app-cmd-copy-help")),
        arg_hint: Cow::Borrowed("[code]"),
    },
    SlashCommand {
        name: Cow::Borrowed("sessions"),
        usage: Cow::Borrowed("/sessions"),
        help: Cow::Borrowed(key!("app-cmd-sessions-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("login"),
        usage: Cow::Borrowed("/login"),
        help: Cow::Borrowed(key!("app-cmd-login-help")),
        arg_hint: Cow::Borrowed("[provider]"),
    },
    SlashCommand {
        name: Cow::Borrowed("mcp"),
        usage: Cow::Borrowed("/mcp"),
        help: Cow::Borrowed(key!("app-cmd-mcp-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("plugins"),
        usage: Cow::Borrowed("/plugins"),
        help: Cow::Borrowed(key!("app-cmd-plugins-help")),
        arg_hint: Cow::Borrowed("[adapt|source]"),
    },
    SlashCommand {
        name: Cow::Borrowed("keys"),
        usage: Cow::Borrowed("/keys"),
        help: Cow::Borrowed(key!("app-cmd-keys-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("import"),
        usage: Cow::Borrowed("/import"),
        help: Cow::Borrowed(key!("app-cmd-import-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("compact"),
        usage: Cow::Borrowed("/compact"),
        help: Cow::Borrowed(key!("app-cmd-compact-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("clear"),
        usage: Cow::Borrowed("/clear"),
        help: Cow::Borrowed(key!("app-cmd-clear-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("new"),
        usage: Cow::Borrowed("/new"),
        help: Cow::Borrowed(key!("app-cmd-new-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("clone"),
        usage: Cow::Borrowed("/clone [name]"),
        help: Cow::Borrowed(key!("app-cmd-clone-help")),
        arg_hint: Cow::Borrowed("[name]"),
    },
    SlashCommand {
        name: Cow::Borrowed("branch"),
        usage: Cow::Borrowed("/branch [name]"),
        help: Cow::Borrowed(key!("app-cmd-branch-help")),
        arg_hint: Cow::Borrowed("[name]"),
    },
    SlashCommand {
        name: Cow::Borrowed("fork"),
        usage: Cow::Borrowed("/fork [name]"),
        help: Cow::Borrowed(key!("app-cmd-fork-help")),
        arg_hint: Cow::Borrowed("[name]"),
    },
    SlashCommand {
        name: Cow::Borrowed("export"),
        usage: Cow::Borrowed("/export [path]"),
        help: Cow::Borrowed(key!("app-cmd-export-help")),
        arg_hint: Cow::Borrowed("[path]"),
    },
    SlashCommand {
        name: Cow::Borrowed("help"),
        usage: Cow::Borrowed("/help"),
        help: Cow::Borrowed(key!("app-cmd-help-help")),
        arg_hint: Cow::Borrowed(""),
    },
    SlashCommand {
        name: Cow::Borrowed("quit"),
        usage: Cow::Borrowed("/quit"),
        help: Cow::Borrowed(key!("app-cmd-quit-help")),
        arg_hint: Cow::Borrowed(""),
    },
];

static DYNAMIC_COMMANDS: RwLock<Vec<SlashCommand>> = RwLock::new(Vec::new());

/// Keep the bounded `Reply::Skills` independently of the disk-cached commands.
static SESSION_SKILLS: LazyLock<RwLock<Arc<[SkillInfo]>>> = LazyLock::new(Default::default);

impl SlashCommand {
    /// The session list before slash-command name filtering and precedence.
    pub fn session_skills() -> Arc<[SkillInfo]> {
        SESSION_SKILLS
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

fn skill_command_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(char::is_whitespace)
}

/// Every command once, by precedence: built-in, plugin and MCP, prompt
/// template, skill — the order `execute` resolves a name in, so a name the
/// list shows runs what it says.
pub fn all_commands() -> Vec<SlashCommand> {
    let mut list: Vec<SlashCommand> = COMMANDS
        .iter()
        .map(|cmd| SlashCommand {
            name: cmd.name.clone(),
            usage: cmd.usage.clone(),
            help: Cow::Owned(pled_harness_i18n::tr(&cmd.help)),
            arg_hint: cmd.arg_hint.clone(),
        })
        .collect();
    let mut push = |cmd: &SlashCommand| {
        if !list.iter().any(|c| c.name == cmd.name) {
            list.push(cmd.clone());
        }
    };
    if let Ok(guard) = DYNAMIC_COMMANDS.read() {
        guard.iter().for_each(&mut push);
    }
    super::templates::commands().iter().for_each(&mut push);
    for s in SlashCommand::session_skills().iter() {
        if !skill_command_name(&s.name) || list.iter().any(|cmd| cmd.name == s.name) {
            continue;
        }
        list.push(SlashCommand {
            name: Cow::Owned(s.name.clone()),
            usage: Cow::Owned(format!("/{}", s.name)),
            help: Cow::Owned(if s.description.is_empty() {
                t!("app-cmd-skill-default", name = &s.name)
            } else {
                t!("app-cmd-skill-desc", description = &s.description)
            }),
            arg_hint: Cow::Borrowed("[task]"),
        });
    }
    list
}

/// Only a session skill list (including an empty one) replaces the previous list.
pub fn register_skills(skills: &[SkillInfo]) {
    *SESSION_SKILLS.write().unwrap_or_else(|p| p.into_inner()) = skills.into();
}

/// Whether `name` is a session skill that can be typed as a single command.
pub fn is_skill(name: &str) -> bool {
    skill_command_name(name)
        && SlashCommand::session_skills()
            .iter()
            .any(|s| s.name == name)
}

/// Commands whose name starts with `prefix` (for the popup).
pub fn matching(prefix: &str) -> Vec<SlashCommand> {
    all_commands()
        .into_iter()
        .filter(|c| c.name.starts_with(prefix))
        .collect()
}

/// Find a command by exact name.
pub fn find_command(name: &str) -> Option<SlashCommand> {
    all_commands().into_iter().find(|c| c.name == name)
}

/// Register an MCP prompt slash command `/mcp:<server>:<prompt>`.
pub fn register_mcp_prompt(server: &str, prompt: &str) {
    let name = format!("mcp:{server}:{prompt}");
    let usage = format!("/mcp:{server}:{prompt}");
    let help = t!("app-cmd-mcp-prompt", prompt = prompt, server = server);
    let cmd = SlashCommand {
        name: Cow::Owned(name),
        usage: Cow::Owned(usage),
        help: Cow::Owned(help),
        arg_hint: Cow::Borrowed("[key=value ...]"),
    };
    if let Ok(mut guard) = DYNAMIC_COMMANDS.write() {
        if let Some(pos) = guard.iter().position(|c| c.name == cmd.name) {
            guard[pos] = cmd;
        } else {
            guard.push(cmd);
        }
    }
}

/// Register all MCP prompts from a list of MCP server info structs.
pub fn register_mcp_servers(servers: &[McpServerInfo]) {
    for s in servers {
        for prompt in &s.prompt_names {
            register_mcp_prompt(&s.name, prompt);
        }
    }
}

/// Register a plugin slash command `/<name>`.
pub fn register_plugin_command(name: &str) {
    let usage = format!("/{name}");
    let help = t!("app-cmd-plugin", name = name);
    let cmd = SlashCommand {
        name: Cow::Owned(name.to_string()),
        usage: Cow::Owned(usage),
        help: Cow::Owned(help),
        arg_hint: Cow::Borrowed("[args]"),
    };
    if let Ok(mut guard) = DYNAMIC_COMMANDS.write() {
        if let Some(pos) = guard.iter().position(|c| c.name == cmd.name) {
            guard[pos] = cmd;
        } else {
            guard.push(cmd);
        }
    }
}

/// Register all commands from a list of plugins.
pub fn register_plugins(plugins: &[PluginInfo]) {
    for p in plugins {
        for cmd in &p.commands {
            register_plugin_command(cmd);
        }
    }
}

fn clear_cached_commands() {
    if let Ok(mut guard) = DYNAMIC_COMMANDS.write() {
        guard.clear();
    }
}

/// Clear dynamic commands and skills (primarily for tests).
pub fn clear_dynamic_commands() {
    clear_cached_commands();
    register_skills(&[]);
}

/// The current dynamic registry — written to the `commands` cache file so the
/// next run completes `/x` before the daemon answers (§8.2).
pub fn dynamic_commands() -> Vec<SlashCommand> {
    DYNAMIC_COMMANDS
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Load the registry from the disk snapshot, wholesale — the file is the
/// registry, not a merge source.
pub fn restore_dynamic_commands(cmds: Vec<SlashCommand>) {
    if let Ok(mut guard) = DYNAMIC_COMMANDS.write() {
        *guard = cmds;
    }
}

/// Rebuild the registry from fresh lists. Replacing (not merging) is what
/// makes a removed plugin's commands disappear (§8.2: fresh data replaces
/// cached state wholesale).
pub fn rebuild_dynamic_commands(plugins: &[PluginInfo], servers: &[McpServerInfo]) {
    clear_cached_commands();
    register_plugins(plugins);
    register_mcp_servers(servers);
}

/// Check if a command name is a registered plugin command.
pub fn is_plugin_command<T: TranscriptRender, D>(state: &ClientState<T, D>, name: &str) -> bool {
    is_plugin_command_in(&state.plugins, name)
}

/// Check if a command name is registered in `plugins` or the dynamic command table.
pub fn is_plugin_command_in(plugins: &[PluginInfo], name: &str) -> bool {
    plugins.iter().any(|p| p.commands.iter().any(|c| c == name))
        || DYNAMIC_COMMANDS
            .read()
            .map(|g| {
                g.iter()
                    .any(|c| c.name == name && !c.name.starts_with("mcp:"))
            })
            .unwrap_or(false)
}
