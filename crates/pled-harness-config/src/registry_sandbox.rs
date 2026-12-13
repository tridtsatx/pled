//! `[sandbox]` rows of the settings registry.
//!
//! The four lists are stored in `config.toml` as TOML arrays and edited in
//! Settings as comma-separated text (like `provider.allowed_models`), so a path
//! with a comma in it cannot be entered there. The per-project
//! `.pled/sandbox.toml` and its consent are not settings; see `pled-harness-sandbox`.

use pled_harness_types::config::allowlist::parse_csv;
use pled_harness_types::config::sandbox_config::{
    DomainError, MAX_LIST_ENTRIES, validate_domain, validate_path_entry,
};
use pled_harness_types::{Config, SandboxMode, SandboxNetwork, SandboxPreset};

use super::{
    ApplyMode, Clients, ConfigValidationError, SettingEntry, SettingKind, ValidationError,
};

pub(super) const NETWORK_ALLOW: &str = "sandbox.network_allow";

/// Every sandbox row, in registry order.
pub(super) const ENTRIES: [SettingEntry; 15] = [
    SettingEntry {
        dotted_key: "sandbox.mode",
        label: "Sandbox Mode",
        description: "How far commands and file tools can reach: off, default (writes only to the project and caches, secrets unreadable) or strict (only the project and system files visible, home hidden)\nApplies to commands started after the change. A project's .pled/sandbox.toml can narrow this, but widens it only after you approve that exact file.",
        section: "sandbox",
        default_value: "default",
        kind: SettingKind::Enum {
            options: SandboxMode::OPTIONS,
        },
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.network",
        label: "Strict Mode Network",
        description: "Network inside strict mode: off, or allowlist (only the allowed hosts)\nDefault mode always keeps the network.",
        section: "sandbox",
        default_value: "off",
        kind: SettingKind::Enum {
            options: SandboxNetwork::OPTIONS,
        },
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.allow_read",
        label: "Extra Readable Directories",
        description: "Comma-separated directories shown read-only in strict mode (/usr, a few /etc files and the project are always shown)\nDefault mode already reads everywhere except secrets. Entries are absolute, ~/ or $VAR paths; none of them can reopen a secret.",
        section: "sandbox",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.allow_write",
        label: "Extra Writable Directories",
        description: "Comma-separated directories commands and file tools may write besides the project and the session's private tmp\nEntries are absolute, ~/ or $VAR paths; none of them can reopen a secret.",
        section: "sandbox",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.deny_read",
        label: "Extra Secret Paths",
        description: "Comma-separated paths that can be neither read nor written, on top of the built-in secret list\nBuilt in: ~/.ssh, ~/.gnupg, ~/.aws, ~/.azure, ~/.config/gcloud, ~/.kube, ~/.docker/config.json, ~/.netrc, ~/.git-credentials, password stores, keyrings, browser profiles and pled's own credentials.",
        section: "sandbox",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: NETWORK_ALLOW,
        label: "Allowed Hosts",
        description: "Comma-separated hosts strict mode may reach when its network is allowlist: example.com, or *.example.com for its subdomains\nHTTP(S) only, through pled's own proxy.",
        section: "sandbox",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.rust",
        label: "Rust toolchain",
        description: "Make the Rust toolchain usable: ~/.rustup and ~/.cargo/bin read-only, the cargo registry and git caches writable
Works in default and strict mode; a directory the machine does not have is skipped.",
        section: "sandbox",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.node",
        label: "Node.js toolchain",
        description: "Make the Node toolchains usable: npm, pnpm, yarn and bun caches writable, nvm, volta and bun binaries read-only
Works in default and strict mode; a directory the machine does not have is skipped.",
        section: "sandbox",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.python",
        label: "Python toolchain",
        description: "Make the Python toolchains usable: pip and uv caches writable, pyenv and uv-managed interpreters read-only
Works in default and strict mode; a directory the machine does not have is skipped.",
        section: "sandbox",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.go",
        label: "Go toolchain",
        description: "Make Go usable: the module and build caches writable, ~/go/bin read-only
Works in default and strict mode; a directory the machine does not have is skipped.",
        section: "sandbox",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.java",
        label: "Java toolchain",
        description: "Make Java builds usable: the gradle and maven repository caches writable, sdkman installs read-only
Works in default and strict mode; a directory the machine does not have is skipped.",
        section: "sandbox",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.github_cli",
        label: "GitHub CLI Login",
        description: "Let commands and file tools read and write ~/.config/gh, which holds the gh login token
Off by default: the token is a secret. Turn it on to let the agent use gh.",
        section: "sandbox",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.npm_auth",
        label: "npm / yarn / pnpm Tokens",
        description: "Let commands and file tools read ~/.npmrc, ~/.yarnrc, ~/.yarnrc.yml and the pnpm auth file, which hold registry tokens
Off by default: the tokens are secrets. Turn it on to let the agent install from or publish to a private registry.",
        section: "sandbox",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.docker",
        label: "Docker / Podman Sockets",
        description: "Let commands reach the docker, podman and containerd sockets\nOff by default: access to these sockets is root-equivalent control of the machine (a container can mount any path).",
        section: "sandbox",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
    SettingEntry {
        dotted_key: "sandbox.presets.ssh_agent",
        label: "SSH and GPG Agents",
        description: "Let commands use the running ssh-agent, gpg-agent and keyring sockets\nOff by default: a command that can use the agent can sign and log in with your keys, even though ~/.ssh stays unreadable.",
        section: "sandbox",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
        clients: Clients::Both,
    },
];

/// The current value of a sandbox row, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    let sandbox = &config.sandbox;
    match dotted_key {
        "sandbox.mode" => Some(sandbox.mode.as_str().to_owned()),
        "sandbox.network" => Some(sandbox.network.as_str().to_owned()),
        "sandbox.allow_read" => Some(sandbox.allow_read.join(", ")),
        "sandbox.allow_write" => Some(sandbox.allow_write.join(", ")),
        "sandbox.deny_read" => Some(sandbox.deny_read.join(", ")),
        NETWORK_ALLOW => Some(sandbox.network_allow.join(", ")),
        key => preset_of(key).map(|preset| sandbox.presets.is_enabled(preset).to_string()),
    }
}

