//! User prompt templates: markdown files run as `/<file stem> [args]`.
//!
//! Looked up in `<cwd>/.pled/commands`, `<cwd>/.claude/commands`, then the
//! global `commands/` dir next to `config.toml`; the first file with a name
//! wins, and the built-in `/init` comes last so a file can replace it.
//! Frontmatter `description:` and `argument-hint:` describe a template; the
//! body is the prompt, sent as the user's message with `$ARGUMENTS` (all of
//! the text after the name) and `$1`…`$9` (its whitespace-separated words)
//! filled in. Arguments a body never asks for are appended after it.
//!
//! The list is rebuilt on attach and when a typed name is not found, so a new
//! file works the first time it is typed; the body is read only when run.

use std::borrow::Cow;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use pled_harness_i18n::t;

use super::SlashCommand;

/// Templates one scan keeps, across all dirs.
const MAX_TEMPLATES: usize = 200;
/// What a scan reads of a file for its frontmatter.
const HEAD_BYTES: u64 = 4 * 1024;
/// The largest template body that is sent.
const BODY_MAX_BYTES: u64 = 64 * 1024;
/// Description shown when the frontmatter has none: the first body line.
const DESCRIPTION_MAX_CHARS: usize = 80;

const INIT: &str = "Analyze this repository and write an AGENTS.md at its root for the coding \
agents that will work in it. Cover what the project is, the exact commands to build, test and \
lint it, how the main modules are laid out, and the conventions the code follows that a single \
file does not show. Keep it short and specific to this repository, with no generic advice. If an \
AGENTS.md or CLAUDE.md already exists, improve it instead of replacing it.

$ARGUMENTS";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Body {
    File(PathBuf),
    Builtin(&'static str),
}

#[derive(Clone, Debug)]
struct Template {
    cmd: SlashCommand,
    body: Body,
}

static TEMPLATES: RwLock<Vec<Template>> = RwLock::new(Vec::new());

/// The templates as slash commands, for the popup, help and search.
pub(super) fn commands() -> Vec<SlashCommand> {
    let guard = TEMPLATES.read().unwrap_or_else(|p| p.into_inner());
    if guard.is_empty() {
        // Before the first scan the built-in one is still there.
        return vec![builtin_init().cmd];
    }
    guard.iter().map(|t| t.cmd.clone()).collect()
}

/// Rescan the template dirs of `cwd`.
pub fn reload(paths: &pled_harness_config::Paths, cwd: &Path) {
    store(scan_for(paths, cwd));
}

/// The prompt `/<name> <args>` sends, or `None` when no template has that
/// name — after one rescan of `cwd`'s dirs, so a file made since the last
/// scan is found. `Err` explains a template that cannot be read.
pub(super) fn expand(
    paths: &pled_harness_config::Paths,
    cwd: &Path,
    name: &str,
    args: &str,
) -> Option<Result<String, String>> {
    let cached = find(&TEMPLATES.read().unwrap_or_else(|p| p.into_inner()), name);
    let body = cached.or_else(|| {
        let list = scan_for(paths, cwd);
        let found = find(&list, name);
        store(list);
        found
    })?;
    Some(read_body(&body).map(|text| fill(&text, args)))
}

fn find(list: &[Template], name: &str) -> Option<Body> {
    list.iter()
        .find(|t| t.cmd.name == name)
        .map(|t| t.body.clone())
}

fn store(list: Vec<Template>) {
    *TEMPLATES.write().unwrap_or_else(|p| p.into_inner()) = list;
}

fn scan_for(paths: &pled_harness_config::Paths, cwd: &Path) -> Vec<Template> {
    scan(&[
        cwd.join(".pled").join("commands"),
        cwd.join(".claude").join("commands"),
        paths.commands_dir(),
    ])
}

fn builtin_init() -> Template {
    Template {
        cmd: SlashCommand {
            name: Cow::Borrowed("init"),
            usage: Cow::Borrowed("/init"),
            help: Cow::Owned(t!("app-cmd-init-help")),
            arg_hint: Cow::Borrowed(""),
        },
        body: Body::Builtin(INIT),
    }
}

