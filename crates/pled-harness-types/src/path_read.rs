//! Files the conversation names (`pled://file/<path>` links, paths in the text), looked at through the
//! daemon so a window driving a remote host sees the host's files: `Request::StatPaths` (which
//! of these exist, and what they are) and `Request::ReadPath` (one bounded page of a file, or
//! the first entries of a folder). The daemon decides which paths it serves; see
//! `pled-harness-core`'s `path_read`.

use serde::{Deserialize, Serialize};

/// The link the agent writes for a file it hands over: `pled://file/<path>` (the path absolute
/// or relative to the session's cwd). `pled://` is typed by its first segment: `docs/<page>`,
/// `pair/<code>` and `file/<path>`.
pub const FILE_LINK_PREFIX: &str = "pled://file/";

/// Paths one `StatPaths` may ask about.
pub const MAX_STAT_PATHS: usize = 64;
/// Entries of a folder one `ReadPath` lists (folders first, then by name).
pub const MAX_DIR_ENTRIES: usize = 500;
/// Entries a stat counts in a folder; a fuller one reports this many and `entries_capped`.
pub const MAX_COUNTED_ENTRIES: u32 = 10_000;

/// What a served path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    File,
    Dir,
}

/// One existing, served path of a `StatPaths`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathStat {
    /// The path as it was asked.
    pub asked: String,
    /// Where it resolved: absolute, symlinks followed.
    pub path: String,
    pub kind: PathKind,
    /// Size of a file; 0 for a folder.
    #[serde(default)]
    pub bytes: u64,
    /// Entries of a folder, counted up to [`MAX_COUNTED_ENTRIES`].
    #[serde(default)]
    pub entries: u32,
    #[serde(default)]
    pub entries_capped: bool,
}

/// One entry of a listed folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    #[serde(default)]
    pub dir: bool,
    #[serde(default)]
    pub bytes: u64,
}

/// Answer to `Request::ReadPath`: a page of a file (`offset`, `next`, `text`, as a
/// `ToolOutputPage` pages a call's output) or a folder's first entries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathPage {
    /// The path as it was asked (what the client matches the reply on).
    pub asked: String,
    /// Where it resolved: absolute, symlinks followed.
    pub path: String,
    pub kind: PathKind,
    /// Offset of the first byte of `text`.
    #[serde(default)]
    pub offset: u64,
    /// Where the next page starts; `None` when this page ends the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    /// Size of the file; 0 for a folder.
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub text: String,
    /// The file holds NUL bytes or was read as an image: `text` is empty.
    #[serde(default)]
    pub binary: bool,
    /// Only for `ReadPath.image`: standard base64 of a PNG/JPEG preview, at most
    /// 5 MiB before encoding so the reply fits the 8 MiB NDJSON line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_base64: Option<String>,
    /// A folder's entries, at most [`MAX_DIR_ENTRIES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<DirEntry>,
    /// The folder holds more entries than `entries`.
    #[serde(default)]
    pub more_entries: bool,
}

/// Whether a folder listing sorts names case-insensitively: NTFS keeps the case
/// a file was created with but matches any, so `README` and `a.rs` interleave.
pub fn dir_names_fold_case() -> bool {
    cfg!(windows)
}
