//! Project instructions (`AGENTS.md`, `PLED.md` and the files the user adds, foreign-agent
//! rule files), the memory section and the git branch: the filesystem-backed inputs of
//! the dynamic system prompt.

use std::path::Path;

/// Size cap of ONE instruction file (head + tail), before the combined cap: a
/// single bloated file must not push every other file out of the prompt.
pub const INSTRUCTION_FILE_CAP_CHARS: usize = 16_000;

pub const DEFAULT_MEMORY_CAP_CHARS: usize = 8000;

/// Memory section of the system prompt, built from the global (`<config dir>/memory.db`)
/// and project (`<cwd>/.pled/memory.db`) stores: every pinned entry (20 per scope), a
/// one-line index (title + id) of the 10 most recently updated others per scope, and a
/// sentence pointing the model at `memory_recall` / `memory_write`. Capped at
/// `memory_cap_chars` (index lines are dropped first). Output is deterministic for an
/// unchanged store, which keeps the prompt prefix cache-friendly. Scopes without a
/// database (or a legacy `memory.md`, imported on first open) are skipped and nothing
/// is created on disk; `None` when there is nothing to show.
pub fn load_memory(
    cwd: &Path,
    home_config: Option<&Path>,
    memory_cap_chars: usize,
) -> Option<String> {
    if memory_cap_chars == 0 {
        return None;
    }
    let global_dir = home_config
        .map(Path::to_path_buf)
        .or_else(|| {
            pled_harness_config::Paths::discover()
                .memory_file()
                .parent()
                .map(Path::to_path_buf)
        })
        .unwrap_or_else(|| std::path::PathBuf::from(".pled"));
    let store = pled_harness_tools::builtin::memory::store_for_dirs(&global_dir, cwd);
    pled_harness_memory::render_prompt_section(&store.snapshot(), memory_cap_chars)
}

/// Which instruction files a prompt is built from. The default is what Pled Harness
/// reads out of the box: `AGENTS.md` and `PLED.md`, nothing written for another agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionSources {
    /// Bare file names (`[context] instruction_files`), read from the config directory
    /// and from `cwd` and each of its ancestors, in this order within a directory.
    pub names: Vec<String>,
    /// `[context] discover_foreign_instructions`: also the formats of other agents
    /// (`.cursor/rules`, `.clinerules`, Copilot, Windsurf, Gemini, Codex).
    pub foreign: bool,
}

impl Default for InstructionSources {
    fn default() -> Self {
        Self::from_config(&pled_harness_types::ContextConfig::default())
    }
}

impl InstructionSources {
    /// The config's list without what cannot be a file name here (a path), each name once.
    pub fn from_config(context: &pled_harness_types::ContextConfig) -> Self {
        let mut names: Vec<String> = Vec::new();
        for name in &context.instruction_files {
            if pled_harness_types::config::is_instruction_file_name(name) && !names.contains(name) {
                names.push(name.clone());
            }
        }
        Self {
            names,
            foreign: context.discover_foreign_instructions,
        }
    }
}

/// What reading the instruction files produced: the prompt text and the facts the
/// size warning and the file list need.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstructionScan {
    /// The instructions as the prompt holds them, the combined cap applied.
    pub text: Option<String>,
    pub files: Vec<pled_harness_types::InstructionFile>,
    /// The combined cap cut `text`.
    pub total_cut: bool,
}