/// Validate a comma-separated list candidate into a TOML array; `None` for any
/// key that is not a sandbox list row.
pub(super) fn validate(
    dotted_key: &str,
    candidate: &str,
) -> Option<Result<toml::Value, ValidationError>> {
    let check: fn(&str) -> Result<String, ValidationError> = match dotted_key {
        "sandbox.allow_read" | "sandbox.allow_write" | "sandbox.deny_read" => |item| {
            validate_path_entry(item, false).map_err(|_| ValidationError::InvalidSandboxPath {
                value: item.to_owned(),
            })
        },
        NETWORK_ALLOW => checked_domain,
        _ => return None,
    };
    Some(
        check_list(&parse_csv(candidate), check)
            .map(|items| toml::Value::Array(items.into_iter().map(toml::Value::String).collect())),
    )
}

fn checked_domain(raw: &str) -> Result<String, ValidationError> {
    validate_domain(raw).map_err(|error| match error {
        DomainError::InvalidHost => ValidationError::InvalidSandboxHost {
            pattern: raw.to_owned(),
        },
        DomainError::InvalidWildcardBase => ValidationError::InvalidSandboxWildcard {
            pattern: raw.to_owned(),
        },
    })
}

/// TOML array entries are individual patterns, not CSV: joining them first
/// would silently discard empty entries and split hosts containing commas.
pub(super) fn checked_hosts(config: &Config) -> Result<Vec<String>, ConfigValidationError> {
    check_list(&config.sandbox.network_allow, checked_domain).map_err(|reason| {
        ConfigValidationError {
            key: NETWORK_ALLOW,
            reason,
        }
    })
}

fn check_list(
    items: &[String],
    check: fn(&str) -> Result<String, ValidationError>,
) -> Result<Vec<String>, ValidationError> {
    if items.len() > MAX_LIST_ENTRIES {
        return Err(ValidationError::SandboxListLimit {
            limit: MAX_LIST_ENTRIES,
        });
    }
    items.iter().map(|item| check(item)).collect()
}

/// Apply `value` when `dotted_key` is a sandbox row; `false` for any other key.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    let sandbox = &mut config.sandbox;
    match (dotted_key, value) {
        ("sandbox.mode", toml::Value::String(s)) => {
            if let Some(mode) = SandboxMode::parse(s) {
                sandbox.mode = mode;
            }
        }
        ("sandbox.network", toml::Value::String(s)) => {
            if let Some(network) = SandboxNetwork::parse(s) {
                sandbox.network = network;
            }
        }
        ("sandbox.allow_read", value) => set_list(&mut sandbox.allow_read, value),
        ("sandbox.allow_write", value) => set_list(&mut sandbox.allow_write, value),
        ("sandbox.deny_read", value) => set_list(&mut sandbox.deny_read, value),
        (NETWORK_ALLOW, value) => set_list(&mut sandbox.network_allow, value),
        (key, toml::Value::Boolean(on)) if preset_of(key).is_some() => {
            if let Some(preset) = preset_of(key) {
                sandbox.presets.set(preset, *on);
            }
        }
        (key, _) => return ENTRIES.iter().any(|entry| entry.dotted_key == key),
    }
    true
}

/// The preset behind `sandbox.presets.<key>`.
fn preset_of(dotted_key: &str) -> Option<SandboxPreset> {
    SandboxPreset::parse(dotted_key.strip_prefix("sandbox.presets.")?)
}

/// A TOML array of strings, or a comma-separated string, becomes the list.
fn set_list(target: &mut Vec<String>, value: &toml::Value) {
    match value {
        toml::Value::Array(items) => {
            *target = items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect();
        }
        toml::Value::String(text) => *target = parse_csv(text),
        _ => {}
    }
}

#[cfg(test)]
#[path = "registry_sandbox_tests.rs"]
mod registry_sandbox_tests;
