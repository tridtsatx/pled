//! Bounded bash history and filesystem candidates for the GUI composer.

use std::collections::VecDeque;
use std::path::Path;

#[cfg(test)]
#[path = "complete_tests.rs"]
mod complete_tests;

/// Maximum entries kept in bash history buffer.
/// FIFO eviction: when history reaches 500, oldest entries are dropped.
pub const BASH_HISTORY_CAP: usize = 500;

/// Maximum completion candidates returned to avoid unbounded memory/UI layout.
pub const MAX_COMPLETIONS: usize = 50;

/// Record a command in the bounded bash history.
pub fn record_history(history: &mut VecDeque<String>, cmd: &str) {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    // Distinct entries: a repeat moves to the newest position.
    history.retain(|h| h != trimmed);
    history.push_back(trimmed.to_string());
    while history.len() > BASH_HISTORY_CAP {
        history.pop_front();
    }
}

/// Find filesystem completion candidates relative to `cwd`.
pub fn complete_filesystem(token: &str, cwd: &Path) -> Vec<String> {
    let mut candidates = Vec::new();

    let (dir_part, file_prefix) = split_dir(token);
    let target_dir = if dir_part.is_empty() {
        cwd.to_path_buf()
    } else {
        // `/x` is absolute everywhere, Windows included; `C:\x` is absolute by itself.
        let typed = Path::new(dir_part);
        let rooted = dir_part.starts_with('/') || typed.is_absolute();
        if rooted {
            typed.to_path_buf()
        } else {
            cwd.join(dir_part)
        }
    };

    let read_dir = match std::fs::read_dir(&target_dir) {
        Ok(rd) => rd,
        Err(_) => return candidates,
    };

    let mut entries: Vec<(String, bool)> = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Skip hidden files unless prefix explicitly starts with '.'
        if name.starts_with('.') && !file_prefix.starts_with('.') {
            continue;
        }
        if name.starts_with(file_prefix) {
            let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            entries.push((name, is_dir));
        }
    }

    // Sort: directories first or alphabetical
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, is_dir) in entries {
        let suffix = if is_dir { "/" } else { "" };
        candidates.push(format!("{dir_part}{name}{suffix}"));
        if candidates.len() >= MAX_COMPLETIONS {
            break;
        }
    }

    candidates
}

/// The typed token as `(directory part including its last separator, file prefix)`. Both
/// separators count, so `C:/x`, `C:\x` and `dir\fi` complete on Windows.
fn split_dir(token: &str) -> (&str, &str) {
    match token.rfind(['/', '\\']) {
        Some(idx) => (&token[..=idx], &token[idx + 1..]),
        None => ("", token),
    }
}
