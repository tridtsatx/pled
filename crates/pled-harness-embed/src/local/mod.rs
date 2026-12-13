//! The local embedder: a model2vec static model downloaded on demand into
//! `<data dir>/models/embedding/` and computed in-process. Nothing here is bundled in the
//! binary and nothing downloads without an explicit call to [`download::download`].
//!
//! Memory: the loaded table (30 MB for `potion-base-8M`) stays resident once used, in a
//! one-entry cache owned by this module; [`release`] frees it (the resolver calls it when the
//! embedder is switched off or changed).

pub mod catalog;
pub mod download;
mod model;
mod safetensors;
mod wordpiece;

#[cfg(test)]
mod local_tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pled_harness_memory::embed::MAX_EMBED_CHARS;
use pled_harness_memory::{Embedder, MemoryError};

use catalog::ModelSpec;
use model::StaticModel;

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("download: {0}")]
    Http(String),
    #[error("{file}: expected {expected} bytes, got {got}")]
    SizeMismatch {
        file: String,
        expected: u64,
        got: u64,
    },
    #[error("{file}: checksum mismatch (expected {expected}, got {got}); nothing was installed")]
    ChecksumMismatch {
        file: String,
        expected: String,
        got: String,
    },
    #[error("local model: {0}")]
    Model(String),
    #[error("unknown local model '{0}'")]
    Unknown(String),
    #[error("local model '{model}' is not downloaded; run `pled memory download`")]
    NotDownloaded { model: String },
}

/// `<data dir>/models`, the root of everything downloaded.
pub fn models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

pub struct LocalEmbedder {
    id: String,
    dir: PathBuf,
    /// Loaded on first use; a failed load is retried on the next call.
    model: Mutex<Option<Arc<StaticModel>>>,
}

impl LocalEmbedder {
    fn model(&self) -> Result<Arc<StaticModel>, MemoryError> {
        let mut slot = self.model.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(m) = slot.as_ref() {
            return Ok(m.clone());
        }
        let loaded = Arc::new(StaticModel::load(&self.dir).map_err(|e| {
            MemoryError::Embedder(format!("cannot load {}: {e}", self.dir.display()))
        })?);
        *slot = Some(loaded.clone());
        Ok(loaded)
    }
}

impl Embedder for LocalEmbedder {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        let model = self.model()?;
        Ok(texts
            .iter()
            .map(|t| {
                let end = t
                    .char_indices()
                    .nth(MAX_EMBED_CHARS)
                    .map_or(t.len(), |(i, _)| i);
                model.embed(&t[..end])
            })
            .collect())
    }

    fn id(&self) -> &str {
        &self.id
    }
}

/// The one loaded local embedder. Owner: this module. Cap: one entry; replaced when the
/// model changes, dropped by [`release`].
static LOADED: Mutex<Option<Arc<LocalEmbedder>>> = Mutex::new(None);

/// The embedder for an installed `spec`; [`LocalError::NotDownloaded`] otherwise.
pub fn embedder(spec: &ModelSpec, models_dir: &Path) -> Result<Arc<LocalEmbedder>, LocalError> {
    if !spec.is_installed(models_dir) {
        return Err(LocalError::NotDownloaded {
            model: spec.id.clone(),
        });
    }
    let (id, dir) = (spec.embedder_id(), spec.dir(models_dir));
    let mut slot = LOADED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(e) = slot.as_ref()
        && e.id == id
        && e.dir == dir
    {
        return Ok(e.clone());
    }
    let e = Arc::new(LocalEmbedder {
        id,
        dir,
        model: Mutex::new(None),
    });
    *slot = Some(e.clone());
    Ok(e)
}

/// Drop the loaded model (its table is freed once nothing else holds the embedder).
pub fn release() {
    *LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
}
