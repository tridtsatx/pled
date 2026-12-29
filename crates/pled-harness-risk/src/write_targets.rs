//! Static extraction of local file paths a shell command line is likely to mutate.
//!
//! Pure, deterministic, bounded, and conservative: reuses [`crate::shell`],
//! [`crate::wrappers`], [`crate::git`], and [`crate::paths`] without touching
//! the filesystem or environment. Computed words (`$VAR`, `` `cmd` ``, globs,
//! `~/`), safe redirect sinks (`/dev/null`, `/dev/stdout`, `/dev/stderr`,
//! `NUL`), URLs, and descriptor copies (`2>&1`) are skipped.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::Platform;
use crate::git::GitCall;
use crate::paths::{is_safe_redirect_sink_on, normalize};
use crate::shell::{self, SimpleCommand, expand_braces};
use crate::tokenize::Token;
use crate::windows::Dialect;
use crate::wrappers::{self, Inner};

mod args;

use args::{
    awk_in_place_files, copy_destinations, has_long_option, link_destination, move_targets,
    operands, script_lang_in_place_files, sed_in_place_files, short_bundle,
};

/// Inline shells (`sh -c "..."`) and heredocs followed this deep.
const MAX_DEPTH: usize = 8;
/// Upper bound on returned paths so a pathological command cannot explode memory.
const MAX_TARGETS: usize = 256;
/// Suffixes of an opaque runner's words tried as its inner command.
const MAX_OPAQUE_STARTS: usize = 8;
/// Brace expansion cap per word.
const MAX_BRACE_WORDS: usize = 64;

/// Extract concrete local paths likely mutated by `command` when run in `cwd`.
///
/// Relative paths are resolved against `cwd` and lexically normalized. Results
/// are deduplicated in first-seen order and capped at [`MAX_TARGETS`].
pub fn write_target_paths(command: &str, cwd: &Path) -> Vec<PathBuf> {
    write_target_paths_on(Platform::host(), command, cwd)
}

/// [`write_target_paths`] for a command line targeting `platform`.
pub fn write_target_paths_on(platform: Platform, command: &str, cwd: &Path) -> Vec<PathBuf> {
    if command.trim().is_empty() {
        return Vec::new();
    }
    let mut collector = Collector {
        platform,
        seen: HashSet::new(),
        out: Vec::new(),
    };
    collector.script(command, cwd, 0);
    collector.out
}

struct Collector {
    platform: Platform,
    seen: HashSet<PathBuf>,
    out: Vec<PathBuf>,
}

impl Collector {
    fn full(&self) -> bool {
        self.out.len() >= MAX_TARGETS
    }

    fn push_raw(&mut self, raw: &str, base: &Path) {
        if self.full() {
            return;
        }
        let expanded = expand_braces(raw, MAX_BRACE_WORDS).unwrap_or_else(|| vec![raw.to_string()]);
        for item in expanded {
            if self.full() {
                return;
            }
            if let Some(path) = resolve_path(self.platform, &item, base)
                && self.seen.insert(path.clone())
            {
                self.out.push(path);
            }
        }
    }

