//! `Request::UploadChunk`: a remote client's file arriving piece by piece into the host's
//! upload store (`crate::uploads`), where a later message attaches it.

use base64::Engine as _;
use pled_harness_types::Reply;

use super::Core;
use crate::uploads::{Chunk, UploadStore};

impl Core {
    /// Stores one piece. The decoding, the disk writes and the closing hash pass run off the
    /// async runtime; a refusal (bad hash, wrong offset, over a limit) comes back as
    /// `Reply::Error` with the reason, and the client starts the file over.
    pub(super) async fn upload_chunk_reply(
        &self,
        sha256: &str,
        name: &str,
        size: u64,
        offset: u64,
        data: &str,
    ) -> Reply {
        let store = UploadStore::new(self.deps.paths.uploads_dir());
        let (sha256, name, data) = (sha256.to_owned(), name.to_owned(), data.to_owned());
        let stored = tokio::task::spawn_blocking(move || {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| format!("upload data is not base64: {e}"))?;
            store
                .put_chunk(Chunk {
                    sha256: &sha256,
                    name: &name,
                    size,
                    offset,
                    data: &bytes,
                })
                .map_err(|e| e.to_string())
        })
        .await;
        match stored {
            Ok(Ok(progress)) => Reply::Upload(progress),
            Ok(Err(message)) => Reply::Error { message },
            Err(error) => Reply::Error {
                message: format!("upload task failed: {error}"),
            },
        }
    }
}
