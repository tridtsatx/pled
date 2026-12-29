//! GUI management handlers for `memory.db` notes (global and per-project).

use std::path::{Path, PathBuf};

use pled_harness_memory::{
    Entry, Kind, MemoryStore, NewEntry, RecallRequest, Scope, global_db_path, project_db_path,
};
use pled_harness_types::Reply;
use pled_harness_types::admin::{MemoryEntryWire, MemoryKindWire, MemoryScopeWire};

use super::Core;

const DEFAULT_LIST_LIMIT: usize = 50;
const MAX_LIST_LIMIT: usize = 200;

pub(crate) struct SaveMemoryArgs {
    pub id: Option<String>,
    pub scope: MemoryScopeWire,
    pub kind: MemoryKindWire,
    pub title: String,
    pub text: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub cwd: Option<PathBuf>,
}

impl Core {
    fn memory_config_dir(&self) -> PathBuf {
        self.deps
            .paths
            .config_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub(crate) async fn list_memories(
        &self,
        query: Option<String>,
        scope: Option<MemoryScopeWire>,
        kind: Option<MemoryKindWire>,
        limit: Option<u32>,
        cwd: Option<PathBuf>,
    ) -> Reply {
        let config_dir = self.memory_config_dir();
        let scopes = match scope {
            Some(MemoryScopeWire::Global) => vec![Scope::Global],
            Some(MemoryScopeWire::Project) => {
                if cwd.is_none() {
                    return err("project cwd is required for project-scoped memories");
                }
                vec![Scope::Project]
            }
            None => {
                if cwd.is_some() {
                    vec![Scope::Global, Scope::Project]
                } else {
                    vec![Scope::Global]
                }
            }
        };
        let mem_kind = kind.map(to_kind);
        let limit = limit
            .map(|n| n as usize)
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);

        let result = tokio::task::spawn_blocking(move || {
            let store = open_store(&config_dir, cwd.as_deref());
            let trimmed = query.as_deref().map(str::trim).unwrap_or("");
            if trimmed.is_empty() {
                store.list(&scopes, mem_kind, limit)
            } else {
                let hits = store.search_readonly(&RecallRequest {
                    query: trimmed.to_string(),
                    scopes,
                    kind: mem_kind,
                    limit,
                })?;
                Ok(hits.into_iter().map(|h| h.entry).collect())
            }
        })
        .await;

        match result {
            Ok(Ok(entries)) => Reply::Memories {
                entries: entries.into_iter().map(to_wire).collect(),
            },
            Ok(Err(e)) => err(e.to_string()),
            Err(e) => err(format!("memory task failed: {e}")),
        }
    }

    pub(crate) async fn save_memory(&self, args: SaveMemoryArgs) -> Reply {
        let target_scope = to_scope(args.scope);
        if target_scope == Scope::Project && args.cwd.is_none() {
            return err("project cwd is required for project-scoped memories");
        }
        let config_dir = self.memory_config_dir();
        let entry = NewEntry {
            kind: to_kind(args.kind),
            title: args.title,
            text: args.text,
            tags: args.tags,
            pinned: args.pinned,
            source: Some("gui".to_string()),
            supersedes: None,
        };
        let edit_id = args.id.filter(|id| !id.trim().is_empty());

        let result = tokio::task::spawn_blocking(move || {
            let store = open_single_scope_store(&config_dir, target_scope, args.cwd.as_deref());
            if let Some(id) = edit_id {
                store.update_entry(id.trim(), entry)
            } else {
                let normalized = entry.clone().normalize()?;
                let outcome = store.write(target_scope, entry)?;
                if let Some(found) = store
                    .list(&[target_scope], None, MAX_LIST_LIMIT)?
                    .into_iter()
                    .find(|item| item.id == outcome.id)
                {
                    Ok(found)
                } else {
                    let now_ms = i64::try_from(pled_harness_types::now_ms()).unwrap_or(i64::MAX);
                    Ok(Entry {
                        id: outcome.id,
                        scope: target_scope,
                        kind: normalized.kind,
                        title: normalized.title,
                        text: normalized.text,
                        tags: normalized.tags,
                        pinned: normalized.pinned,
                        created_ms: now_ms,
                        updated_ms: now_ms,
                        last_recalled_ms: 0,
                        recall_count: 0,
                        source: normalized.source,
                        superseded_by: None,
                    })
                }
            }
        })
        .await;

        match result {
            Ok(Ok(saved)) => Reply::MemorySaved(Box::new(to_wire(saved))),
            Ok(Err(e)) => err(e.to_string()),
            Err(e) => err(format!("memory task failed: {e}")),
        }
    }

