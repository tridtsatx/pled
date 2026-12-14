//! Files touched in the current conversation.

use std::collections::HashSet;

use pled_harness_types::{CallId, DiffStat};

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;

pub const MAX_FILES: usize = 500;

/// Bitflags for operations performed on a file: Read, Write, Edit, Search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileKinds(pub u8);

impl FileKinds {
    pub const READ: u8 = 1 << 0;
    pub const WRITE: u8 = 1 << 1;
    pub const EDIT: u8 = 1 << 2;
    pub const SEARCH: u8 = 1 << 3;

    pub fn new() -> Self {
        Self(0)
    }

    pub fn add(&mut self, flag: u8) {
        self.0 |= flag;
    }

    pub fn contains(&self, flag: u8) -> bool {
        (self.0 & flag) != 0
    }

    pub fn has_read(&self) -> bool {
        self.contains(Self::READ)
    }

    pub fn has_write(&self) -> bool {
        self.contains(Self::WRITE)
    }

    pub fn has_edit(&self) -> bool {
        self.contains(Self::EDIT)
    }

    pub fn has_search(&self) -> bool {
        self.contains(Self::SEARCH)
    }
}

/// One row in the files table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub path: String,
    pub kinds: FileKinds,
    /// Distinct tool calls that touched the file.
    pub count: u32,
    pub last_ts_ms: u64,
    /// `ToolCall.diff` sums folded in by [`FilesState::apply_diff`] — the
    /// `+A −R` of the row and its directory aggregate.
    pub added: u32,
    pub removed: u32,
    /// Any modifying call carried a `DiffStat` — gates the `created` heuristic
    /// and the stats tail.
    pub has_diff: bool,
    /// The first observed write/edit diff had only additions — the file did
    /// not exist before this session (a `git status` `New` wins when present).
    pub created: bool,
    /// CallIds already folded into `added`/`removed` — an `ItemUpdated` can
    /// repeat a completed call, and stats must not double-count.
    diff_calls: HashSet<CallId>,
    /// CallIds already counted in `count`: core announces one call several
    /// times (`ItemAdded` is an upsert — on stream start, then with its title).
    calls: HashSet<CallId>,
}

/// State tracking files touched by tools during the session.
#[derive(Clone, Debug, Default)]
pub struct FilesState {
    pub rows: Vec<FileRow>,
    /// The path a `file_diff` job is currently producing.
    pub diff_in_flight: Option<String>,
}

impl FilesState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn forget_rows(&mut self) {
        self.rows.clear();
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Fold one finished call's `DiffStat` into its rows — `ItemUpdated`
    /// carries it, and so does the attach snapshot. Deduped per call id: the
    /// same completed item can be reported more than once. A file without a
    /// row gets one here: a multi-file call's `ItemAdded` names none of its
    /// files (nor does a streamed call's, titled by the bare tool name), and
    /// the finished write is what proves the file was touched. A multi-file
    /// call lists its files without a stat: its `DiffStat` is the sum over all
    /// of them, and given to each it would count every change once per file.
    pub fn apply_diff(
        &mut self,
        tool_name: &str,
        input: &serde_json::Value,
        call_id: &CallId,
        diff: DiffStat,
        ts_ms: u64,
    ) {
        if tool_name.contains("__")
            || !matches!(
                tool_name,
                "write_file" | "write" | "edit_file" | "edit" | "apply_patch" | "multi_edit"
            )
        {
            return;
        }
        let paths: Vec<String> = extract_paths(input)
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        let whole = paths.len() == 1;
        for path in paths {
            if !self.rows.iter().any(|r| r.path == path) {
                self.observe_tool_item(
                    tool_name,
                    &serde_json::json!({ "path": path }),
                    call_id,
                    ts_ms,
                );
            }
            let Some(row) = self.rows.iter_mut().find(|r| r.path == path) else {
                continue;
            };
            if !row.diff_calls.insert(call_id.clone()) {
                continue;
            }
            row.last_ts_ms = row.last_ts_ms.max(ts_ms);
            if whole {
                row.added = row.added.saturating_add(diff.added);
                row.removed = row.removed.saturating_add(diff.removed);
                if !row.has_diff && diff.added > 0 && diff.removed == 0 {
                    row.created = true;
                }
                row.has_diff = true;
            }
        }
    }

