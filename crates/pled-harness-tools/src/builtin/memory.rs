//! `memory`: durable notes over `pled-harness-memory`, one tool with an `action`:
//! `write`, `recall`, `list`, `forget`. It replaced `memory_write`, `memory_recall` (and its
//! alias `memory_read`), `memory_list` and `memory_forget`: five schemas for one job, in
//! every request. A call to an old name still runs (hidden aliases, [`super::legacy`]).
//!
//! Two scopes: `global` (`<config dir>/memory.db`) and `project` (`<cwd>/.pled/memory.db`;
//! consider adding `.pled/memory.db*` to `.gitignore`, Pled Harness never edits it).
//!
//! Store calls are tiny SQLite queries but synchronous, so each action runs them on
//! `tokio::task::spawn_blocking` (the `rt` feature is already enabled for this crate).
//! Subagents share one `MemoryStore` per (config dir, cwd) through [`store_for_dirs`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use pled_harness_memory::{
    Kind, MemoryError, MemoryStore, NewEntry, RecallRequest, Scope, WriteOutcome,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::parse_input;
use super::memory_render::format_hit;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "memory";

const DEFAULT_LIST_LIMIT: usize = 50;

/// Directory of Pled Harness's global config/data (`~/.config/pled` by default).
/// Respects `PLED_HOME`, `PLED_CONFIG`, and `XDG_CONFIG_HOME`.
pub fn global_memory_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("PLED_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(home);
    }
    if let Some(cfg) = std::env::var_os("PLED_CONFIG").filter(|s| !s.is_empty()) {
        let p = PathBuf::from(cfg);
        if let Some(parent) = p.parent() {
            return parent.to_path_buf();
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(xdg).join("pled");
    }
    // `$HOME` on Unix; on Windows `std` reads the profile (USERPROFILE).
    if let Some(home) = std::env::home_dir() {
        return home.join(".config").join("pled");
    }
    PathBuf::from(".pled")
}

/// Legacy flat file of the global scope (imported once, then renamed `.migrated`).
pub fn global_memory_path() -> PathBuf {
    global_memory_dir().join("memory.md")
}

/// Legacy flat file of the project scope.
pub fn project_memory_path(cwd: &Path) -> PathBuf {
    cwd.join(".pled").join("memory.md")
}

type StoreKey = (PathBuf, PathBuf);

/// Cache of open stores. Owner: this module. Cap: [`STORE_CACHE_CAP`] entries (one per
/// distinct config dir + cwd, normally 1-2 per process); on overflow the whole map is
/// cleared (stores close when their last `Arc` drops). No timers, nothing ticks.
static STORES: OnceLock<Mutex<HashMap<StoreKey, Arc<MemoryStore>>>> = OnceLock::new();
const STORE_CACHE_CAP: usize = 16;

pub fn store_for_dirs(global_dir: &Path, cwd: &Path) -> Arc<MemoryStore> {
    let map = STORES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = map.lock().unwrap_or_else(|p| p.into_inner());
    // Windows: one store per directory whatever the spelling (case, separators).
    let key = (
        pled_harness_types::path_key_of(global_dir, cfg!(windows)),
        pled_harness_types::path_key_of(cwd, cfg!(windows)),
    );
    if let Some(s) = map.get(&key) {
        return s.clone();
    }
    if map.len() >= STORE_CACHE_CAP {
        map.clear();
    }
    let store = Arc::new(MemoryStore::for_dirs(global_dir, cwd));
    map.insert(key, store.clone());
    store
}

fn store_for(cwd: &Path) -> Arc<MemoryStore> {
    store_for_dirs(&global_memory_dir(), cwd)
}

fn map_err(e: MemoryError) -> ToolError {
    match e {
        MemoryError::Invalid(m) => ToolError::InvalidInput(m),
        other => ToolError::Failed(other.to_string()),
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ToolError::failed(format!("memory task failed: {e}")))?
}

fn resolve_write_scope(
    raw: &str,
    default: pled_harness_types::MemoryDefaultScope,
) -> Result<Scope, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(match default {
            pled_harness_types::MemoryDefaultScope::Project => Scope::Project,
            pled_harness_types::MemoryDefaultScope::Global => Scope::Global,
        });
    }
    if trimmed.eq_ignore_ascii_case("local") {
        return Ok(Scope::Project);
    }
    Scope::parse(trimmed).map_err(map_err)
}

fn parse_scopes(scope: Option<&str>) -> Result<Vec<Scope>, ToolError> {
    match scope.map(str::trim) {
        None | Some("") | Some("both") => Ok(Scope::ALL.to_vec()),
        Some(s) if s.eq_ignore_ascii_case("local") => Ok(vec![Scope::Project]),
        Some(s) => Ok(vec![Scope::parse(s).map_err(map_err)?]),
    }
}

