//! Permission matrix (spec §6.3) and per-session state: the session grant
//! cache, the pending queue, and the persistent rules ([`rules`], [`grants`]).

mod command;
pub mod grants;
pub mod rules;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use pled_harness_tools::ToolKind;
use pled_harness_types::{
    AgentId, Mode, PermissionDecision, PermissionId, PermissionRequest, RiskLevel,
};
use tokio::sync::oneshot;

use crate::session::Session;

/// Refusal prefix carried by every ZDR denial. Clients and the transcript
/// read it as a policy refusal, not as the user's "no".
pub const ZDR_BLOCKED: &str = "zdr_blocked";

/// ZDR route policy (spec §3: "providers still reachable only for the chosen
/// ZDR model's chat endpoint"). While retention is active, a route the user has
/// not flagged `zdr_capable` must not carry conversation content — including
/// the auxiliary provider calls (compaction summary, permission explain, MCP
/// sampling) that no client ever sees in a permission prompt.
///
/// Checked at the point of the provider call rather than at route selection:
/// the flag can be toggled between the two, and only the later check is the
/// one that keeps data inside the boundary. Returns the refusal reason.
pub fn zdr_route_violation(session: &Session, route: &str) -> Option<String> {
    if !session.zdr_active() || session.route_zdr_capable(route) {
        return None;
    }
    Some(format!(
        "{ZDR_BLOCKED}: {route} is not ZDR-capable; choose a ZDR model or disable session ZDR"
    ))
}

