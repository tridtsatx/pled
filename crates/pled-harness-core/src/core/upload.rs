//! `Request::UploadChunk`: a remote client's file arriving piece by piece into the host's
//! upload store (`crate::uploads`), where a later message attaches it.
//!
//! The pieces of one connection come through its [`UploadScope`] (made by
//! [`Core::upload_scope`], held for as long as the connection lives): that is what limits a
//! device to a few uploads at a time and drops its half-sent files when the connection ends.

use std::sync::Arc;

use base64::Engine as _;
use pled_harness_types::{Reply, Request};

use super::Core;
use crate::uploads::{Chunk, UploadScope};

impl Core {
    /// A scope for one connection of `owner` (a paired device's id, or a local client's):
    /// the uploads it starts count against `owner` and are dropped with the scope.
    pub fn upload_scope(&self, owner: &str) -> Arc<UploadScope> {
        Arc::new(self.uploads.scope(owner))
    }

    /// Stores one piece for `scope`. The decoding and the disk writes run off the async
    /// runtime, a few at a time; a refusal (bad hash, wrong offset, over a limit, an unknown
    /// upload) comes back as `Reply::Error` with the reason, and the client starts the file
    /// over. The request is taken whole so the base64 text moves into the worker, uncopied.
    pub async fn handle_upload(&self, scope: &Arc<UploadScope>, request: Request) -> Reply {
        let Request::UploadChunk {
            sha256,
            name,
            size,
            offset,
            upload,
            data,
        } = request
        else {
            return Reply::Error {
                message: "not an upload request".to_owned(),
            };
        };
        let store = self.uploads.clone();
        let scope = Arc::clone(scope);
        let stored = self
            .uploads
            .blocking(move || {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|e| format!("upload data is not base64: {e}"))?;
                store
                    .put_chunk(
                        &scope,
                        Chunk {
                            sha256: &sha256,
                            name: &name,
                            size,
                            offset,
                            upload: upload.as_deref(),
                            data: &bytes,
                        },
                    )
                    .map_err(|e| e.to_string())
            })
            .await;
        match stored {
            Ok(Ok(progress)) => Reply::Upload(progress),
            Ok(Err(message)) => Reply::Error { message },
            Err(error) => Reply::Error {
                message: error.to_string(),
            },
        }
    }
}