    fn push_all<'a>(&mut self, raws: impl IntoIterator<Item = &'a str>, base: &Path) {
        for raw in raws {
            if self.full() {
                return;
            }
            self.push_raw(raw, base);
        }
    }

    fn script(&mut self, source: &str, cwd: &Path, depth: usize) {
        if depth > MAX_DEPTH || self.full() {
            return;
        }
        let parsed = shell::parse(source);
        for cmd in &parsed.commands {
            if self.full() {
                return;
            }
            self.command(cmd, &cmd.words, cwd, depth);
        }
    }

    fn command(&mut self, cmd: &SimpleCommand, words: &[Token], cwd: &Path, depth: usize) {
        if self.full() {
            return;
        }
        for redirect in &cmd.redirects {
            if redirect.writes()
                && let Some(target) = &redirect.target
            {
                self.push_raw(&target.text, cwd);
            }
        }
        self.words(cmd, words, cwd, depth);
    }

    fn words(&mut self, cmd: &SimpleCommand, words: &[Token], cwd: &Path, depth: usize) {
        let Some(first) = words.first() else {
            return;
        };
        if self.full() {
            return;
        }
        if let Some(unwrapped) = wrappers::unwrap_on(self.platform, words) {
            let is_shell = wrappers::SHELLS.contains(&unwrapped.name.as_str());
            for file in &unwrapped.writes {
                self.push_raw(&file.text, cwd);
            }
            match unwrapped.inner {
                Inner::Argv(rest) => self.words(cmd, rest, cwd, depth),
                Inner::Scripts(scripts) => {
                    for s in scripts {
                        self.script(&s, cwd, depth + 1);
                    }
                    if is_shell && let Some(body) = heredoc(cmd) {
                        self.script(body, cwd, depth + 1);
                    }
                }
                Inner::Payloads(payloads) => {
                    let prev = self.platform;
                    for payload in payloads {
                        if payload.dialect == Dialect::Posix {
                            self.platform = payload.platform;
                            self.script(&payload.source, cwd, depth + 1);
                        }
                    }
                    self.platform = prev;
                }
                Inner::Opaque(rest) => {
                    for start in 0..rest.len().min(MAX_OPAQUE_STARTS) {
                        if !rest[start].is_flag() {
                            self.words(cmd, &rest[start..], cwd, depth);
                        }
                    }
                }
                Inner::Nothing | Inner::Unknown(_) => {}
            }
            return;
        }
        let name = first.command_name(self.platform);
        let args: Vec<&str> = words[1..].iter().map(|t| t.text.as_str()).collect();
        match name.as_str() {
            "rm" | "rmdir" | "unlink" | "shred" | "srm" | "tee" | "sponge" => {
                self.push_all(operands(&args, "", &[]), cwd);
            }
            "touch" => {
                self.push_all(operands(&args, "drt", &["date", "reference", "time"]), cwd);
            }
            "mkdir" => {
                self.push_all(operands(&args, "mZ", &["mode", "context"]), cwd);
            }
            "truncate" => {
                self.push_all(operands(&args, "sr", &["size", "reference"]), cwd);
            }
            "chmod" => {
                let has_ref = has_long_option(&args, "reference");
                let ops = operands(&args, "", &["reference"]);
                self.push_all(ops.into_iter().skip(usize::from(!has_ref)), cwd);
            }
            "chown" | "chgrp" => {
                let has_ref = has_long_option(&args, "reference");
                let ops = operands(&args, "", &["from", "reference"]);
                self.push_all(ops.into_iter().skip(usize::from(!has_ref)), cwd);
            }
            "cp" | "install" => {
                self.push_all(copy_destinations(&args, name == "install"), cwd);
            }
            "mv" => {
                self.push_all(move_targets(&args), cwd);
            }
            "ln" => {
                self.push_all(link_destination(&args), cwd);
            }
            "rsync" => {
                if let Some(dest) = operands(&args, "", &[]).last().copied() {
                    self.push_raw(dest, cwd);
                }
            }
            "dd" => {
                for arg in &args {
                    if let Some(dest) = arg.strip_prefix("of=") {
                        self.push_raw(dest, cwd);
                    }
                }
            }
            "sed" | "gsed" => self.push_all(sed_in_place_files(&args), cwd),
            "perl" | "ruby" => self.push_all(script_lang_in_place_files(&name, &args), cwd),
            "awk" | "gawk" => self.push_all(awk_in_place_files(&args), cwd),
            "git" => self.git_targets(&args, cwd),
            "find" => {
                let mut i = 0;
                while let Some(&arg) = args.get(i) {
                    if matches!(arg, "-exec" | "-execdir" | "-ok" | "-okdir") {
                        let start = i + 2;
                        let tail = &words[start..];
                        let end = tail
                            .iter()
                            .position(|t| matches!(t.text.as_str(), ";" | "+"))
                            .unwrap_or(tail.len());
                        self.words(cmd, &tail[..end], cwd, depth);
                        i += 1 + end;
                    }
                    i += 1;
                }
            }
            _ => {}
        }
    }

    fn git_targets(&mut self, args: &[&str], cwd: &Path) {
        let call = GitCall::parse(args);
        let mut base = cwd.to_path_buf();
        for (opt, val) in &call.globals {
            if *opt == "-C"
                && let Some(dir) = val
                && let Some(resolved) = resolve_path(self.platform, dir, &base)
            {
                base = resolved;
            }
        }
        let Some(sub) = call.subcommand else {
            return;
        };
        match sub {
            "checkout" => {
                if let Some(pos) = call.args.iter().position(|a| *a == "--") {
                    self.push_all(call.args[pos + 1..].iter().copied(), &base);
                }
            }
            "restore" => {
                let staged =
                    call.args.iter().take_while(|a| **a != "--").any(|a| {
                        *a == "--staged" || short_bundle(a).is_some_and(|b| b.contains('S'))
                    });
                let worktree = call.args.iter().take_while(|a| **a != "--").any(|a| {
                    *a == "--worktree" || short_bundle(a).is_some_and(|b| b.contains('W'))
                });
                if staged && !worktree {
                    return;
                }
                let paths = operands(
                    &call.args,
                    "s",
                    &["source", "conflict", "pathspec-from-file"],
                );
                self.push_all(paths, &base);
            }
            "rm" => self.push_all(operands(&call.args, "", &["pathspec-from-file"]), &base),
            "mv" => self.push_all(operands(&call.args, "", &[]), &base),
            // `git apply fix.patch` reads the patch rather than mutating it;
            // only `--directory` names a target location statically on the CLI.
            "apply" => {
                let mut i = 0;
                while let Some(&arg) = call.args.get(i) {
                    if arg == "--" {
                        break;
                    }
                    if let Some(dir) = arg.strip_prefix("--directory=") {
                        self.push_raw(dir, &base);
                    } else if arg == "--directory"
                        && let Some(&dir) = call.args.get(i + 1)
                    {
                        self.push_raw(dir, &base);
                        i += 1;
                    }
                    i += 1;
                }
            }
            _ => {}
        }
    }
}

fn heredoc(cmd: &SimpleCommand) -> Option<&str> {
    cmd.redirects
        .iter()
        .find(|r| r.is_heredoc())
        .and_then(|r| r.heredoc_body.as_deref())
}

fn resolve_path(platform: Platform, raw: &str, base: &Path) -> Option<PathBuf> {
    if raw.is_empty()
        || raw == "-"
        || raw == "~"
        || raw.starts_with("~/")
        || is_safe_redirect_sink_on(platform, raw)
        || raw.contains("://")
        || raw.contains(['$', '`', '*', '?', '\n', '\r', '\0', '{', '}'])
    {
        return None;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        Some(normalize(path))
    } else if !base.as_os_str().is_empty() {
        Some(normalize(&base.join(path)))
    } else {
        Some(normalize(path))
    }
}

#[cfg(test)]
#[path = "write_targets_tests.rs"]
mod write_targets_tests;
