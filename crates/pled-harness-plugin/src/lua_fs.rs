//! Bounded filesystem reads, iterative globbing, and bounded command execution
//! for the `pled` Lua host API.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::types::PluginPermissions;

const MAX_GLOB_WALK_ENTRIES: usize = 10_000;
const EXEC_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Computes canonical allowed root directories for filesystem APIs.
pub(crate) fn allowed_roots(cwd: &Path, allowed_paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if cwd.as_os_str().is_empty() {
        return Err("plugin working directory is not set".to_string());
    }
    let base = std::fs::canonicalize(cwd)
        .map_err(|e| format!("failed to resolve working directory: {e}"))?;

    if allowed_paths.is_empty() {
        return Ok(vec![base]);
    }

    let mut roots = Vec::with_capacity(allowed_paths.len());
    for raw in allowed_paths {
        if raw.is_empty() || raw.contains('\0') {
            continue;
        }
        let candidate = Path::new(raw);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            base.join(candidate)
        };
        if let Ok(canon) = std::fs::canonicalize(&resolved) {
            roots.push(canon);
        }
    }
    if roots.is_empty() {
        return Err("no configured allowed_paths exist".to_string());
    }
    Ok(roots)
}

/// Resolves and validates a requested file path against allowed roots.
pub(crate) fn resolve_bounded_file(
    cwd: &Path,
    allowed_paths: &[String],
    requested: &str,
) -> Result<PathBuf, String> {
    if requested.is_empty() || requested.contains('\0') {
        return Err("invalid file path".to_string());
    }
    let roots = allowed_roots(cwd, allowed_paths)?;
    let req = Path::new(requested);
    let candidate = if req.is_absolute() {
        req.to_path_buf()
    } else {
        cwd.join(req)
    };
    let canon = std::fs::canonicalize(&candidate)
        .map_err(|e| format!("failed to resolve path '{requested}': {e}"))?;
    if !roots.iter().any(|root| canon.starts_with(root)) {
        return Err(format!("path '{requested}' is outside allowed directories"));
    }
    Ok(canon)
}

/// Walks allowed roots iteratively and returns relative matches for `pattern`.
pub(crate) fn glob_bounded(
    cwd: &Path,
    allowed_paths: &[String],
    pattern: &str,
    max_results: usize,
) -> Result<Vec<String>, String> {
    if pattern.is_empty() || pattern.contains('\0') {
        return Err("invalid glob pattern".to_string());
    }
    let pat_path = Path::new(pattern);
    if pat_path.is_absolute() {
        return Err("glob pattern must be relative".to_string());
    }
    if pat_path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("glob pattern must not contain '..'".to_string());
    }

    let roots = allowed_roots(cwd, allowed_paths)?;
    let canon_cwd = std::fs::canonicalize(cwd).ok();
    let pat_segs = parse_glob_segments(pattern);
    let mut results = Vec::new();
    let mut visited = 0usize;

    for root in &roots {
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            if results.len() >= max_results || visited >= MAX_GLOB_WALK_ENTRIES {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                if results.len() >= max_results || visited >= MAX_GLOB_WALK_ENTRIES {
                    break;
                }
                visited += 1;
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if file_type.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Ok(rel_to_root) = path.strip_prefix(root) else {
                    continue;
                };
                let rel_str = path_to_slash(rel_to_root);
                let text_segs: Vec<&str> = rel_str.split('/').filter(|s| !s.is_empty()).collect();
                if match_glob_segments(&pat_segs, &text_segs) {
                    let display = canon_cwd
                        .as_ref()
                        .and_then(|c| path.strip_prefix(c).ok())
                        .map_or_else(|| path.to_string_lossy().into_owned(), path_to_slash);
                    results.push(display);
                }
            }
        }
    }

    results.sort();
    results.dedup();
    Ok(results)
}

fn path_to_slash(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

enum GlobSegment {
    AnyDirs,
    Name(String),
}

fn parse_glob_segments(pattern: &str) -> Vec<GlobSegment> {
    let normalized = pattern.replace('\\', "/");
    let mut segs = Vec::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == "**" {
            if !matches!(segs.last(), Some(GlobSegment::AnyDirs)) {
                segs.push(GlobSegment::AnyDirs);
            }
        } else {
            segs.push(GlobSegment::Name(part.to_string()));
        }
    }
    segs
}

/// Iterative O(P * T) segment-level glob matching.
fn match_glob_segments(pattern: &[GlobSegment], text: &[&str]) -> bool {
    let t_len = text.len();
    let mut prev = vec![false; t_len + 1];
    prev[0] = true;

    for seg in pattern {
        let mut curr = vec![false; t_len + 1];
        match seg {
            GlobSegment::AnyDirs => {
                let mut seen = false;
                for j in 0..=t_len {
                    seen = seen || prev[j];
                    curr[j] = seen;
                }
            }
            GlobSegment::Name(pat) => {
                for j in 1..=t_len {
                    if prev[j - 1] && match_wildcard(pat, text[j - 1]) {
                        curr[j] = true;
                    }
                }
            }
        }
        prev = curr;
    }
    prev[t_len]
}

