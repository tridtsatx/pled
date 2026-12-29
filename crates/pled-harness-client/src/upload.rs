//! Sending a file to the host the daemon runs on, so a message can attach it.
//!
//! A window that drives a remote host cannot name a path there: the file's bytes go over the
//! connection first (`Request::UploadChunk`, one chunk at a time, the next only after the
//! host's reply, so a relay never queues more than one chunk) and the message then attaches
//! the stored copy (`FileAttachment::Upload`). The hash is computed in a first pass, so a
//! file the host already holds costs one chunk, not the whole transfer; the host checks the
//! hash again when the last chunk lands.

use std::future::Future;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use pled_harness_types::{MAX_UPLOAD_BYTES, Reply, Request, UPLOAD_CHUNK_BYTES};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;

use crate::{Client, ClientError};

#[cfg(test)]
#[path = "upload_tests.rs"]
mod upload_tests;

/// Read granularity of the hashing pass.
const HASH_BLOCK: usize = 64 * 1024;

/// A file the host now holds: attach it as `FileAttachment::Upload { hash, name }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadedFile {
    /// Lowercase hex SHA-256 of the content.
    pub hash: String,
    /// The file's name; the host keeps it (cleaned) beside the hash.
    pub name: String,
    pub size: u64,
}

impl Client {
    /// Uploads the file at `path` (at most [`MAX_UPLOAD_BYTES`]; a folder cannot be
    /// uploaded). Needs no session. A refusal by the host (a limit, a failed hash check)
    /// is `ClientError::Daemon` with its reason.
    pub async fn upload_file(&self, path: &Path) -> Result<UploadedFile, ClientError> {
        upload_with(path, |request| self.request(request)).await
    }

    /// Uploads in-memory `bytes` under `name` (at most [`MAX_UPLOAD_BYTES`]) via
    /// `Request::UploadChunk`. Works identically for local and remote daemons and
    /// needs no session. A refusal by the host is `ClientError::Daemon` with its reason.
    pub async fn upload_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<UploadedFile, ClientError> {
        upload_bytes_with(name, bytes, |request| self.request(request)).await
    }
}

/// The upload loop over any way of sending a request and getting its reply.
pub(crate) async fn upload_with<F, Fut>(
    path: &Path,
    mut send: F,
) -> Result<UploadedFile, ClientError>
where
    F: FnMut(Request) -> Fut,
    Fut: Future<Output = Result<Reply, ClientError>>,
{
    let meta = tokio::fs::metadata(path).await?;
    if !meta.is_file() {
        return Err(invalid(format!(
            "{} is not a file: only files can be sent to a remote host",
            path.display()
        )));
    }
    let size = meta.len();
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    check_size(&name, size, MAX_UPLOAD_BYTES)?;
    let hash = hash_file(path.to_path_buf()).await?;

    let mut file = tokio::fs::File::open(path).await?;
    let mut chunk = vec![0u8; UPLOAD_CHUNK_BYTES];
    let mut offset = 0u64;
    // The host names the upload in its first reply; every later piece carries that id, so
    // another window sending the same file never starts this transfer over.
    let mut upload: Option<String> = None;
    loop {
        let filled = fill(&mut file, &mut chunk).await?;
        let reply = send_chunk(
            &mut send,
            &hash,
            &name,
            size,
            offset,
            upload.as_deref(),
            &chunk[..filled],
        )
        .await?;
        match reply {
            ChunkOutcome::Done => return Ok(UploadedFile { hash, name, size }),
            ChunkOutcome::Next {
                received,
                upload: next_upload,
            } => {
                offset += filled as u64;
                if filled == 0 || received != offset {
                    return Err(invalid(format!(
                        "{name} changed while it was being sent (the host holds {received} bytes of {offset})"
                    )));
                }
                upload = next_upload;
            }
        }
    }
}

