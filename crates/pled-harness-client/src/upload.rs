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
    if size > MAX_UPLOAD_BYTES {
        return Err(invalid(format!(
            "{name} is {size} bytes, over the {MAX_UPLOAD_BYTES} byte upload limit"
        )));
    }
    let hash = hash_file(path.to_path_buf()).await?;

    let mut file = tokio::fs::File::open(path).await?;
    let mut chunk = vec![0u8; UPLOAD_CHUNK_BYTES];
    let mut offset = 0u64;
    // The host names the upload in its first reply; every later piece carries that id, so
    // another window sending the same file never starts this transfer over.
    let mut upload: Option<String> = None;
    loop {
        let filled = fill(&mut file, &mut chunk).await?;
        let request = Request::UploadChunk {
            sha256: hash.clone(),
            name: name.clone(),
            size,
            offset,
            upload: upload.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&chunk[..filled]),
        };
        match send(request).await? {
            Reply::Upload(progress) if progress.done => {
                return Ok(UploadedFile { hash, name, size });
            }
            Reply::Upload(progress) => {
                offset += filled as u64;
                if filled == 0 || progress.received != offset {
                    return Err(invalid(format!(
                        "{name} changed while it was being sent (the host holds {} bytes of {offset})",
                        progress.received
                    )));
                }
                upload = progress.upload;
            }
            Reply::Error { message } => return Err(ClientError::Daemon(message)),
            other => {
                return Err(ClientError::UnexpectedReply {
                    request: "upload_chunk".into(),
                    reply: format!("{other:?}"),
                });
            }
        }
    }
}

fn invalid(message: String) -> ClientError {
    ClientError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message,
    ))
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
        Ok(hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    })
    .await
    .map_err(std::io::Error::other)?
}