    pub(crate) async fn delete_memory(
        &self,
        id: String,
        scope: MemoryScopeWire,
        cwd: Option<PathBuf>,
    ) -> Reply {
        let target_scope = to_scope(scope);
        if target_scope == Scope::Project && cwd.is_none() {
            return err("project cwd is required for project-scoped memories");
        }
        let config_dir = self.memory_config_dir();
        let result = tokio::task::spawn_blocking(move || {
            let store = open_single_scope_store(&config_dir, target_scope, cwd.as_deref());
            store.forget(id.trim()).map(|_| ())
        })
        .await;

        match result {
            Ok(Ok(())) => Reply::Ok,
            Ok(Err(e)) => err(e.to_string()),
            Err(e) => err(format!("memory task failed: {e}")),
        }
    }

    pub(crate) async fn set_memory_pinned(
        &self,
        id: String,
        scope: MemoryScopeWire,
        pinned: bool,
        cwd: Option<PathBuf>,
    ) -> Reply {
        let target_scope = to_scope(scope);
        if target_scope == Scope::Project && cwd.is_none() {
            return err("project cwd is required for project-scoped memories");
        }
        let config_dir = self.memory_config_dir();
        let result = tokio::task::spawn_blocking(move || {
            let store = open_single_scope_store(&config_dir, target_scope, cwd.as_deref());
            store.set_pinned(id.trim(), pinned)
        })
        .await;

        match result {
            Ok(Ok(updated)) => Reply::MemorySaved(Box::new(to_wire(updated))),
            Ok(Err(e)) => err(e.to_string()),
            Err(e) => err(format!("memory task failed: {e}")),
        }
    }
}

fn open_store(config_dir: &Path, cwd: Option<&Path>) -> MemoryStore {
    match cwd {
        Some(project_cwd) => MemoryStore::for_dirs(config_dir, project_cwd),
        None => MemoryStore::new(global_db_path(config_dir), unused_db_path(config_dir)),
    }
}

/// Bind only `target_scope` so `update_entry`, `set_pinned`, and `forget` cannot cross scopes.
fn open_single_scope_store(
    config_dir: &Path,
    target_scope: Scope,
    cwd: Option<&Path>,
) -> MemoryStore {
    match target_scope {
        Scope::Global => MemoryStore::new(global_db_path(config_dir), unused_db_path(config_dir)),
        Scope::Project => {
            let project_db = cwd
                .map(project_db_path)
                .unwrap_or_else(|| unused_db_path(config_dir));
            MemoryStore::new(unused_db_path(config_dir), project_db)
        }
    }
}

fn unused_db_path(config_dir: &Path) -> PathBuf {
    config_dir
        .join(".pled-unused-memory-scope")
        .join("memory.db")
}

fn to_scope(scope: MemoryScopeWire) -> Scope {
    match scope {
        MemoryScopeWire::Global => Scope::Global,
        MemoryScopeWire::Project => Scope::Project,
    }
}

fn from_scope(scope: Scope) -> MemoryScopeWire {
    match scope {
        Scope::Global => MemoryScopeWire::Global,
        Scope::Project => MemoryScopeWire::Project,
    }
}

fn to_kind(kind: MemoryKindWire) -> Kind {
    match kind {
        MemoryKindWire::Fact => Kind::Fact,
        MemoryKindWire::Preference => Kind::Preference,
        MemoryKindWire::Decision => Kind::Decision,
        MemoryKindWire::Lesson => Kind::Lesson,
        MemoryKindWire::Gotcha => Kind::Gotcha,
    }
}

fn from_kind(kind: Kind) -> MemoryKindWire {
    match kind {
        Kind::Fact => MemoryKindWire::Fact,
        Kind::Preference => MemoryKindWire::Preference,
        Kind::Decision => MemoryKindWire::Decision,
        Kind::Lesson => MemoryKindWire::Lesson,
        Kind::Gotcha => MemoryKindWire::Gotcha,
    }
}

fn to_wire(entry: Entry) -> MemoryEntryWire {
    MemoryEntryWire {
        id: entry.id,
        scope: from_scope(entry.scope),
        kind: from_kind(entry.kind),
        title: entry.title,
        text: entry.text,
        tags: entry.tags,
        pinned: entry.pinned,
        created_ms: entry.created_ms,
        updated_ms: entry.updated_ms,
        recall_count: entry.recall_count.max(0) as u64,
        source: entry.source,
    }
}

fn err(message: impl ToString) -> Reply {
    Reply::Error {
        message: message.to_string(),
    }
}