fn parse_kind(kind: Option<&str>) -> Result<Option<Kind>, ToolError> {
    match kind.map(str::trim) {
        None | Some("") => Ok(None),
        Some(k) => Kind::parse(k).map(Some).map_err(map_err),
    }
}

pub(super) fn format_age(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        86_400..=5_183_999 => format!("{}d ago", secs / 86_400),
        _ => format!("{}mo ago", secs / 2_592_000),
    }
}

fn now_ms() -> i64 {
    pled_harness_types::time::now_ms() as i64
}

// ------------------------------------------------------------------------ actions

/// What a call asks of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Write,
    Recall,
    List,
    Forget,
}

impl Action {
    pub(crate) fn of(input: &Value) -> Result<Self, ToolError> {
        let named = input
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        match named {
            "write" => Ok(Self::Write),
            "recall" | "read" => Ok(Self::Recall),
            "list" => Ok(Self::List),
            "forget" => Ok(Self::Forget),
            "" => Err(ToolError::invalid(
                "action is required: write, recall, list or forget",
            )),
            other => Err(ToolError::invalid(format!(
                "unknown action `{other}`: write, recall, list or forget"
            ))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Recall => "recall",
            Self::List => "list",
            Self::Forget => "forget",
        }
    }

    pub(crate) fn kind(self) -> ToolKind {
        match self {
            Self::Write | Self::Forget => ToolKind::Edit,
            Self::Recall | Self::List => ToolKind::ReadOnly,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct WriteInput {
    scope: String,
    kind: Option<String>,
    title: Option<String>,
    text: String,
    tags: Vec<String>,
    pinned: bool,
    supersedes: Option<String>,
}

pub(crate) fn run_write(
    store: &MemoryStore,
    args: WriteInput,
    source: Option<String>,
) -> Result<String, ToolError> {
    let scope = resolve_write_scope(&args.scope, pled_harness_types::MemoryDefaultScope::Project)?;
    let kind = parse_kind(args.kind.as_deref())?.unwrap_or(Kind::Fact);
    let mut entry = NewEntry::new(kind, args.title.unwrap_or_default(), args.text);
    entry.tags = args.tags;
    entry.pinned = args.pinned;
    entry.supersedes = args.supersedes;
    entry.source = source;
    let WriteOutcome {
        id,
        created,
        superseded,
        ..
    } = store.write(scope, entry).map_err(map_err)?;
    let verb = if created { "stored" } else { "updated" };
    let mut out = format!("{verb} {id} ({})", scope.as_str());
    if superseded {
        out.push_str(" (superseded the old entry)");
    }
    Ok(out)
}

async fn call_write(input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    let mut args = parse_input::<WriteInput>(input)?;
    let scope = resolve_write_scope(&args.scope, ctx.host.default_memory_scope())?;
    args.scope = scope.as_str().to_string();
    // Project scope writes inside the repository: ask like any other project write.
    // Global scope is Pled Harness-owned configuration and needs no prompt.
    if scope == Scope::Project {
        let title = args.title.as_deref().unwrap_or(args.text.as_str());
        let detail = format!(
            "memory write: {}",
            pled_harness_types::truncate_head_tail(title, 200)
        );
        ctx.require_permission("Write .pled/memory.db", detail, None)
            .await?;
    }
    let store = store_for(&ctx.cwd);
    let source = Some(ctx.agent_name.clone()).filter(|s| !s.is_empty());
    let text = blocking(move || run_write(&store, args, source)).await?;
    Ok(ToolOutput::text(text.clone())
        .with_title(format!("memory write ({})", scope.as_str()))
        .with_preview(text))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct RecallInput {
    query: String,
    scope: Option<String>,
    kind: Option<String>,
    limit: Option<usize>,
}

pub(crate) fn run_recall(store: &MemoryStore, args: RecallInput) -> Result<String, ToolError> {
    let mut req = RecallRequest::new(args.query);
    req.scopes = parse_scopes(args.scope.as_deref())?;
    req.kind = parse_kind(args.kind.as_deref())?;
    if let Some(l) = args.limit {
        req.limit = l;
    }
    let hits = store.recall(&req).map_err(map_err)?;
    if hits.is_empty() {
        return Ok("no memories found".to_string());
    }
    let now = now_ms();
    let body: Vec<String> = hits.iter().map(|h| format_hit(&h.entry, now)).collect();
    Ok(format!("{} memories\n{}", hits.len(), body.join("\n")))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct ForgetInput {
    id: String,
}

pub(crate) fn run_forget(store: &MemoryStore, args: ForgetInput) -> Result<String, ToolError> {
    let id = args.id.trim();
    if id.is_empty() {
        return Err(ToolError::invalid("id is required"));
    }
    match store.forget(id) {
        Ok(e) => Ok(format!(
            "forgot {} \"{}\" ({})",
            e.id,
            e.title,
            e.scope.as_str()
        )),
        Err(MemoryError::NotFound(_)) => {
            Err(ToolError::failed(format!("no memory with id '{id}'")))
        }
        Err(e) => Err(map_err(e)),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct ListInput {
    scope: Option<String>,
    kind: Option<String>,
    limit: Option<usize>,
}

pub(crate) fn run_list(store: &MemoryStore, args: ListInput) -> Result<String, ToolError> {
    let scopes = parse_scopes(args.scope.as_deref())?;
    let kind = parse_kind(args.kind.as_deref())?;
    let limit = args.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let entries = store.list(&scopes, kind, limit).map_err(map_err)?;
    if entries.is_empty() {
        return Ok("no memories".to_string());
    }
    let now = now_ms();
    let lines: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                "[{}/{}] {} {} ({}{})",
                e.scope.as_str(),
                e.kind.as_str(),
                e.id,
                e.title,
                format_age(now - e.updated_ms),
                if e.pinned { ", pinned" } else { "" }
            )
        })
        .collect();
    Ok(format!("{} memories\n{}", entries.len(), lines.join("\n")))
}

/// A read action (`recall`, `list`, `forget`): parse its input, run `run` on the store off
/// the async workers, and show the first line of the result as the preview.
async fn call_store<A, R>(
    action: Action,
    input: Value,
    ctx: &ToolCtx,
    run: R,
) -> Result<ToolOutput, ToolError>
where
    A: serde::de::DeserializeOwned + Default + Send + 'static,
    R: FnOnce(&MemoryStore, A) -> Result<String, ToolError> + Send + 'static,
{
    let args = parse_input::<A>(input)?;
    let store = store_for(&ctx.cwd);
    let content = blocking(move || run(&store, args)).await?;
    let preview = content.lines().next().unwrap_or_default().to_string();
    Ok(ToolOutput::text(content)
        .with_title(format!("memory {}", action.name()))
        .with_preview(preview))
}

#[derive(Default)]
pub struct MemoryTool {
    definition: DefinitionCache,
}

#[async_trait]
impl Tool for MemoryTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/memory.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {"type": "string", "enum": ["write", "recall", "list", "forget"]},
                "scope": {"type": "string", "enum": ["global", "project", "both"],
                    "description": "write: 'global' (all projects) or 'project' (this repo only); defaults to the configured default scope ('project') when omitted. recall, list: default 'both'."},
                "kind": {"type": "string",
                    "enum": ["fact", "preference", "decision", "lesson", "gotcha"],
                    "description": "write: default 'fact'. recall, list: filter."},
                "title": {"type": "string", "description": "write: short label, <= 80 chars. Derived from the text when omitted."},
                "text": {"type": "string", "description": "write: the memory itself, <= 2000 chars."},
                "tags": {"type": "array", "items": {"type": "string"}, "description": "write: up to 8 short tags."},
                "pinned": {"type": "boolean", "description": "write: show in full in every session's prompt. Use sparingly."},
                "supersedes": {"type": "string", "description": "write: id of an older entry this replaces."},
                "query": {"type": "string", "description": "recall: words to search for."},
                "limit": {"type": "integer", "description": "recall: default 5, max 20. list: default 50, max 200."},
                "id": {"type": "string", "description": "forget: the memory id."}
            }
        })
    }

    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    /// The widest action; [`kind_of`](Tool::kind_of) narrows it per call.
    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    fn kind_of(&self, input: &Value) -> ToolKind {
        Action::of(input).map_or_else(|_| self.kind(), Action::kind)
    }

    fn runs_concurrently(&self, input: &Value, _cwd: &Path) -> bool {
        self.kind_of(input) == ToolKind::ReadOnly
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let action = Action::of(&input)?;
        match action {
            Action::Write => call_write(input, ctx).await,
            Action::Recall => call_store(action, input, ctx, run_recall).await,
            Action::List => call_store(action, input, ctx, run_list).await,
            Action::Forget => call_store(action, input, ctx, run_forget).await,
        }
    }
}

#[cfg(test)]
#[path = "memory_unit_tests.rs"]
mod memory_unit_tests;