    /// Observe a tool item call and update tracked files.
    /// MCP tools (containing `__`) are ignored.
    /// Tool names:
    /// - `read_file` / `read` -> R
    /// - `write_file` / `write` -> W
    /// - `edit_file` / `edit` / `apply_patch` / `multi_edit` -> E
    /// - `grep` / `glob` / `search` / `ls` -> S
    /// Repeated announcements of one call (same `call_id`) count once.
    pub fn observe_tool_item(
        &mut self,
        tool_name: &str,
        input: &serde_json::Value,
        call_id: &CallId,
        ts_ms: u64,
    ) {
        if tool_name.contains("__") {
            return;
        }

        let kind_flag = match tool_name {
            "read_file" | "read" => FileKinds::READ,
            "write_file" | "write" => FileKinds::WRITE,
            "edit_file" | "edit" | "apply_patch" | "multi_edit" => FileKinds::EDIT,
            "grep" | "glob" | "search" | "ls" => FileKinds::SEARCH,
            _ => return,
        };

        let paths = extract_paths(input);
        for path in paths {
            if path.is_empty() {
                continue;
            }
            if let Some(row) = self.rows.iter_mut().find(|r| r.path == path) {
                row.kinds.add(kind_flag);
                if row.calls.insert(call_id.clone()) {
                    row.count = row.count.saturating_add(1);
                }
                row.last_ts_ms = row.last_ts_ms.max(ts_ms);
            } else {
                let mut kinds = FileKinds::new();
                kinds.add(kind_flag);
                self.rows.push(FileRow {
                    path,
                    kinds,
                    count: 1,
                    last_ts_ms: ts_ms,
                    added: 0,
                    removed: 0,
                    has_diff: false,
                    created: false,
                    diff_calls: HashSet::new(),
                    calls: HashSet::from([call_id.clone()]),
                });
                self.enforce_cap();
            }
        }
    }

    fn enforce_cap(&mut self) {
        while self.rows.len() > MAX_FILES {
            if let Some((min_idx, _)) = self
                .rows
                .iter()
                .enumerate()
                .min_by_key(|(_, r)| r.last_ts_ms)
            {
                self.rows.remove(min_idx);
            } else {
                break;
            }
        }
    }
}

/// The path argument a `ToolCall`'s title carries (`Write src/x.rs` →
/// `src/x.rs`) — the transcript keeps no structured input, so both the
/// live-event path and the attach snapshot extract it the same way here.
pub fn title_path_arg<'a>(name: &str, title: &'a str) -> &'a str {
    title
        .strip_prefix(name)
        .map(str::trim_start)
        .unwrap_or_else(|| {
            title
                .split_once(' ')
                .map(|(_, r)| r.trim())
                .unwrap_or(title)
        })
}

/// The files a tool-call title names, as the input [`FilesState::observe_tool_item`]
/// and [`FilesState::apply_diff`] read: `{"path": arg}`, or `{"paths": [...]}`
/// for the multi-file subject `N files (a, b)` that `edit` and `multi_edit`
/// title a multi-file call with (`files_subject` in `pled-harness-tools`). A glob
/// (`edit` with `files`, before it ran) names no file.
pub fn title_input(name: &str, title: &str) -> serde_json::Value {
    let arg = title_path_arg(name, title);
    if let Some(paths) = subject_paths(arg) {
        return serde_json::json!({ "paths": paths });
    }
    if arg.contains(['*', '?']) {
        return serde_json::json!({});
    }
    serde_json::json!({ "path": arg })
}

/// `3 files (a, b, c)` → the three paths; `None` when `arg` is no multi-file
/// subject. The summed-up form past eight files (`…, +N more; set …`) does not
/// name every file and yields none. ponytail: a path containing `, ` breaks the
/// count check and the call shows no rows; carry structured paths on the wire
/// if that bites.
fn subject_paths(arg: &str) -> Option<Vec<&str>> {
    let (count, rest) = arg.split_once(" files (")?;
    let count: usize = count.parse().ok()?;
    let list = rest.strip_suffix(')')?;
    if count < 2 {
        return None;
    }
    let paths: Vec<&str> = list.split(", ").collect();
    let complete = paths.len() == count && !paths.iter().any(|p| p.is_empty());
    Some(if complete { paths } else { Vec::new() })
}

/// `read` serves Pled Harness's built-in docs at `pled://docs/<name>` (`pled_harness_tools::docs`):
/// they are not workspace files, so they get no row.
const DOCS_SCHEME: &str = "pled://docs";

fn extract_paths(input: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(obj) = input.as_object() else {
        return out;
    };

    for key in ["path", "file_path", "dir"] {
        if let Some(val) = obj.get(key)
            && let Some(s) = val.as_str()
            && !s.is_empty()
        {
            out.push(s.to_string());
        }
    }

    if let Some(val) = obj.get("paths") {
        if let Some(arr) = val.as_array() {
            for item in arr {
                if let Some(s) = item.as_str()
                    && !s.is_empty()
                {
                    out.push(s.to_string());
                }
            }
        } else if let Some(s) = val.as_str()
            && !s.is_empty()
        {
            out.push(s.to_string());
        }
    }

    out.retain(|p| !p.starts_with(DOCS_SCHEME));
    out
}
