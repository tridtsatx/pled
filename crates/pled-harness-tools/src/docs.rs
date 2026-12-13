//! `pled://docs` built-in docs: a small model-facing corpus that `read` serves, so
//! the model learns how Pled Harness works from text written for it instead of from
//! Pled Harness's binary, sources or config files.
//!
//! Grammar (no filesystem is ever touched, so traversal is unrepresentable):
//! ```text
//! docs-url := "pled://docs" [ "/" [ name [ "/" sub ] ] [ ".md" ] ]
//! name, sub := [a-z0-9-]+
//! ```
//! `pled://docs` is the index, `pled://docs/<name>` one doc, and `settings/<section>`
//! (the only doc with sub-pages) a key table generated from
//! [`pled_harness_config::registry::SETTINGS`], so it cannot drift from the code.
//! Hand-written bodies are static `&str`s: nothing is cached or allocated until
//! a read.

use std::fmt::Write as _;

use pled_harness_config::registry::{self, ApplyMode, SettingEntry, SettingKind};

use crate::ToolError;

/// The docs index; `pled://` is typed by its first segment (`docs`, `pair`, `file`).
pub const INDEX: &str = "pled://docs";
/// The URL prefix of one doc (`pled://docs/<name>`).
pub const SCHEME: &str = "pled://docs/";

/// Whether `read` routes `url` here: the index or a page under it.
pub fn is_docs_url(url: &str) -> bool {
    url == INDEX || url.starts_with(SCHEME)
}

struct Doc {
    name: &'static str,
    summary: &'static str,
    body: Body,
}

enum Body {
    /// A hand-written markdown file under `src/docs/`.
    File(&'static str),
    /// Rendered from the settings registry on each read.
    Settings,
}

macro_rules! file_doc {
    ($name:literal, $summary:literal) => {
        Doc {
            name: $name,
            summary: $summary,
            body: Body::File(include_str!(concat!("docs/", $name, ".md"))),
        }
    };
}

const DOCS: &[Doc] = &[
    file_doc!(
        "subagents",
        "spawning agents, kinds, models and effort, reports, limits"
    ),
    file_doc!(
        "permissions",
        "permission modes, risk levels, allow and deny rules, protected reads"
    ),
    Doc {
        name: "settings",
        summary: "config files and every setting; `pled://docs/settings/<section>` for keys",
        body: Body::Settings,
    },
    file_doc!(
        "providers",
        "routes, built-in and custom providers, login, ZDR, context windows"
    ),
    file_doc!(
        "sandbox",
        "OS isolation, degraded modes, presets, path and network grants"
    ),
    file_doc!("skills", "pinned skills, `skill_search`, prompt templates"),
    file_doc!(
        "memory",
        "memory stores, live search, indexing and prompt snapshots"
    ),
    file_doc!(
        "context",
        "what is in your context, how it is bounded and compacted"
    ),
    file_doc!(
        "mcp",
        "server config, `pled mcp`, stdio sandbox, HTTP, import"
    ),
    file_doc!(
        "background",
        "background tasks, `bg`, `monitor`, `cron`, resource limits"
    ),
    file_doc!("plans", "the `plan` tool versus Plan mode, plan reminders"),
    file_doc!("extending", "hooks, style-guard rules, plugins"),
    file_doc!("interface", "the pled CLI, slash commands, key bindings"),
    file_doc!(
        "tools",
        "tools listed under `tool`; `pled://docs/tools/<name>` for one tool"
    ),
];

/// Doc names in index order; the system prompt's inline list is tested against it.
pub fn names() -> impl Iterator<Item = &'static str> {
    DOCS.iter().map(|doc| doc.name)
}

/// The text behind a `pled://docs` URL: the index, one doc, the settings root or
/// one settings section. Anything else is `InvalidInput` naming what exists.
pub fn resolve(url: &str) -> Result<String, ToolError> {
    if !is_docs_url(url) {
        return Err(ToolError::invalid(format!(
            "not a pled doc URL: {}",
            echo(url)
        )));
    }
    let rest = url.strip_prefix(SCHEME).unwrap_or_default();
    if rest.is_empty() {
        return Ok(index());
    }
    let rest = rest.strip_suffix(".md").unwrap_or(rest);
    let (name, sub) = match rest.split_once('/') {
        Some((name, sub)) => (name, Some(sub)),
        None => (rest, None),
    };
    let doc = DOCS
        .iter()
        .find(|doc| doc.name == name)
        .ok_or_else(|| unknown_doc(name))?;
    match (&doc.body, sub) {
        (Body::File(body), None) => Ok((*body).to_string()),
        (Body::File(_), Some(_)) => Err(ToolError::invalid(format!(
            "pled://docs/{name} has no sub-pages; read pled://docs/{name}"
        ))),
        (Body::Settings, None) => Ok(settings_root()),
        (Body::Settings, Some(section)) => settings_section(section),
    }
}

