//! The local models pled knows how to download: pinned to one revision, with the size and
//! SHA-256 of every file, so a changed or tampered upstream file is refused rather than
//! installed. Adding a model means adding a row here (and checking its license).

use std::path::{Path, PathBuf};

/// One file of a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSpec {
    pub name: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

/// A downloadable model: where the files are and what they must look like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: String,
    pub description: String,
    pub license: String,
    /// Upstream revision (commit) the hashes belong to.
    pub revision: String,
    /// Files are fetched from `{base_url}/{name}`.
    pub base_url: String,
    pub files: Vec<FileSpec>,
}

impl ModelSpec {
    /// Bytes to download in total.
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Id of the embedder this model gives: it changes with the revision, so a new
    /// revision of the same model re-embeds the memory.
    pub fn embedder_id(&self) -> String {
        let rev: String = self.revision.chars().take(8).collect();
        format!("local:{}@{rev}", self.id)
    }

    /// Installed directory under `models_dir`.
    pub fn dir(&self, models_dir: &Path) -> PathBuf {
        let rev: String = self.revision.chars().take(8).collect();
        models_dir
            .join("embedding")
            .join(format!("{}-{rev}", self.id))
    }

    /// Whether every file is present with its expected size. Cheap (no hashing): the
    /// download verified the hashes before installing.
    pub fn is_installed(&self, models_dir: &Path) -> bool {
        let dir = self.dir(models_dir);
        self.files.iter().all(|f| {
            std::fs::metadata(dir.join(&f.name)).is_ok_and(|m| m.is_file() && m.len() == f.size)
        })
    }
}

/// Model used when `memory.local_model` is empty.
pub const DEFAULT_MODEL: &str = "potion-base-8M";

/// `potion-base-8M` (MinishLab, MIT): 7.5 M parameters, 256 dimensions, English, trained by
/// distilling `BAAI/bge-base-en-v1.5`. Verified 2026-12-09 against the Hugging Face API
/// (revision, sizes, LFS SHA-256) and the model card (license: mit).
fn potion_base_8m() -> ModelSpec {
    let revision = "bf8b056651a2c21b8d2565580b8569da283cab23";
    ModelSpec {
        id: "potion-base-8M".to_string(),
        description: "model2vec potion-base-8M: English, 256 dimensions, 30 MB".to_string(),
        license: "MIT".to_string(),
        revision: revision.to_string(),
        base_url: format!("https://huggingface.co/minishlab/potion-base-8M/resolve/{revision}"),
        files: vec![
            FileSpec {
                name: "model.safetensors".to_string(),
                size: 30_236_760,
                sha256: "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2"
                    .to_string(),
            },
            FileSpec {
                name: "tokenizer.json".to_string(),
                size: 683_666,
                sha256: "e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50"
                    .to_string(),
            },
            FileSpec {
                name: "config.json".to_string(),
                size: 202,
                sha256: "2a6ac0e9aaa356a68a5688070db78fc3a464fefe85d2f06a1905ce3718687553"
                    .to_string(),
            },
        ],
    }
}

/// The known model called `id` (case-insensitive; empty = [`DEFAULT_MODEL`]).
pub fn find(id: &str) -> Option<ModelSpec> {
    let id = id.trim();
    let id = if id.is_empty() { DEFAULT_MODEL } else { id };
    all().into_iter().find(|m| m.id.eq_ignore_ascii_case(id))
}

/// Every known model.
pub fn all() -> Vec<ModelSpec> {
    vec![potion_base_8m()]
}
