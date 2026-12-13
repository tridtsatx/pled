//! Non-text tool results (`pled mcp call`): images, audio and embedded
//! resources go to files in the session's tmp dir and the command prints the
//! paths, so the model never receives base64 and a bash pipeline can use them.
//!
//! Bounds: a call keeps at most [`MAX_BLOBS_PER_CALL`] blobs of at most
//! [`MAX_BLOB_ENCODED_BYTES`] each; the directory holds at most
//! [`MAX_STORE_FILES`] files / [`MAX_STORE_BYTES`] bytes, the oldest files are
//! deleted first. The directory belongs to the session (removed with its tmp
//! dir); nothing here outlives it.

#[cfg(test)]
#[path = "blobs_tests.rs"]
mod blobs_tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use serde_json::Value;

use crate::{BlobPayload, McpBlob, McpError, sanitize_name_part};

pub const MAX_BLOBS_PER_CALL: usize = 16;
/// Encoded size of one blob; about 12 MiB decoded.
pub const MAX_BLOB_ENCODED_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_STORE_FILES: usize = 64;
pub const MAX_STORE_BYTES: u64 = 64 * 1024 * 1024;

/// The blob in one non-text content block. `Ok(None)`: the block has nothing
/// to store (a resource link). `Err(note)`: it was dropped, and why.
pub(crate) fn blob_of(block: &Value, kept: usize) -> Result<Option<McpBlob>, String> {
    let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
    let (mime, uri, payload) = match kind {
        "image" | "audio" => {
            let Some(data) = block.get("data").and_then(Value::as_str) else {
                return Ok(None);
            };
            (
                mime_of(block, "application/octet-stream"),
                None,
                BlobPayload::Base64(data.to_string()),
            )
        }
        "resource" => {
            let Some(res) = block.get("resource") else {
                return Ok(None);
            };
            let uri = res.get("uri").and_then(Value::as_str).map(str::to_string);
            if let Some(text) = res.get("text").and_then(Value::as_str) {
                (
                    mime_of(res, "text/plain"),
                    uri,
                    BlobPayload::Text(text.to_string()),
                )
            } else if let Some(blob) = res.get("blob").and_then(Value::as_str) {
                (
                    mime_of(res, "application/octet-stream"),
                    uri,
                    BlobPayload::Base64(blob.to_string()),
                )
            } else {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    };
    let size = match &payload {
        BlobPayload::Text(t) => t.len(),
        BlobPayload::Base64(b) => b.len(),
    };
    if kept >= MAX_BLOBS_PER_CALL {
        return Err(format!(
            "[{kind} omitted: more than {MAX_BLOBS_PER_CALL} attachments]"
        ));
    }
    if size > MAX_BLOB_ENCODED_BYTES {
        return Err(format!(
            "[{kind} omitted: {} MiB exceeds the {} MiB limit]",
            size / (1024 * 1024),
            MAX_BLOB_ENCODED_BYTES / (1024 * 1024)
        ));
    }
    Ok(Some(McpBlob {
        kind: kind.to_string(),
        mime,
        uri,
        payload,
    }))
}

fn mime_of(value: &Value, fallback: &str) -> String {
    value
        .get("mimeType")
        .or_else(|| value.get("mime_type"))
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty() && m.len() <= 100)
        .unwrap_or(fallback)
        .to_string()
}

/// File extension for a MIME type; `bin` when unknown.
pub fn extension_for(mime: &str) -> &'static str {
    let base = mime.split(';').next().unwrap_or("").trim();
    match base {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/ogg" => "ogg",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "text/html" => "html",
        "text/csv" => "csv",
        _ => "bin",
    }
}

/// A file written by [`BlobStore::save`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBlob {
    pub path: PathBuf,
    pub bytes: u64,
    pub mime: String,
}

/// One session's directory of tool-result files.
pub struct BlobStore {
    dir: PathBuf,
}

static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

impl BlobStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Write `blob`, after making room under the directory caps.
    pub fn save(&self, label: &str, blob: &McpBlob) -> Result<SavedBlob, McpError> {
        let bytes = match &blob.payload {
            BlobPayload::Text(text) => text.clone().into_bytes(),
            BlobPayload::Base64(data) => base64::engine::general_purpose::STANDARD
                .decode(data.trim())
                .map_err(|e| McpError::Protocol(format!("invalid base64 in {}: {e}", blob.kind)))?,
        };
        self.write(label, extension_for(&blob.mime), &blob.mime, &bytes)
    }

    /// Write `text` as `<label>-<n>.txt` (an output too long for the reply).
    pub fn save_text(&self, label: &str, text: &str) -> Result<SavedBlob, McpError> {
        self.write(label, "txt", "text/plain", text.as_bytes())
    }

    fn write(
        &self,
        label: &str,
        extension: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<SavedBlob, McpError> {
        if self.dir.as_os_str().is_empty() {
            return Err(McpError::Io(std::io::Error::other(
                "the session has no tmp dir to write to",
            )));
        }
        make_private_dir(&self.dir)?;
        self.make_room(bytes.len() as u64)?;
        let label: String = sanitize_name_part(label).chars().take(60).collect();
        // A file of an earlier daemon run may hold the name; the counter restarts.
        for _ in 0..8 {
            let n = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
            let path = self.dir.join(format!("{label}-{n}.{extension}"));
            match write_private(&path, bytes) {
                Ok(()) => {
                    return Ok(SavedBlob {
                        path,
                        bytes: bytes.len() as u64,
                        mime: mime.to_string(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(McpError::Io(std::io::Error::from(
            std::io::ErrorKind::AlreadyExists,
        )))
    }

    /// Delete the oldest files until one more of `incoming` bytes fits.
    fn make_room(&self, incoming: u64) -> Result<(), McpError> {
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_file() {
                let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                files.push((modified, meta.len(), entry.path()));
            }
        }
        files.sort();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        let mut count = files.len();
        for (_, len, path) in files {
            if count < MAX_STORE_FILES && total + incoming <= MAX_STORE_BYTES {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
                count -= 1;
            }
        }
        Ok(())
    }
}

fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)?.write_all(bytes)
}
