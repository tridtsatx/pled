//! The state of the semantic memory layer as the daemon reports it
//! (`Reply::MemoryStatus`, `Event::MemoryStatus`), and the operations a client asks for
//! (`Request::Memory`). The GUI's Settings › Context › Memory group is the reader; the
//! `pled memory` command is the same operations without a daemon.

use serde::{Deserialize, Serialize};

use crate::config::MemoryEmbedder;

/// Most local models a status lists (the catalog is a handful).
pub const MAX_LOCAL_MODELS: usize = 16;
/// Longest text a status carries (a model id, a file name, an error line).
pub const MEMORY_STATUS_TEXT_MAX: usize = 400;

/// What a client asks the daemon to do with the memory index. Nothing here runs unless the
/// user clicks: a download or a rebuild never starts on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MemoryOp {
    /// Report the state (cheap; no network, no embedding).
    Status,
    /// Download the local model (`None` = `[memory] local_model`, then the default).
    Download {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// Rebuild the vector index for the configured embedder.
    Reindex,
    /// Stop only the job shown to the user, never its successor.
    Cancel { job_id: u64 },
}

/// The one long-running job a daemon runs at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemoryJob {
    Download {
        model: String,
        /// The file being fetched.
        file: String,
        /// Bytes of the whole model on disk.
        done: u64,
        total: u64,
    },
    Reindex,
}

/// How the last finished job ended; cleared when the next one starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOutcome {
    pub ok: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalModelStatus {
    pub id: String,
    pub bytes: u64,
    pub license: String,
    pub installed: bool,
}

/// Index state of one scope (`global` or `project`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryScopeStatus {
    pub scope: String,
    pub entries: u32,
    /// Vectors made by the embedder in use.
    pub vectors: u32,
    /// Vectors of other embedders: dropped by the next rebuild.
    pub stale: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStatus {
    /// Exact project selector from `Request::Memory`.
    pub cwd: std::path::PathBuf,
    /// Orders job and configuration changes across replies and pushed snapshots.
    pub revision: u64,
    /// The daemon's single slot is occupied, possibly by a different project.
    pub busy: bool,
    /// Zero unless `job` belongs to this project.
    pub job_id: u64,
    pub embedder: MemoryEmbedder,
    /// `[memory] embedding_model`, as configured.
    #[serde(default)]
    pub embedding_model: String,
    /// The local model id in effect (`[memory] local_model` with the default applied).
    #[serde(default)]
    pub local_model: String,
    #[serde(default)]
    pub local_models: Vec<LocalModelStatus>,
    /// Id of the embedder recall uses now; `None` when it is off or unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_embedder: Option<String>,
    /// Why the configured embedder cannot be used (model not downloaded, unknown route…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    #[serde(default)]
    pub scopes: Vec<MemoryScopeStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<MemoryJob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<MemoryOutcome>,
}

impl MemoryStatus {
    /// The in-effect local model's entry.
    pub fn local(&self) -> Option<&LocalModelStatus> {
        self.local_models
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(&self.local_model))
    }
}
