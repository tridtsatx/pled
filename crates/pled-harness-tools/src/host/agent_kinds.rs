//! Built-in and file-based agent-kind discovery and frontmatter parsing.

use std::collections::HashSet;
use std::path::PathBuf;

/// A named subagent type discovered from an `agents/*.md` file (Claude Code
/// `.claude/agents` parity): frontmatter fenced by `---` (YAML-style) or `+++`
/// (TOML) carries `name` (default: file stem), `description` (required — it is
/// what the model sees when picking a kind), `tools` (restrict the subagent's
/// tool set) and `model` (a route string); the markdown body is prepended to
/// the spawn prompt as the agent's brief.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentKindDef {
    pub name: String,
    pub description: String,
    /// `None` = the default subagent tool set.
    pub tools: Option<Vec<String>>,
    /// Route string resolved via `ToolHost::parse_model_route` at spawn time.
    pub model: Option<String>,
    /// Markdown body prepended to the spawn prompt.
    pub prompt: String,
    /// File the kind was loaded from.
    pub path: PathBuf,
}

/// A file skipped during [`discover_agent_kinds`]; discovery never fails, it
/// reports these instead.
#[derive(Debug, thiserror::Error)]
pub enum AgentKindWarning {
    #[error("failed to read agents directory at {path}: {source}")]
    DirReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to read agent definition at {path}: {source}")]
    ReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid agent definition at {path}: {reason}")]
    Invalid { path: PathBuf, reason: String },
}

/// Load agent kinds: the built-in ones first, then `*.md` files from `dirs`. On
/// a name clash the earlier source wins, so a file replaces a built-in of the
/// same name outright and the project dir beats the global one. Missing
/// directories are normal; unreadable or invalid files are skipped and reported
/// as [`AgentKindWarning`]s.
pub fn discover_agent_kinds(dirs: &[PathBuf]) -> (Vec<AgentKindDef>, Vec<AgentKindWarning>) {
    let mut kinds = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    // Files are collected first and win every name clash, so a project file
    // beats a global one and either beats a built-in of the same name. The
    // built-ins go in afterwards as the fallback for names nothing claimed —
    // which is the whole point: a fresh install with no `agents/` directory
    // still has kinds to offer, instead of every spawn being a refusal.

    for dir in dirs {
        let entries = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    warnings.push(AgentKindWarning::DirReadFailed {
                        path: dir.clone(),
                        source: err,
                    });
                }
                continue;
            }
        };

        let mut files = Vec::new();
        for entry in entries {
            match entry {
                Ok(e) => {
                    let path = e.path();
                    if path.is_file() && path.extension().is_some_and(|x| x == "md") {
                        files.push(path);
                    }
                }
                Err(err) => warnings.push(AgentKindWarning::DirReadFailed {
                    path: dir.clone(),
                    source: err,
                }),
            }
        }
        files.sort();

        for path in files {
            let content = match std::fs::read_to_string(&path) {
                Ok(c) => c,
                Err(err) => {
                    warnings.push(AgentKindWarning::ReadFailed { path, source: err });
                    continue;
                }
            };
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            match parse_agent_kind(&content, stem, path.clone()) {
                Ok(def) => {
                    if seen.insert(def.name.clone()) {
                        kinds.push(def);
                    }
                }
                Err(reason) => warnings.push(AgentKindWarning::Invalid { path, reason }),
            }
        }
    }
    // Built-ins last, and only for names no file claimed: the file is the more
    // specific statement of intent and wins the name outright rather than
    // contributing field by field to a built-in.
    for (name, description, tools, prompt) in BUILTIN_AGENT_KINDS {
        if !seen.insert((*name).to_string()) {
            continue;
        }
        kinds.push(AgentKindDef {
            name: (*name).to_string(),
            description: (*description).to_string(),
            tools: Some(tools.iter().map(|t| (*t).to_string()).collect()),
            model: None,
            prompt: (*prompt).to_string(),
            path: PathBuf::from(format!("<builtin>/{name}")),
        });
    }
    kinds.sort_by(|a, b| a.name.cmp(&b.name));
    (kinds, warnings)
}

/// The kinds that ship with Pled Harness, as `(name, description, tools, brief)`.
///
/// These exist because the tool schema takes `kind` as a free-form string: a
/// model asked for a subagent reaches for a plausible name, and with nothing on
/// offer every such call was either a refusal or a guess. Two names cover
/// nearly all of it — `explore` for finding things, `implement` for changing
/// them — and both pin a *narrow* tool list, which is the other half of the
/// reason to have them: every tool schema is re-sent on every step of every
/// subagent, so a fleet of readers stops paying for write and browser tools it
/// has no use for.
///
/// An explicit list rather than `None` (which would mean "the orchestrator's
/// full set") is the point. A user file of the same name replaces a built-in
/// whole, not field by field — a half-overridden kind is worse than either.
const BUILTIN_AGENT_KINDS: &[(&str, &str, &[&str], &str)] = &[
    (
        "explore",
        "Read-only search of the codebase. Cannot edit, cannot run commands.",
        &[
            "read",
            "grep",
            "glob",
            "ls",
            "symbols",
            "webfetch",
            "websearch",
        ],
        "You are exploring a codebase on someone's behalf. Search widely before \
         concluding, cite file:line for every claim, and report what you found \
         rather than what you would change. You cannot edit anything.",
    ),
    (
        "implement",
        "Makes changes: edits files, runs tests, iterates until the task is done.",
        &[
            "read", "edit", "write", "grep", "glob", "ls", "symbols", "bash", "plan",
        ],
        "You are implementing a change. Read enough to be sure of the shape \
         before editing, then make the change and verify it. Report what you did \
         and what you verified, and say so plainly if you could not.",
    ),
];