/// Iterative O(p * t) wildcard matcher supporting `*`, `?`, and `[...]` classes.
fn match_wildcard(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let t_len = txt.len();
    let mut prev = vec![false; t_len + 1];
    prev[0] = true;

    let mut pi = 0;
    while pi < pat.len() {
        let mut curr = vec![false; t_len + 1];
        match pat[pi] {
            '*' => {
                let mut seen = false;
                for j in 0..=t_len {
                    seen = seen || prev[j];
                    curr[j] = seen;
                }
                pi += 1;
            }
            '?' => {
                curr[1..=t_len].copy_from_slice(&prev[..t_len]);
                pi += 1;
            }
            '[' => {
                let (matched_chars, next_pi) = parse_char_class(&pat, pi);
                if let Some((negated, chars)) = matched_chars {
                    for j in 1..=t_len {
                        let in_set = chars.contains(&txt[j - 1]);
                        if prev[j - 1] && (in_set != negated) {
                            curr[j] = true;
                        }
                    }
                    pi = next_pi;
                } else {
                    for j in 1..=t_len {
                        curr[j] = prev[j - 1] && txt[j - 1] == '[';
                    }
                    pi += 1;
                }
            }
            ch => {
                for j in 1..=t_len {
                    curr[j] = prev[j - 1] && txt[j - 1] == ch;
                }
                pi += 1;
            }
        }
        prev = curr;
    }
    prev[t_len]
}

fn parse_char_class(pat: &[char], start: usize) -> (Option<(bool, Vec<char>)>, usize) {
    let mut i = start + 1;
    let mut negated = false;
    if i < pat.len() && matches!(pat[i], '!' | '^') {
        negated = true;
        i += 1;
    }
    let mut chars = Vec::new();
    while i < pat.len() && pat[i] != ']' {
        if i + 2 < pat.len() && pat[i + 1] == '-' && pat[i + 2] != ']' {
            for code in (pat[i] as u32)..=(pat[i + 2] as u32) {
                if let Some(c) = char::from_u32(code) {
                    chars.push(c);
                }
            }
            i += 3;
        } else {
            chars.push(pat[i]);
            i += 1;
        }
    }
    if i < pat.len() && pat[i] == ']' {
        (Some((negated, chars)), i + 1)
    } else {
        (None, start + 1)
    }
}

pub(crate) struct ExecOutput {
    pub(crate) code: Option<i32>,
    pub(crate) ok: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) truncated: bool,
}

/// Executes an allowed command directly (no shell) with minimal environment,
/// bounded stdout/stderr, and wall-clock timeout.
pub(crate) fn run_bounded_exec(
    cwd: &Path,
    permissions: &PluginPermissions,
    cmd: &str,
    args: &[String],
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput, String> {
    if cmd.is_empty() || cmd.contains('\0') {
        return Err("invalid command name".to_string());
    }
    if args.iter().any(|a| a.contains('\0')) {
        return Err("invalid command argument".to_string());
    }
    if !permissions.allowed_commands.is_empty()
        && !permissions
            .allowed_commands
            .iter()
            .any(|allowed| allowed == cmd)
    {
        return Err(format!("command '{cmd}' is not in allowed_commands"));
    }

    let mut command = Command::new(cmd);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();

    for key in safe_env_vars() {
        if let Ok(val) = std::env::var(key) {
            command.env(key, val);
        }
    }

    let mut child = command
        .spawn()
        .map_err(|e| format!("failed to spawn '{cmd}': {e}"))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || read_bounded(stdout_pipe, max_output_bytes));
    let stderr_reader = std::thread::spawn(move || read_bounded(stderr_pipe, max_output_bytes));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!("command '{cmd}' timed out"));
                }
                std::thread::sleep(EXEC_POLL_INTERVAL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("failed waiting for '{cmd}': {e}"));
            }
        }
    };

    let (stdout, out_trunc) = stdout_reader
        .join()
        .unwrap_or_else(|_| (String::new(), false));
    let (stderr, err_trunc) = stderr_reader
        .join()
        .unwrap_or_else(|_| (String::new(), false));

    let exit = status?;
    Ok(ExecOutput {
        code: exit.code(),
        ok: exit.success(),
        stdout,
        stderr,
        truncated: out_trunc || err_trunc,
    })
}

fn read_bounded<R: Read>(pipe: Option<R>, max_bytes: usize) -> (String, bool) {
    let Some(reader) = pipe else {
        return (String::new(), false);
    };
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    let _ = reader.take(limit).read_to_end(&mut buf);
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    (String::from_utf8_lossy(&buf).into_owned(), truncated)
}

#[cfg(not(windows))]
fn safe_env_vars() -> &'static [&'static str] {
    &["PATH", "HOME", "LANG", "LC_ALL", "TERM", "TMPDIR", "USER"]
}

#[cfg(windows)]
fn safe_env_vars() -> &'static [&'static str] {
    &[
        "PATH",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
    ]
}