/// Read the files `sources` names: first from `home_config`, then from the filesystem
/// root down to `cwd` (nearest directory last so it wins). Each file is prefixed with
/// `# <path>` and capped to [`INSTRUCTION_FILE_CAP_CHARS`]; the combined text is capped to
/// `cap_chars` (both head+tail). Foreign-agent files, when enabled, come after.
pub fn scan_instructions(
    cwd: &Path,
    home_config: Option<&Path>,
    cap_chars: usize,
    sources: &InstructionSources,
) -> InstructionScan {
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    let mut push = |path: std::path::PathBuf| {
        if path.is_file() && !paths.contains(&path) {
            paths.push(path);
        }
    };

    if let Some(home) = home_config {
        for name in &sources.names {
            push(home.join(name));
        }
    }
    let mut ancestors: Vec<&Path> = cwd.ancestors().collect();
    ancestors.reverse();
    for dir in ancestors {
        for name in &sources.names {
            push(dir.join(name));
        }
    }

    let mut combined = String::new();
    let mut files = Vec::new();
    for path in &paths {
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        let content = content.trim();
        if content.is_empty() {
            continue;
        }
        let capped = pled_harness_types::truncate_head_tail(content, INSTRUCTION_FILE_CAP_CHARS);
        files.push(pled_harness_types::InstructionFile {
            path: path.display().to_string(),
            tokens: pled_harness_types::estimate_tokens(&capped),
            cut: content.chars().count() > INSTRUCTION_FILE_CAP_CHARS,
        });
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(&format!("# {}\n\n{capped}", path.display()));
    }

    if sources.foreign {
        let mut foreign = pled_harness_import::instructions::discover_instructions(cwd);
        // A file already read by name (`GEMINI.md` listed in `instruction_files`) is not read twice.
        foreign.retain(|source| !paths.contains(&source.path));
        for source in foreign.iter().filter(|source| source.always_on) {
            files.push(pled_harness_types::InstructionFile {
                path: source.path.display().to_string(),
                tokens: pled_harness_types::estimate_tokens(&source.body),
                cut: false,
            });
        }
        let section = pled_harness_import::instructions::render_prompt_section(&foreign, cwd);
        if !section.is_empty() {
            if !combined.is_empty() {
                combined.push_str("\n\n");
            }
            combined.push_str(&section);
        }
    }

    if combined.is_empty() {
        return InstructionScan {
            text: None,
            files,
            total_cut: false,
        };
    }
    let total_cut = combined.chars().count() > cap_chars;
    InstructionScan {
        text: Some(pled_harness_types::truncate_head_tail(&combined, cap_chars)),
        files,
        total_cut,
    }
}

/// `load_instructions_with_options` with the default sources (`AGENTS.md`, `PLED.md`) and
/// the default memory cap: instructions, then the memory sections.
pub fn load_instructions(
    cwd: &Path,
    home_config: Option<&Path>,
    cap_chars: usize,
) -> Option<String> {
    load_instructions_with_memory(cwd, home_config, cap_chars, DEFAULT_MEMORY_CAP_CHARS)
}

/// [`load_instructions`] with an explicit memory cap.
pub fn load_instructions_with_memory(
    cwd: &Path,
    home_config: Option<&Path>,
    instructions_cap_chars: usize,
    memory_cap_chars: usize,
) -> Option<String> {
    load_instructions_with_options(
        cwd,
        home_config,
        instructions_cap_chars,
        memory_cap_chars,
        &InstructionSources::default(),
    )
}

/// Full variant: the files `sources` names (see [`scan_instructions`]) with the memory
/// sections appended.
pub fn load_instructions_with_options(
    cwd: &Path,
    home_config: Option<&Path>,
    instructions_cap_chars: usize,
    memory_cap_chars: usize,
    sources: &InstructionSources,
) -> Option<String> {
    let instructions = scan_instructions(cwd, home_config, instructions_cap_chars, sources).text;
    let memory = load_memory(cwd, home_config, memory_cap_chars);

    match (instructions, memory) {
        (Some(i), Some(m)) => Some(format!("{i}\n\n{m}")),
        (Some(i), None) => Some(i),
        (None, Some(m)) => Some(m),
        (None, None) => None,
    }
}

/// `git rev-parse --abbrev-ref HEAD` equivalent by reading `.git/HEAD` (no process).
pub fn git_branch(cwd: &Path) -> Option<String> {
    for dir in cwd.ancestors() {
        let git_entry = dir.join(".git");
        let head_file = if git_entry.is_dir() {
            git_entry.join("HEAD")
        } else if git_entry.is_file() {
            if let Ok(content) = std::fs::read_to_string(&git_entry) {
                let gitdir_path = content
                    .trim()
                    .strip_prefix("gitdir:")
                    .map(str::trim)
                    .map(|p| dir.join(p).join("HEAD"));
                match gitdir_path {
                    Some(p) if p.is_file() => p,
                    _ => continue,
                }
            } else {
                continue;
            }
        } else {
            continue;
        };

        if let Ok(head_content) = std::fs::read_to_string(&head_file) {
            let line = head_content.trim();
            if let Some(branch) = line
                .strip_prefix("ref: refs/heads/")
                .or_else(|| line.strip_prefix("ref: "))
            {
                return Some(branch.to_string());
            } else if !line.is_empty() {
                let hash_prefix = &line[..line.len().min(8)];
                return Some(hash_prefix.to_string());
            }
        }
    }
    None
}
