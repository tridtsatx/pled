//! The files a tool call names, for guards (plugin `PreToolCall` hooks and the
//! user's `[hooks]`) that must not need each tool's argument shape.
//!
//! Complete by design: a guard that checks `paths` must see every path the call
//! names, so nothing is cut — the input is already bounded by what the model may
//! send (the streamed-argument cap) and the walk is iterative, so no nesting
//! depth can overflow it.

use std::path::{Component, Path, PathBuf};

use pled_harness_types::paths::{path_key, resolve_model_path};
use serde_json::Value;

/// The files a tool call names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallTargets {
    /// Absolute and lexically normalized against the call's working directory
    /// (`.` and `..` resolved, symlinks not), each once; a key's own paths come
    /// before those of the objects nested under it.
    pub paths: Vec<String>,
    /// `files` globs (an `edit` across files), as written: their files are only
    /// known once the call runs.
    pub globs: Vec<String>,
}

/// Every file `input` names: string values of `path` / `file_path`, the items of
/// `paths`, and the same keys inside nested objects and arrays at any depth
/// (`multi_edit`'s `files[].path`, `batch`'s ops). A string `files` is the glob
/// of an `edit` across files. Relative paths are taken against `cwd`.
pub fn call_targets(input: &Value, cwd: &Path) -> CallTargets {
    let mut targets = CallTargets::default();
    let mut seen = std::collections::HashSet::new();
    let mut push = |path: &str, targets: &mut CallTargets| {
        if path.is_empty() {
            return;
        }
        let path = absolute(path, cwd).to_string_lossy().into_owned();
        // One file is one entry whatever its spelling (on Windows case and
        // separators do not tell two files apart); the first spelling is kept.
        if seen.insert(path_key(&path, cfg!(windows)).into_owned()) {
            targets.paths.push(path);
        }
    };
    let mut pending: Vec<&Value> = vec![input];
    while let Some(value) = pending.pop() {
        match value {
            Value::Object(map) => {
                let mut nested = Vec::new();
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("path" | "file_path" | "paths", Value::String(path)) => {
                            push(path, &mut targets)
                        }
                        ("paths", Value::Array(items)) => {
                            for path in items.iter().filter_map(Value::as_str) {
                                push(path, &mut targets);
                            }
                        }
                        ("files", Value::String(glob)) if !glob.is_empty() => {
                            if !targets.globs.contains(glob) {
                                targets.globs.push(glob.clone());
                            }
                        }
                        (_, Value::Object(_) | Value::Array(_)) => nested.push(value),
                        _ => {}
                    }
                }
                // Reversed so they come off the stack in their own order.
                pending.extend(nested.into_iter().rev());
            }
            Value::Array(items) => pending.extend(items.iter().rev()),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    targets
}

/// `path` as the model wrote it (`/` or `\` separators, `C:/x`, MSYS `/c/x`)
/// against `cwd`, with `.` dropped and `..` taken off lexically (at the root it
/// stays the root). A rooted path without a drive (`/x` on Windows) keeps
/// `cwd`'s drive, as the OS reads it.
fn absolute(path: &str, cwd: &Path) -> PathBuf {
    let joined = cwd.join(resolve_model_path(cwd, path, cfg!(windows)));
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(component.as_os_str())
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "targets_tests.rs"]
mod targets_tests;