/// ZDR tool policy: network tools and MCP tools (`server__tool`, `__resource`)
/// never run under retention. `run_single_tool` denies them before dispatch;
/// this is the same rule for the permission path, so a tool cannot route around
/// it by asking for permission instead of being gated.
pub fn zdr_tool_violation(session: &Session, tool_name: &str, kind: ToolKind) -> Option<String> {
    if !session.zdr_active() {
        return None;
    }
    if kind == ToolKind::Network || tool_name.contains("__") {
        return Some(format!(
            "{ZDR_BLOCKED}: {tool_name} is disabled while zero-data-retention is active"
        ));
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GateDecision {
    Allow,
    Ask,
    Deny(String),
}

/// The matrix. `risk` is `Some` only for `ToolKind::Exec`.
///
/// | action                    | Build | Auto | Plan | Bypass |
/// |---------------------------|-------|------|------|--------|
/// | ReadOnly / Control        | allow | allow| allow| allow  |
/// | Edit                      | ask   | allow| deny | allow  |
/// | Network                   | allow | allow| allow| allow  |
/// | Exec Safe                 | allow | allow| allow| allow  |
/// | Exec Low                  | ask   | allow| deny | allow  |
/// | Exec Confirm              | ask   | ask  | deny | allow  |
/// | Exec Catastrophic         | deny  | deny | deny | deny*  |
///
/// `*` allowed only in Bypass mode when `allow_catastrophic` is set.
pub fn gate(
    mode: Mode,
    kind: ToolKind,
    risk: Option<RiskLevel>,
    allow_catastrophic: bool,
) -> GateDecision {
    let decision = match kind {
        ToolKind::ReadOnly | ToolKind::Control | ToolKind::Network => GateDecision::Allow,
        ToolKind::Edit => match mode {
            Mode::Build => GateDecision::Ask,
            Mode::Auto => GateDecision::Allow,
            Mode::Plan => {
                GateDecision::Deny("file edits are not permitted in plan mode".to_string())
            }
            Mode::Bypass => GateDecision::Allow,
        },
        ToolKind::Exec => {
            let exec_risk = risk.unwrap_or(RiskLevel::Confirm);
            match exec_risk {
                RiskLevel::Catastrophic => {
                    if mode == Mode::Bypass && allow_catastrophic {
                        GateDecision::Allow
                    } else {
                        GateDecision::Deny(
                            "catastrophic operations are denied by policy".to_string(),
                        )
                    }
                }
                RiskLevel::Safe => GateDecision::Allow,
                RiskLevel::Low => match mode {
                    Mode::Build => GateDecision::Ask,
                    Mode::Auto => GateDecision::Allow,
                    Mode::Plan => GateDecision::Deny(
                        "exec operations are not permitted in plan mode".to_string(),
                    ),
                    Mode::Bypass => GateDecision::Allow,
                },
                RiskLevel::Confirm => match mode {
                    Mode::Build => GateDecision::Ask,
                    Mode::Auto => GateDecision::Ask,
                    Mode::Plan => GateDecision::Deny(
                        "exec operations are not permitted in plan mode".to_string(),
                    ),
                    Mode::Bypass => GateDecision::Allow,
                },
            }
        }
    };
    log::debug!("permission gate: mode={mode:?} kind={kind:?} risk={risk:?} decision={decision:?}");
    decision
}

/// Key for the AllowSession cache: `"<tool>:<target>"` where target is the file path
/// for edits or the normalized command for exec.
pub fn session_key(tool: &str, target: &str) -> String {
    format!("{tool}:{}", target.trim())
}

/// What a pending request resolves to: the decision plus, for `Deny`, an
/// optional explanation that was not the user's plain refusal (policy reason,
/// `interrupted`, `zdr_blocked: …`, a client-supplied note).
pub type PermissionResolution = (PermissionDecision, Option<String>);

pub(crate) const CANCELLED_BY_AGENT_REASON: &str = "\0pled-permission-cancelled";

/// Prompts that may wait for the user at once, per session. Deliberately small:
/// these queue behind a human reading them, so raising it buys no throughput and
/// only makes the client's prompt list unusable. A subagent whose prompt is
/// refused is told so — it is not a throttle on how many agents may work.
pub const MAX_PENDING: usize = 8;

/// Both permission tables live under one mutex: "is this target already granted
/// for the session?" and "put this request on the queue" are a single
/// decision. With two locks a pair of concurrent calls for the same target can
/// both miss the cache and both raise a prompt for one grant.
#[derive(Default)]
struct PermissionStore {
    headless_clients: usize,
    allowed_for_session: HashSet<String>,
    pending: HashMap<PermissionId, (PermissionRequest, oneshot::Sender<PermissionResolution>)>,
}

/// A `pled run` client denies every prompt it sees, even on a shared session.
/// Keep that constraint only for the lifetime of its attachment.
#[must_use]
pub struct HeadlessAttachment(std::sync::Weak<Session>);

impl Session {
    pub fn attach_headless(self: &std::sync::Arc<Self>) -> HeadlessAttachment {
        self.permissions.lock().headless_clients += 1;
        HeadlessAttachment(std::sync::Arc::downgrade(self))
    }
}

impl Drop for HeadlessAttachment {
    fn drop(&mut self) {
        if let Some(session) = self.0.upgrade() {
            session.permissions.lock().headless_clients -= 1;
        }
    }
}

/// Outcome of the atomic cache-check + queue-registration step.
pub enum Registration {
    /// The key is already granted for the session: no prompt.
    Granted,
    /// Registered; the receiver resolves to the user's decision.
    Pending(oneshot::Receiver<PermissionResolution>),
    /// `MAX_PENDING` requests are already waiting.
    QueueFull,
}

/// Queue `req` unless the cap is reached. The caller holds the store lock, so
/// the cap check and the insert cannot interleave with another registration.
fn insert_pending(
    store: &mut PermissionStore,
    req: PermissionRequest,
) -> Option<oneshot::Receiver<PermissionResolution>> {
    if store.pending.len() >= MAX_PENDING {
        log::warn!(
            "refusing permission {}: {MAX_PENDING} are already waiting",
            req.id
        );
        return None;
    }
    let (tx, rx) = oneshot::channel();
    log::info!(
        "permission requested: id={} tool={} title={:?}",
        req.id,
        req.tool,
        req.title
    );
    store.pending.insert(req.id.clone(), (req, tx));
    Some(rx)
}

#[derive(Default)]
pub struct PermissionState {
    store: Mutex<PermissionStore>,
    /// `[permissions] allow` / `deny` of the session's config, hot-reloadable.
    allow: RwLock<Vec<rules::Rule>>,
    deny: RwLock<Vec<rules::Rule>>,
    project: rules::Project,
    /// `None`: no project grants (tests, or no config directory).
    grants: Option<grants::Grants>,
    /// Rules dropped at load, for the session notice.
    problems: RwLock<Vec<String>>,
}

/// Problems listed in the session notice; the rest are counted.
const MAX_SHOWN_PROBLEMS: usize = 5;

/// Sessions remembered by [`first_report`]; the map is cleared when full.
const MAX_REPORTED_SESSIONS: usize = 1024;

/// The problem set last reported per session (as a hash), so reopening a
/// session does not repeat a notice about the same rules. Owned by this
/// module; capped at [`MAX_REPORTED_SESSIONS`].
static REPORTED: std::sync::LazyLock<Mutex<HashMap<pled_harness_types::SessionId, u64>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Whether `problems` is new for `session`: non-empty and not the set last
/// reported. Records it.
fn first_report(session: &pled_harness_types::SessionId, problems: &[String]) -> bool {
    use std::hash::{Hash, Hasher};
    let mut reported = REPORTED.lock().unwrap_or_else(|p| p.into_inner());
    if problems.is_empty() {
        reported.remove(session);
        return false;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    problems.hash(&mut hasher);
    let hash = hasher.finish();
    if reported.get(session) == Some(&hash) {
        return false;
    }
    if reported.len() >= MAX_REPORTED_SESSIONS {
        reported.clear();
    }
    reported.insert(session.clone(), hash);
    true
}

/// Tell the user, in the main transcript, which `[permissions]` rules were
/// dropped as invalid and which name a tool this session does not have — a
/// deny rule that silently does nothing must not look like it is in force.
/// MCP tools (`server__tool`) load later and are not checked.
pub(crate) fn notify_rule_problems(session: &Session) {
    let mut problems = session
        .permissions
        .problems
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    {
        let tools = session.tools.read().unwrap_or_else(|p| p.into_inner());
        let allow = session
            .permissions
            .allow
            .read()
            .unwrap_or_else(|p| p.into_inner());
        let deny = session
            .permissions
            .deny
            .read()
            .unwrap_or_else(|p| p.into_inner());
        for (list, rules) in [
            ("permissions.allow", allow.as_slice()),
            ("permissions.deny", deny.as_slice()),
        ] {
            for rule in rules {
                let tool = rule.tool();
                if !tool.contains("__") && tools.get(tool).is_none() {
                    problems.push(format!(
                        "{list} rule {:?} names no tool of this session",
                        rule.text()
                    ));
                }
            }
        }
    }
    // Recorded only when the notice can be delivered.
    let Some(main) = session.main_agent() else {
        return;
    };
    if !first_report(&session.id, &problems) {
        return;
    }
    let shown = problems
        .iter()
        .take(MAX_SHOWN_PROBLEMS)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("; ");
    let mut text = format!("Permission rules not in force (edit config.toml): {shown}");
    if problems.len() > MAX_SHOWN_PROBLEMS {
        text.push_str(&format!(
            "; and {} more",
            problems.len() - MAX_SHOWN_PROBLEMS
        ));
    }
    session.emit_notice(&main, pled_harness_types::ToastLevel::Warn, text);
}

impl PermissionState {
    /// The state for a session in `cwd`: the config's rules (invalid ones are
    /// logged and dropped) and this project's grants in `grants_file`.
    pub fn new(
        config: &pled_harness_types::PermissionsConfig,
        cwd: &Path,
        grants_file: Option<PathBuf>,
    ) -> Self {
        let (allow, mut problems) = rules::parse_list(&config.allow, "permissions.allow");
        let (deny, deny_problems) = rules::parse_list(&config.deny, "permissions.deny");
        problems.extend(deny_problems);
        for problem in &problems {
            log::warn!("{problem}");
        }
        let project = rules::Project::new(cwd);
        let grants = grants_file.map(|file| grants::Grants::new(file, &project.real));
        Self {
            store: Mutex::default(),
            allow: RwLock::new(allow),
            deny: RwLock::new(deny),
            project,
            grants,
            problems: RwLock::new(problems),
        }
    }

    /// Hot-reload `[permissions] allow` / `deny` rules without recreating the session.
    pub fn reload_rules(&self, config: &pled_harness_types::PermissionsConfig) {
        let (allow, mut problems) = rules::parse_list(&config.allow, "permissions.allow");
        let (deny, deny_problems) = rules::parse_list(&config.deny, "permissions.deny");
        problems.extend(deny_problems);
        for problem in &problems {
            log::warn!("{problem}");
        }
        *self.allow.write().unwrap_or_else(|p| p.into_inner()) = allow;
        *self.deny.write().unwrap_or_else(|p| p.into_inner()) = deny;
        *self.problems.write().unwrap_or_else(|p| p.into_inner()) = problems;
    }

    /// Raw text of the live `allow` and `deny` rule lists.
    pub fn rule_texts(&self) -> (Vec<String>, Vec<String>) {
        let allow = self
            .allow
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|r| r.text().to_string())
            .collect();
        let deny = self
            .deny
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|r| r.text().to_string())
            .collect();
        (allow, deny)
    }

    /// The deny rules' verdict on `call`.
    pub fn deny_verdict(&self, call: &rules::Call<'_>) -> rules::DenyVerdict {
        let deny = self.deny.read().unwrap_or_else(|p| p.into_inner());
        rules::deny_verdict(&deny, call, &self.project)
    }

    /// Whether the config's allow rules or this project's grants cover the
    /// whole of `call`. Reads the grants file, so call it only where a
    /// prompt would otherwise be shown.
    pub async fn allowed_by_rules(&self, call: &rules::Call<'_>) -> bool {
        if !call.liftable() {
            return false;
        }
        let granted = match &self.grants {
            Some(grants) => grants.load().await,
            None => Vec::new(),
        };
        let allow = self.allow.read().unwrap_or_else(|p| p.into_inner());
        let all: Vec<&rules::Rule> = allow.iter().chain(granted.iter()).collect();
        rules::allowed(&all, call, &self.project)
    }

    /// The rule an `AllowProject` answer would persist; `None` without a
    /// grants file or when the call cannot be granted that way.
    pub fn project_rule(&self, call: &rules::Call<'_>) -> Option<String> {
        self.grants.as_ref()?;
        rules::suggest(call)
    }

    /// Persist `rule` as a grant of this session's project.
    pub async fn grant_for_project(&self, rule: String) -> Result<(), grants::GrantError> {
        match &self.grants {
            Some(grants) => grants.add(rule).await,
            None => Err(grants::GrantError::Task(
                "project grants are not available in this session".to_string(),
            )),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PermissionStore> {
        self.store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn auto_denies_prompts(&self) -> bool {
        self.lock().headless_clients != 0
    }

    pub(crate) fn has_session_grants(&self) -> bool {
        !self.lock().allowed_for_session.is_empty()
    }

    pub fn is_allowed_for_session(&self, key: &str) -> bool {
        self.lock().allowed_for_session.contains(key)
    }

    pub fn allow_for_session(&self, key: String) {
        self.lock().allowed_for_session.insert(key);
    }

    pub fn session_grants(&self) -> Vec<String> {
        let mut grants: Vec<String> = self.lock().allowed_for_session.iter().cloned().collect();
        grants.sort();
        grants
    }

    pub fn remove_session_grant(&self, key: &str) -> bool {
        self.lock().allowed_for_session.remove(key)
    }

    pub fn clear_session_grants(&self) -> usize {
        let mut store = self.lock();
        let count = store.allowed_for_session.len();
        store.allowed_for_session.clear();
        count
    }

    /// Check the AllowSession cache and, on a miss, register the pending
    /// request — one atomic step, see [`PermissionStore`].
    pub fn register_or_cached(&self, req: PermissionRequest, key: &str) -> Registration {
        let mut store = self.lock();
        if store.allowed_for_session.contains(key) {
            return Registration::Granted;
        }
        match insert_pending(&mut store, req) {
            Some(rx) => Registration::Pending(rx),
            None => Registration::QueueFull,
        }
    }

    /// Register a pending request; `None` is returned when the cap is reached.
    pub fn register(
        &self,
        req: PermissionRequest,
    ) -> Option<oneshot::Receiver<PermissionResolution>> {
        insert_pending(&mut self.lock(), req)
    }

    /// Resolve a pending request. Returns false when unknown. `reason` rides
    /// along to the waiting call, the wire event and the transcript.
    pub fn resolve(
        &self,
        id: &PermissionId,
        decision: PermissionDecision,
        reason: Option<String>,
    ) -> bool {
        log::info!("permission decision: id={id} decision={decision:?} reason={reason:?}");
        match self.lock().pending.remove(id) {
            Some((_, tx)) => tx.send((decision, reason)).is_ok(),
            None => {
                log::warn!("permission decision for unknown id={id}");
                false
            }
        }
    }

    pub fn pending(&self) -> Vec<PermissionRequest> {
        self.lock()
            .pending
            .values()
            .map(|(req, _)| req.clone())
            .collect()
    }

    /// A clone of the pending request for `id` — `None` once resolved or
    /// cancelled (the entry is removed in both cases).
    pub fn get(&self, id: &PermissionId) -> Option<PermissionRequest> {
        self.lock().pending.get(id).map(|(req, _)| req.clone())
    }

    /// Drop a request without answering (agent stopped): the waiting tool sees Deny.
    pub fn cancel(&self, id: &PermissionId) -> bool {
        self.lock().pending.remove(id).is_some()
    }

    pub(crate) fn reassign_agent(&self, from: &AgentId, to: &AgentId) {
        let mut store = self.lock();
        for (request, _) in store.pending.values_mut() {
            if &request.agent == from {
                request.agent = to.clone();
            }
        }
    }

    /// Drop every request `agent` is still waiting on (interrupt/stop_agent).
    /// The requests are returned so the session can emit the resolution event.
    pub fn cancel_for_agent(&self, agent: &AgentId) -> Vec<PermissionRequest> {
        let mut store = self.lock();
        let ids: Vec<PermissionId> = store
            .pending
            .iter()
            .filter(|(_, (req, _))| &req.agent == agent)
            .map(|(id, _)| id.clone())
            .collect();
        let mut cancelled = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some((req, tx)) = store.pending.remove(&id) {
                let _ = tx.send((
                    PermissionDecision::Deny,
                    Some(CANCELLED_BY_AGENT_REASON.to_string()),
                ));
                cancelled.push(req);
            }
        }
        cancelled
    }
}

#[cfg(test)]
#[path = "permissions_tests.rs"]
mod permissions_tests;