fn scan(dirs: &[PathBuf]) -> Vec<Template> {
    let mut out: Vec<Template> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "md") && p.is_file())
            .collect();
        files.sort();
        for path in files {
            if out.len() >= MAX_TEMPLATES {
                return with_init(out);
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.is_empty()
                || name.contains(char::is_whitespace)
                || out.iter().any(|t| t.cmd.name == name)
            {
                continue;
            }
            let head = read_head(&path);
            let (front, body) = split_frontmatter(&head);
            let description = front
                .and_then(|f| field(f, "description"))
                .map(str::to_string)
                .unwrap_or_else(|| first_line(body));
            let hint = front.and_then(|f| field(f, "argument-hint")).map_or_else(
                || {
                    if body.contains("$ARGUMENTS") || body.contains("$1") {
                        "[args]".to_string()
                    } else {
                        String::new()
                    }
                },
                str::to_string,
            );
            out.push(Template {
                cmd: SlashCommand {
                    name: Cow::Owned(name.to_string()),
                    usage: Cow::Owned(format!("/{name}")),
                    help: Cow::Owned(if description.is_empty() {
                        t!("app-cmd-template-default")
                    } else {
                        description
                    }),
                    arg_hint: Cow::Owned(hint),
                },
                body: Body::File(path),
            });
        }
    }
    with_init(out)
}

fn with_init(mut out: Vec<Template>) -> Vec<Template> {
    if !out.iter().any(|t| t.cmd.name == "init") {
        out.push(builtin_init());
    }
    out
}

/// The first [`HEAD_BYTES`] of a file; an unreadable one lists with no
/// description, and running it reports the error.
fn read_head(path: &Path) -> String {
    let mut buf = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(HEAD_BYTES).read_to_end(&mut buf));
    if let Err(e) = read {
        log::debug!("template {}: {e}", path.display());
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn read_body(body: &Body) -> Result<String, String> {
    match body {
        Body::Builtin(text) => Ok((*text).to_string()),
        Body::File(path) => {
            let shown = path.display().to_string();
            let len = std::fs::metadata(path)
                .map_err(|e| {
                    t!(
                        "app-cmd-template-read-failed",
                        path = &shown,
                        error = e.to_string()
                    )
                })?
                .len();
            if len > BODY_MAX_BYTES {
                return Err(t!(
                    "app-cmd-template-too-large",
                    path = &shown,
                    bytes = len,
                    limit = BODY_MAX_BYTES
                ));
            }
            let text = std::fs::read_to_string(path).map_err(|e| {
                t!(
                    "app-cmd-template-read-failed",
                    path = &shown,
                    error = e.to_string()
                )
            })?;
            Ok(split_frontmatter(&text).1.to_string())
        }
    }
}

/// `(frontmatter, body)`; no frontmatter when the text does not open with a
/// `---` line closed by another.
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (None, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, text)
}

fn field<'a>(front: &'a str, key: &str) -> Option<&'a str> {
    front.lines().find_map(|line| {
        let value = line.trim().strip_prefix(key)?.strip_prefix(':')?.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        (!value.is_empty()).then_some(value)
    })
}

fn first_line(body: &str) -> String {
    body.lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(DESCRIPTION_MAX_CHARS)
        .collect()
}

/// `$ARGUMENTS` → `args`, `$1`…`$9` → its words (empty past the last).
/// Arguments the body never references are appended after a blank line.
///
/// ponytail: words split on whitespace, no quoting; `$10` reads as `$1`
/// then `0`. Add quoted args when a template needs a multi-word positional.
fn fill(body: &str, args: &str) -> String {
    let words: Vec<&str> = args.split_whitespace().collect();
    let mut out = String::with_capacity(body.len() + args.len());
    let mut used = false;
    let mut rest = body;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(tail) = after.strip_prefix("ARGUMENTS") {
            out.push_str(args);
            used = true;
            rest = tail;
        } else if let Some(digit) = after
            .chars()
            .next()
            .and_then(|c| c.to_digit(10))
            .filter(|d| *d > 0)
        {
            out.push_str(words.get(digit as usize - 1).copied().unwrap_or(""));
            used = true;
            rest = &after[1..];
        } else {
            out.push('$');
            rest = after;
        }
    }
    out.push_str(rest);
    if !used && !args.is_empty() {
        out.push_str("\n\n");
        out.push_str(args);
    }
    out.trim().to_string()
}

#[cfg(test)]
#[path = "templates_tests.rs"]
mod templates_tests;
