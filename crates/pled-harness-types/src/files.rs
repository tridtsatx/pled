//! Files and folders a user attaches to a message.
//!
//! The model gets a reference, never the content: one `<attachment …/>` line per file with
//! its path, name, size and type, and it reads what it needs with its own tools. A window
//! that drives a remote host cannot name a path on the host, so it first uploads the file
//! (`Request::UploadChunk`) and attaches the upload.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Files and folders one message may attach (the composer holds as many chips).
pub const MAX_FILES_PER_MESSAGE: usize = 16;

/// Raw bytes of one `UploadChunk`. Its base64 is 512 KiB: a few relay frames of at most
/// 64 KiB each, well under the 32 the host queues per device before it cuts a session off,
/// and the client waits for each reply before the next chunk, so one chunk is all that is
/// ever in flight.
pub const UPLOAD_CHUNK_BYTES: usize = 384 * 1024;
/// Base64 length cap of one `UploadChunk::data`.
pub const UPLOAD_CHUNK_BASE64_MAX: usize = UPLOAD_CHUNK_BYTES.div_ceil(3) * 4;
/// Largest file the host accepts as an upload.
pub const MAX_UPLOAD_BYTES: u64 = 100 * 1024 * 1024;
/// What the host keeps of uploads in total: past it the oldest go first.
pub const MAX_UPLOAD_STORE_BYTES: u64 = 1024 * 1024 * 1024;
/// Uploaded files the host keeps: past it the oldest go first.
pub const MAX_UPLOAD_STORE_FILES: usize = 2000;
/// Bytes of an uploaded file's name after the host's cleanup.
pub const UPLOAD_NAME_MAX_BYTES: usize = 200;

/// What an attached file is, as far as the model's tools are concerned. Decided from the
/// extension, else from a look at the first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// Plain text, source code, data: `read` shows it as lines.
    Text,
    Pdf,
    Docx,
    Pptx,
    /// A spreadsheet: `.xlsx`, `.xls`, `.ods`.
    Xlsx,
    Image,
    /// `.zip`, `.tar`, `.gz` and friends: a container, not something to read.
    Archive,
    /// Anything else with non-text bytes.
    Binary,
    Dir,
}

impl FileKind {
    /// The `type` of the reference line.
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Text => "text",
            FileKind::Pdf => "pdf",
            FileKind::Docx => "docx",
            FileKind::Pptx => "pptx",
            FileKind::Xlsx => "xlsx",
            FileKind::Image => "image",
            FileKind::Archive => "archive",
            FileKind::Binary => "binary",
            FileKind::Dir => "dir",
        }
    }

    /// The kind a file name's extension settles. `None` for any other extension: whether it
    /// is text or binary is for a look at the content.
    pub fn from_name(name: &str) -> Option<FileKind> {
        let (_, ext) = name.rsplit_once('.')?;
        let kind = match ext.to_ascii_lowercase().as_str() {
            "pdf" => FileKind::Pdf,
            "docx" => FileKind::Docx,
            "pptx" => FileKind::Pptx,
            "xlsx" | "xls" | "ods" => FileKind::Xlsx,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "heic"
            | "avif" => FileKind::Image,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" => FileKind::Archive,
            _ => return None,
        };
        Some(kind)
    }
}

/// One attached file or folder as the daemon resolved it: what the model's reference line
/// says and what the transcript shows as a chip. Stored with the user message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    /// Where the model reads it: absolute, on the daemon's machine (for an upload, inside
    /// the host's upload store).
    pub path: String,
    /// The file's own name.
    pub name: String,
    /// Bytes; 0 for a folder.
    #[serde(default)]
    pub size: u64,
    pub kind: FileKind,
}

impl FileRef {
    /// The line the model reads: `<attachment path="…" name="…" size="2.1 MB" type="pdf"/>`.
    /// A folder has no size. Attribute values are escaped, so no name can end the tag or
    /// start another line.
    pub fn reference_line(&self) -> String {
        let path = escape_attr(&self.path);
        let name = escape_attr(&self.name);
        let kind = self.kind.as_str();
        if self.kind == FileKind::Dir {
            return format!("<attachment path=\"{path}\" name=\"{name}\" type=\"{kind}\"/>");
        }
        let size = crate::format_bytes(usize::try_from(self.size).unwrap_or(usize::MAX));
        format!("<attachment path=\"{path}\" name=\"{name}\" size=\"{size}\" type=\"{kind}\"/>")
    }
}

/// The reference lines of `files`, one per line; empty for none.
pub fn reference_block(files: &[FileRef]) -> String {
    files
        .iter()
        .map(FileRef::reference_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` as the model reads a message with attachments: the text, then the reference lines
/// of `files` after a blank line (the lines alone when there is no text).
pub fn with_reference_block(mut text: String, files: &[FileRef]) -> String {
    if files.is_empty() {
        return text;
    }
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(&reference_block(files));
    text
}

/// What [`with_reference_block`] was given: `text` without the lines it appended for `files`
/// (unchanged when it does not end with them).
pub fn strip_reference_block<'a>(text: &'a str, files: &[FileRef]) -> &'a str {
    if files.is_empty() {
        return text;
    }
    let block = reference_block(files);
    match text.strip_suffix(block.as_str()) {
        Some(rest) => rest.strip_suffix("\n\n").unwrap_or(rest),
        None => text,
    }
}

/// `raw` as an XML attribute value: the markup characters and every control character
/// (a file name may hold a newline) become character references.
pub fn escape_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() => out.push_str(&format!("&#{};", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// A file the client attaches to `Request::UserMessage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileAttachment {
    /// A file or folder on the daemon's own machine (a window of the local daemon). Refused
    /// from a paired device: its paths mean nothing on the host.
    Path { path: String },
    /// A file this client uploaded (`Request::UploadChunk`): the hash it was uploaded under
    /// and the name it was given.
    Upload { hash: String, name: String },
}

/// Answer to `Request::UploadChunk`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadProgress {
    /// Bytes of the file the host holds so far.
    pub received: u64,
    /// The whole file is stored and its hash matched: attach it as `FileAttachment::Upload`
    /// under the same hash and name.
    pub done: bool,
}

/// Whether `path` is one of `roots` or inside one (folders attached to a session). Compared
/// as the filesystem does: on Windows case and separators do not matter.
pub fn path_in_roots(path: &Path, roots: &[String], windows: bool) -> bool {
    let key = crate::path_key_of(path, windows);
    roots
        .iter()
        .any(|root| key.starts_with(crate::path_key_of(Path::new(root), windows)))
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod files_tests;
