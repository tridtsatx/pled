//! Which part of Pled Harness each file on disk belongs to, derived from `Paths`.

use std::path::{Path, PathBuf};

use pled_harness_config::logging::rotated_path;
use pled_harness_config::{Paths, theme_dir};
use pled_harness_memory::global_db_path;

use crate::Inputs;

/// Children read from one directory, at most: a data, state or config dir holds a few
/// dozen entries; anything past this is not Pled Harness's doing.
const MAX_CHILDREN: usize = 2_000;

/// A part of Pled Harness's footprint, in the order the wire lists them
/// (`pled_harness_types::DISK_CATEGORY_IDS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cat {
    Program,
    Sessions,
    Images,
    Memory,
    Plugins,
    Skills,
    Cache,
    Logs,
    TaskOutput,
    Providers,
    State,
    Config,
    Other,
}

impl Cat {
    pub(crate) const ALL: [Cat; 13] = [
        Cat::Program,
        Cat::Sessions,
        Cat::Images,
        Cat::Memory,
        Cat::Plugins,
        Cat::Skills,
        Cat::Cache,
        Cat::Logs,
        Cat::TaskOutput,
        Cat::Providers,
        Cat::State,
        Cat::Config,
        Cat::Other,
    ];

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Cat::Program => "program",
            Cat::Sessions => "sessions",
            Cat::Images => "images",
            Cat::Memory => "memory",
            Cat::Plugins => "plugins",
            Cat::Skills => "skills",
            Cat::Cache => "cache",
            Cat::Logs => "logs",
            Cat::TaskOutput => "task_output",
            Cat::Providers => "providers",
            Cat::State => "state",
            Cat::Config => "config",
            Cat::Other => "other",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Cat::Program => "Program",
            Cat::Sessions => "Sessions and history",
            Cat::Images => "Images",
            Cat::Memory => "Memory",
            Cat::Plugins => "Plugins",
            Cat::Skills => "Skills",
            Cat::Cache => "Cache",
            Cat::Logs => "Logs",
            Cat::TaskOutput => "Task output",
            Cat::Providers => "Provider data",
            Cat::State => "State",
            Cat::Config => "Config",
            Cat::Other => "Other",
        }
    }
}

/// One subtree and the part it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Claim {
    pub cat: Cat,
    pub path: PathBuf,
    /// A safe action can delete all of it.
    pub reclaimable: bool,
}

fn claim(cat: Cat, path: PathBuf) -> Claim {
    Claim {
        cat,
        path,
        reclaimable: false,
    }
}

/// The binary a deleted-and-replaced exe still names: Linux reports `<path> (deleted)` for
/// a running binary an update renamed over, and the new file sits at `<path>`.
pub(crate) fn resolve_exe(exe: &Path) -> PathBuf {
    let text = exe.to_string_lossy();
    let live = text
        .strip_suffix(" (deleted)")
        .map_or_else(|| exe.to_path_buf(), PathBuf::from);
    std::fs::canonicalize(&live).unwrap_or(live)
}

/// Whether `child`'s file name starts with `file`'s: `memory.db` takes `memory.db-wal`.
fn sibling_of(child: &Path, file: &Path) -> bool {
    match (child.file_name(), file.file_name()) {
        (Some(child), Some(file)) => child
            .as_encoded_bytes()
            .starts_with(file.as_encoded_bytes()),
        _ => false,
    }
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .take(MAX_CHILDREN)
                .collect()
        })
        .unwrap_or_default()
}

fn config_dir(paths: &Paths) -> Option<&Path> {
    paths
        .config_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
}

/// A data dir entry: the store and its sidecars, the image store, a provider's folder;
/// anything else is "other".
fn data_claim(paths: &Paths, child: PathBuf) -> Claim {
    let cat = if sibling_of(&child, &paths.db_file()) {
        Cat::Sessions
    } else if child == paths.images_dir() {
        Cat::Images
    } else if child == paths.antigravity_dir() {
        Cat::Providers
    } else {
        Cat::Other
    };
    claim(cat, child)
}