fn unknown_doc(name: &str) -> ToolError {
    let available = names().collect::<Vec<_>>().join(", ");
    ToolError::invalid(format!(
        "unknown pled doc '{}'; available: {available}",
        echo(name)
    ))
}

/// The model-supplied part of an error, bounded: a path is model input of any length.
fn echo(text: &str) -> String {
    pled_harness_types::state::truncate_chars(text, 80)
}

fn index() -> String {
    let mut out = String::from(
        "# pled docs\nRead one with `read pled://docs/<name>`. They describe this build of pled.\n",
    );
    for doc in DOCS {
        let _ = writeln!(out, "- {} — {}", doc.name, doc.summary);
    }
    out
}

/// The hand-written head of `pled://docs/settings`; the section list and the
/// collection keys below it are generated.
const SETTINGS_HEAD: &str = "\
# pled settings
Files in the config dir (`~/.config/pled`; `PLED_HOME` holds everything, `PLED_CONFIG` overrides the config file): `config.toml` (settings), `providers.toml` (providers), `keybindings.toml` (key bindings), `project-permissions.toml` (per-project permission grants).
The user changes settings with `/config`. You cannot change settings and must not read these files: name the key and ask the user to set it.
A change applies at once unless its key says `next turn`, `restart` (daemon) or `restart client`.
";

/// Docs that cover the collection keys `/config` cannot edit, by first key segment.
fn collection_doc(key: &str) -> Option<&'static str> {
    match key.split('.').next().unwrap_or(key) {
        "providers" | "pricing" => Some("providers"),
        "permissions" => Some("permissions"),
        "skills" => Some("skills"),
        "hooks" | "rules" | "plugins" => Some("extending"),
        "mcp" => Some("mcp"),
        "network" => Some("providers"),
        "gui" | "update" | "telemetry" => Some("interface"),
        _ => None,
    }
}

/// Registry sections in table order, each with its row count.
fn sections() -> Vec<(&'static str, usize)> {
    let mut out: Vec<(&'static str, usize)> = Vec::new();
    for entry in registry::all_settings() {
        match out.iter_mut().find(|(name, _)| *name == entry.section) {
            Some((_, count)) => *count += 1,
            None => out.push((entry.section, 1)),
        }
    }
    out
}

fn settings_root() -> String {
    let mut out = String::from(SETTINGS_HEAD);
    out.push_str("\n## Sections\nRead `pled://docs/settings/<section>` for its keys.\n");
    for (name, count) in sections() {
        let _ = writeln!(out, "- {name} ({count})");
    }
    out.push_str("\n## Edited in the files, not in /config\n");
    out.push_str("- `mcp.servers` — the user manages them with `/mcp`; see pled://docs/mcp\n");
    for key in registry::SKIP_LIST {
        match collection_doc(key) {
            Some(doc) => {
                let _ = writeln!(out, "- `{key}` — see pled://docs/{doc}");
            }
            None => {
                let _ = writeln!(out, "- `{key}`");
            }
        }
    }
    out
}

fn settings_section(section: &str) -> Result<String, ToolError> {
    let entries: Vec<&SettingEntry> = registry::all_settings()
        .iter()
        .filter(|entry| entry.section == section)
        .collect();
    if entries.is_empty() {
        let known = sections()
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(ToolError::invalid(format!(
            "unknown settings section '{}'; sections: {known}",
            echo(section)
        )));
    }
    // Most settings apply at once: the page says so once and marks only the others, which
    // keeps every section page inside its size cap.
    let mut out = format!(
        "# pled settings: {section}\nChanges apply at once unless a line says otherwise.\n"
    );
    for entry in entries {
        let applies = match entry.apply {
            ApplyMode::Immediate => String::new(),
            ApplyMode::NextTurn | ApplyMode::Restart | ApplyMode::RestartClient => {
                format!(", applies: {}", entry.apply.as_str())
            }
        };
        let _ = writeln!(
            out,
            "- `{}` ({}{applies}) — {}",
            entry.dotted_key,
            describe_value(entry),
            entry.summary()
        );
    }
    Ok(out)
}

/// `kind, default x` for one entry; an action entry names its command instead.
fn describe_value(entry: &SettingEntry) -> String {
    let kind = match entry.kind {
        SettingKind::Bool => "bool".to_string(),
        SettingKind::Integer { min, max } => format!("integer {min}..={max}"),
        SettingKind::Float { min, max } => format!("number {min}..={max}"),
        SettingKind::String => "string".to_string(),
        SettingKind::Enum { options } => {
            // An empty option means "unset", which the default already says.
            let named: Vec<&str> = options.iter().copied().filter(|o| !o.is_empty()).collect();
            format!("one of {}", named.join("|"))
        }
        SettingKind::Action { command } => return format!("set with `{command}`"),
    };
    match entry.default_value {
        "" => format!("{kind}, default unset"),
        default => format!("{kind}, default `{default}`"),
    }
}

#[cfg(test)]
#[path = "docs_tests.rs"]
mod docs_tests;
