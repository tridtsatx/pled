//! Names close to a command that was not found: the shell's builtins, functions and
//! aliases, and the programs on `PATH` (`python3` → `python`, `gerp` → `grep`).

use std::collections::BTreeSet;

use brush_core::Shell;
use brush_core::extensions::ShellExtensions;

#[cfg(test)]
#[path = "suggest_tests.rs"]
mod suggest_tests;

/// At most this many names are suggested.
const MAX_SUGGESTIONS: usize = 3;
/// Directory entries looked at on `PATH`, all directories together.
const MAX_PATH_ENTRIES: usize = 20_000;

/// Up to [`MAX_SUGGESTIONS`] names a few edits from `name`, closest first.
pub(crate) fn similar_commands(shell: &Shell<impl ShellExtensions>, name: &str) -> Vec<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    names.extend(shell.builtins().iter().map(|(n, _)| n.to_string()));
    names.extend(shell.funcs().iter().map(|(n, _)| n.clone()));
    names.extend(shell.aliases().keys().cloned());
    if let Some(path) = shell.env_str("PATH") {
        names.extend(path_programs(&path));
    }
    closest(name, names)
}

/// The names in `candidates` within a few edits of `name` (fewer for short names), closest
/// first, then alphabetically.
pub(crate) fn closest(name: &str, candidates: impl IntoIterator<Item = String>) -> Vec<String> {
    let budget = (name.chars().count() / 3).clamp(1, 2);
    let mut found: Vec<(usize, String)> = candidates
        .into_iter()
        .filter(|candidate| candidate != name)
        .filter_map(|candidate| {
            let distance = edit_distance(name, &candidate);
            (distance <= budget).then_some((distance, candidate))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(_, n)| n)
        .collect()
}

/// Program names in the directories of `path`: on Windows, files with an executable
/// extension (`PATHEXT`), without it; elsewhere every file.
fn path_programs(path: &str) -> Vec<String> {
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
            .split(';')
            .map(|ext| ext.trim_start_matches('.').to_ascii_lowercase())
            .filter(|ext| !ext.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let mut programs = Vec::new();
    let mut seen = 0;
    for dir in std::env::split_paths(path) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_PATH_ENTRIES {
                return programs;
            }
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            if extensions.is_empty() {
                programs.push(file_name.to_string());
            } else if let Some((stem, ext)) = file_name.rsplit_once('.')
                && extensions.contains(&ext.to_ascii_lowercase())
            {
                programs.push(stem.to_string());
            }
        }
    }
    programs
}

/// Edits from `a` to `b` over characters: insertions, deletions, substitutions and swaps of
/// neighbours (optimal string alignment), so `gerp` is one edit from `grep`.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let width = b.len() + 1;
    let mut d: Vec<usize> = vec![0; (a.len() + 1) * width];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i * width + j] = if i == 0 || j == 0 {
                i + j
            } else {
                let cost = usize::from(a[i - 1] != b[j - 1]);
                let mut best = (d[(i - 1) * width + j] + 1)
                    .min(d[i * width + j - 1] + 1)
                    .min(d[(i - 1) * width + j - 1] + cost);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(d[(i - 2) * width + j - 2] + 1);
                }
                best
            };
        }
    }
    d[a.len() * width + b.len()]
}