/// A state dir entry: logs (the rotated copy is what "Delete old logs" removes), task and
/// tool output, prompt history; the rest (auth, update and telemetry state, prefs) is state.
fn state_claim(paths: &Paths, child: PathBuf) -> Claim {
    let logs = [paths.daemon_log(), paths.client_log(), paths.acp_log()];
    if logs.contains(&child) {
        return claim(Cat::Logs, child);
    }
    if logs.iter().any(|log| child == rotated_path(log)) {
        return Claim {
            reclaimable: true,
            ..claim(Cat::Logs, child)
        };
    }
    let cat = if child == paths.spool_dir() || child == paths.tool_output_dir() {
        Cat::TaskOutput
    } else if child == paths.history_file() {
        Cat::Sessions
    } else {
        Cat::State
    };
    claim(cat, child)
}

/// A config dir entry Pled Harness owns; `None` for everything else in there.
fn config_claim(paths: &Paths, dir: &Path, child: PathBuf) -> Option<Claim> {
    let cat = if sibling_of(&child, &paths.config_file)
        || child == paths.providers_file()
        || child == paths.keybindings_file()
        || child == theme_dir(paths)
        || child == paths.commands_dir()
        || child == paths.agents_dir()
    {
        Cat::Config
    } else if sibling_of(&child, &global_db_path(dir)) || sibling_of(&child, &paths.memory_file()) {
        Cat::Memory
    } else if child == paths.skills_dir() {
        Cat::Skills
    } else {
        return None;
    };
    Some(claim(cat, child))
}

/// Every subtree to measure, each owned by exactly one part: a path inside another claim
/// (a plugins dir under the cache, say) is dropped so no byte counts twice.
pub(crate) fn claims(inputs: &Inputs) -> Vec<Claim> {
    let paths = &inputs.paths;
    let mut all = Vec::new();
    if let Some(exe) = &inputs.exe {
        all.push(claim(Cat::Program, resolve_exe(exe)));
    }
    all.extend(
        children(&paths.data_dir)
            .into_iter()
            .map(|c| data_claim(paths, c)),
    );
    all.extend(
        children(&paths.state_dir)
            .into_iter()
            .map(|c| state_claim(paths, c)),
    );
    all.push(Claim {
        reclaimable: true,
        ..claim(Cat::Cache, paths.cache_dir.clone())
    });
    if let Some(dir) = config_dir(paths) {
        all.extend(
            children(dir)
                .into_iter()
                .filter_map(|c| config_claim(paths, dir, c)),
        );
    }
    if let Some(plugins) = &inputs.plugins_dir {
        all.push(claim(Cat::Plugins, plugins.clone()));
    }
    // Outermost first, so a nested claim finds its owner already kept.
    all.sort_by_key(|c| c.path.components().count());
    let mut kept: Vec<Claim> = Vec::with_capacity(all.len());
    for c in all {
        if !kept.iter().any(|k| c.path.starts_with(&k.path)) {
            kept.push(c);
        }
    }
    kept
}

/// The path shown for a part: where most of it lives.
pub(crate) fn display_path(cat: Cat, inputs: &Inputs) -> PathBuf {
    let paths = &inputs.paths;
    match cat {
        Cat::Program => inputs.exe.as_deref().map(resolve_exe).unwrap_or_default(),
        Cat::Sessions => paths.db_file(),
        Cat::Images => paths.images_dir(),
        Cat::Memory => global_db_path(config_dir(paths).unwrap_or(Path::new(""))),
        Cat::Plugins => inputs.plugins_dir.clone().unwrap_or_default(),
        Cat::Skills => paths.skills_dir(),
        Cat::Cache => paths.cache_dir.clone(),
        Cat::Logs => paths.daemon_log(),
        Cat::TaskOutput => paths.spool_dir(),
        Cat::Providers => paths.antigravity_dir(),
        Cat::State => paths.state_dir.clone(),
        Cat::Config => paths.config_file.clone(),
        Cat::Other => paths.data_dir.clone(),
    }
}