/// Flat frontmatter of an `agents/*.md` file; every field is optional at this
/// stage and validated in [`parse_agent_kind`].
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct RawKindFrontmatter {
    name: Option<String>,
    description: Option<String>,
    tools: Option<Vec<String>>,
    model: Option<String>,
}

/// Parse one `agents/*.md` file. `Err` carries the reason the file is skipped.
fn parse_agent_kind(
    content: &str,
    fallback_name: &str,
    path: PathBuf,
) -> Result<AgentKindDef, String> {
    let Some((is_toml, frontmatter, body)) = split_kind_frontmatter(content) else {
        return Err("missing frontmatter (expected a `---` or `+++` fenced block)".to_string());
    };
    let raw = if is_toml {
        toml::from_str::<RawKindFrontmatter>(frontmatter)
            .map_err(|e| format!("invalid TOML frontmatter: {e}"))?
    } else {
        parse_yaml_frontmatter(frontmatter)
    };

    let name = raw
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    if name.is_empty() {
        return Err("missing `name` and the file has no usable stem".to_string());
    }
    let description = raw
        .description
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .ok_or_else(|| "missing required `description`".to_string())?;

    Ok(AgentKindDef {
        name,
        description,
        // An empty list reads as "not set": the default subagent set applies.
        tools: raw.tools.filter(|t| !t.is_empty()),
        model: raw
            .model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty()),
        prompt: body.trim().to_string(),
        path,
    })
}

/// Split `---` (YAML-style) or `+++` (TOML) frontmatter off the body. Returns
/// `(is_toml, frontmatter_text, body)`; `None` when there is no fenced block.
fn split_kind_frontmatter(content: &str) -> Option<(bool, &str, &str)> {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let (fence, is_toml) = if clean.starts_with("+++") {
        ("+++", true)
    } else if clean.starts_with("---") {
        ("---", false)
    } else {
        return None;
    };
    let after_open = &clean[fence.len()..];
    let after_open = after_open
        .strip_prefix("\r\n")
        .or_else(|| after_open.strip_prefix('\n'))?;

    let mut offset = 0;
    while offset < after_open.len() {
        let slice = &after_open[offset..];
        if let Some(rest) = slice.strip_prefix(fence) {
            let frontmatter = &after_open[..offset];
            if let Some(body) = rest
                .strip_prefix("\r\n")
                .or_else(|| rest.strip_prefix('\n'))
            {
                return Some((is_toml, frontmatter, body));
            }
            if rest.is_empty() {
                return Some((is_toml, frontmatter, ""));
            }
            // The fence followed by more text on the same line is not a closer.
        }
        match slice.find('\n') {
            Some(pos) => offset += pos + 1,
            None => break,
        }
    }
    None
}

/// Hand-parse the flat `key: value` frontmatter subset — the same approach as
/// `pled_harness_skills`, so no YAML dependency is pulled in. `tools` accepts both
/// `tools: [a, b]` and a `- item` block list; unknown keys are ignored.
fn parse_yaml_frontmatter(frontmatter: &str) -> RawKindFrontmatter {
    let mut raw = RawKindFrontmatter::default();
    let mut lines = frontmatter.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = strip_quotes(value);
        match key.trim() {
            "name" if raw.name.is_none() && !value.is_empty() => {
                raw.name = Some(value.to_string());
            }
            "description" if raw.description.is_none() && !value.is_empty() => {
                raw.description = Some(value.to_string());
            }
            "model" if raw.model.is_none() && !value.is_empty() => {
                raw.model = Some(value.to_string());
            }
            "tools" if raw.tools.is_none() => {
                raw.tools = Some(parse_yaml_tool_list(value, &mut lines));
            }
            _ => {}
        }
    }
    raw
}

/// `tools` frontmatter value: inline `[a, b]`, a single bare name, or a
/// `- item` block list consumed from the following lines.
fn parse_yaml_tool_list<'a>(
    inline: &str,
    lines: &mut std::iter::Peekable<std::str::Lines<'a>>,
) -> Vec<String> {
    let mut items = Vec::new();
    if let Some(inner) = inline.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        for part in inner.split(',') {
            let item = strip_quotes(part);
            if !item.is_empty() {
                items.push(item.to_string());
            }
        }
        return items;
    }
    if !inline.is_empty() {
        return vec![inline.to_string()];
    }
    while let Some(next) = lines.peek() {
        let t = next.trim();
        if t == "-" || t.starts_with("- ") {
            let item = strip_quotes(t.trim_start_matches('-'));
            if !item.is_empty() {
                items.push(item.to_string());
            }
            lines.next();
        } else {
            break;
        }
    }
    items
}

fn strip_quotes(s: &str) -> &str {
    let trimmed = s.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}