/// The in-memory upload loop over any way of sending a request and getting its reply.
pub(crate) async fn upload_bytes_with<F, Fut>(
    name: &str,
    bytes: &[u8],
    send: F,
) -> Result<UploadedFile, ClientError>
where
    F: FnMut(Request) -> Fut,
    Fut: Future<Output = Result<Reply, ClientError>>,
{
    upload_bytes_with_limit(name, bytes, MAX_UPLOAD_BYTES, send).await
}

pub(crate) async fn upload_bytes_with_limit<F, Fut>(
    name: &str,
    bytes: &[u8],
    max_bytes: u64,
    mut send: F,
) -> Result<UploadedFile, ClientError>
where
    F: FnMut(Request) -> Fut,
    Fut: Future<Output = Result<Reply, ClientError>>,
{
    let size = bytes.len() as u64;
    check_size(name, size, max_bytes)?;
    let hash = hex_digest(Sha256::digest(bytes));
    let mut offset = 0usize;
    let mut upload: Option<String> = None;
    loop {
        let end = offset.saturating_add(UPLOAD_CHUNK_BYTES).min(bytes.len());
        let slice = &bytes[offset..end];
        let reply = send_chunk(
            &mut send,
            &hash,
            name,
            size,
            offset as u64,
            upload.as_deref(),
            slice,
        )
        .await?;
        match reply {
            ChunkOutcome::Done => {
                return Ok(UploadedFile {
                    hash,
                    name: name.to_owned(),
                    size,
                });
            }
            ChunkOutcome::Next {
                received,
                upload: next_upload,
            } => {
                offset = end;
                if slice.is_empty() || received != offset as u64 {
                    return Err(invalid(format!(
                        "{name} changed while it was being sent (the host holds {received} bytes of {offset})"
                    )));
                }
                upload = next_upload;
            }
        }
    }
}

enum ChunkOutcome {
    Done,
    Next {
        received: u64,
        upload: Option<String>,
    },
}

fn check_size(name: &str, size: u64, max_bytes: u64) -> Result<(), ClientError> {
    if size > max_bytes {
        return Err(invalid(format!(
            "{name} is {size} bytes, over the {max_bytes} byte upload limit"
        )));
    }
    Ok(())
}

async fn send_chunk<F, Fut>(
    send: &mut F,
    hash: &str,
    name: &str,
    size: u64,
    offset: u64,
    upload: Option<&str>,
    data: &[u8],
) -> Result<ChunkOutcome, ClientError>
where
    F: FnMut(Request) -> Fut,
    Fut: Future<Output = Result<Reply, ClientError>>,
{
    let request = Request::UploadChunk {
        sha256: hash.to_owned(),
        name: name.to_owned(),
        size,
        offset,
        upload: upload.map(str::to_owned),
        data: base64::engine::general_purpose::STANDARD.encode(data),
    };
    match send(request).await? {
        Reply::Upload(progress) if progress.done => Ok(ChunkOutcome::Done),
        Reply::Upload(progress) => Ok(ChunkOutcome::Next {
            received: progress.received,
            upload: progress.upload,
        }),
        Reply::Error { message } => Err(ClientError::Daemon(message)),
        other => Err(ClientError::UnexpectedReply {
            request: "upload_chunk".into(),
            reply: format!("{other:?}"),
        }),
    }
}

fn invalid(message: String) -> ClientError {
    ClientError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message,
    ))
}

fn hex_digest(digest: impl AsRef<[u8]>) -> String {
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Reads until `buf` is full or the file ends; the bytes read.
async fn fill(file: &mut tokio::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let read = file.read(&mut buf[filled..]).await?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// Lowercase hex SHA-256 of the file, read in blocks off the async runtime.
async fn hash_file(path: PathBuf) -> std::io::Result<String> {
    tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let mut file = std::fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut block = vec![0u8; HASH_BLOCK];
        loop {
            let read = file.read(&mut block)?;
            if read == 0 {
                break;
            }
            hasher.update(&block[..read]);
        }
        Ok(hex_digest(hasher.finalize()))
    })
    .await
    .map_err(std::io::Error::other)?
}
