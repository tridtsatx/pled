//! Session opening logic: Attach::New, Attach::Resume, Attach::Latest.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use pled_harness_types::{Attach, SessionId};

use crate::CoreError;
use crate::core::{Core, SessionLease};
use crate::path_read::Caller;
use crate::session::Session;

mod history;
mod resume;

pub(crate) use history::load_subagent_history;

const ATTACH_LEASE_ATTEMPTS: usize = 3;

/// Who opens a session. A client resume recovers the turns a crash
/// interrupted and refreshes MCP tools. The startup cron restore does neither:
/// nobody is attached to see a recovered turn or answer its prompts, and no
/// MCP sweep should run per restored session. Its cron turns use the cached
/// MCP tool schemas, whose servers start on first call (`McpPool::call`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenFor {
    Client,
    Schedule,
}

/// Most sessions a starting daemon reopens for their cron jobs. Each is a full
/// resident session, as it was before the restart (an enabled job keeps its
/// session from eviction), so the count is capped; past it the sessions whose
/// newest job is oldest wait for a client to open them.
pub const MAX_SCHEDULED_SESSIONS: usize = 64;

impl Core {
    /// Reopen the stored sessions that have an enabled cron job, so the jobs
    /// keep firing across daemon restarts, upgrades and reboots without a client
    /// opening the session. The scheduler fires turns into its session, so the
    /// session itself has to be resident; a run missed while the daemon was down
    /// is not replayed (`start_scheduler`). Returns how many were reopened.
    pub async fn restore_scheduled_sessions(&self) -> usize {
        let mut ids = match self
            .deps
            .store
            .sessions_with_enabled_cron(MAX_SCHEDULED_SESSIONS + 1)
            .await
        {
            Ok(ids) => ids,
            Err(error) => {
                log::warn!("cannot list sessions with cron jobs: {error}");
                return 0;
            }
        };
        let left_out = ids.len() > MAX_SCHEDULED_SESSIONS;
        ids.truncate(MAX_SCHEDULED_SESSIONS);
        let mut restored = 0;
        for id in ids {
            let lock = self.session_lock(&id);
            let _guard = lock.lock().await;
            let attach = Attach::Resume {
                session: id.clone(),
            };
            match open_session_unlocked(self, attach, None, OpenFor::Schedule).await {
                Ok(_) => restored += 1,
                Err(error) => log::warn!("cannot reopen session {id} for its cron jobs: {error}"),
            }
        }
        if restored > 0 {
            log::info!("reopened {restored} session(s) for their cron jobs");
        }
        if left_out {
            log::warn!(
                "more than {MAX_SCHEDULED_SESSIONS} sessions have cron jobs; the rest fire once a client opens them"
            );
        }
        restored
    }

    /// Ensures a remote caller's `Attach::New` / `Attach::Latest` targets a non-root,
    /// non-secret directory matching or inside an existing session's canonical `cwd`.
    pub async fn authorize_remote_cwd(&self, cwd: &Path) -> Result<(), CoreError> {
        if cwd.as_os_str().is_empty() || cwd == Path::new("/") {
            return Err(CoreError::Invalid(
                "remote clients cannot open a session at the root directory".to_owned(),
            ));
        }
        let canonical = cwd.canonicalize().map_err(|_| {
            CoreError::Invalid(format!(
                "remote session directory does not exist: {}",
                cwd.display()
            ))
        })?;
        if canonical.parent().is_none() || !canonical.is_dir() {
            return Err(CoreError::Invalid(
                "remote session directory must be a non-root directory".to_owned(),
            ));
        }
        let raw_str = cwd.to_string_lossy();
        let canon_str = canonical.to_string_lossy();
        if pled_harness_risk::is_protected_read(&raw_str)
            || pled_harness_risk::is_protected_read(&canon_str)
            || pled_harness_risk::is_never_attachable(&raw_str)
            || pled_harness_risk::is_never_attachable(&canon_str)
        {
            return Err(CoreError::Invalid(
                "remote session directory holds protected secrets".to_owned(),
            ));
        }
        let resident_cwds: Vec<PathBuf> = self
            .sessions
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .values()
            .map(|session| session.meta().cwd)
            .collect();
        let mut allowed_roots: Vec<PathBuf> = resident_cwds
            .into_iter()
            .filter_map(|p| p.canonicalize().ok())
            .filter(|p| p.parent().is_some())
            .collect();
        for configured in &self.config().remote.allowed_roots {
            if let Ok(root) = configured.canonicalize()
                && root.parent().is_some()
                && root.is_dir()
            {
                allowed_roots.push(root);
            }
        }
        let mut cursor = None;
        for _ in 0..10 {
            let filter = pled_harness_store::SessionFilter {
                cwd: None,
                limit: pled_harness_types::MAX_SESSION_PAGE,
            };
            let page = self
                .deps
                .store
                .list_sessions_page(&filter, cursor.as_ref())
                .await?;
            for meta in page.sessions {
                if let Ok(root) = meta.cwd.canonicalize()
                    && root.parent().is_some()
                {
                    allowed_roots.push(root);
                }
            }
            if page.next_cursor.is_none() {
                break;
            }
            cursor = page.next_cursor;
        }
        if allowed_roots
            .iter()
            .any(|root| canonical == *root || canonical.starts_with(root))
        {
            Ok(())
        } else {
            Err(CoreError::Invalid(
                "remote clients may only open sessions inside an existing workspace directory"
                    .to_owned(),
            ))
        }
    }

    async fn check_remote_attach(&self, attach: &Attach, caller: Caller) -> Result<(), CoreError> {
        if caller != Caller::Remote {
            return Ok(());
        }
        match attach {
            Attach::New { cwd, .. } => self.authorize_remote_cwd(cwd).await,
            Attach::Latest { cwd } => self.authorize_remote_cwd(cwd).await,
            Attach::Resume { .. } => Ok(()),
        }
    }

    pub async fn open_session_with_id(
        &self,
        attach: Attach,
        session_id: SessionId,
    ) -> Result<SessionId, CoreError> {
        self.open_session_with_id_from(attach, session_id, Caller::Local)
            .await
    }

    pub async fn open_session_with_id_from(
        &self,
        attach: Attach,
        session_id: SessionId,
        caller: Caller,
    ) -> Result<SessionId, CoreError> {
        self.check_remote_attach(&attach, caller).await?;
        if let Attach::Latest { cwd } = &attach {
            return open_latest_with_id(self, cwd.clone(), session_id).await;
        }
        let lifecycle_lock = self.session_lock(&session_id);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        let idempotent_new = matches!(&attach, Attach::New { .. });
        let opened =
            open_session_unlocked(self, attach, Some(session_id.clone()), OpenFor::Client).await?;
        if idempotent_new {
            return Ok(self.bind_idempotent_session(&session_id, opened));
        }
        Ok(opened)
    }

    pub async fn open_attached(
        &self,
        attach: Attach,
    ) -> Result<(SessionId, SessionLease), CoreError> {
        self.open_attached_from(attach, Caller::Local).await
    }

    pub async fn open_attached_from(
        &self,
        attach: Attach,
        caller: Caller,
    ) -> Result<(SessionId, SessionLease), CoreError> {
        self.check_remote_attach(&attach, caller).await?;
        let mut attempts_left = ATTACH_LEASE_ATTEMPTS;
        loop {
            let id = open_session(self, attach.clone()).await?;
            attempts_left -= 1;
            match self.attach_lease(&id).await {
                Ok(lease) => return Ok((id, lease)),
                Err(error) if attempts_left == 0 => return Err(error),
                Err(_) => {}
            }
        }
    }

    fn idempotent_session(&self, identity: &SessionId) -> Option<SessionId> {
        self.idempotent_sessions
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(identity)
            .cloned()
    }

    fn bind_idempotent_session(&self, identity: &SessionId, session: SessionId) -> SessionId {
        self.idempotent_sessions
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .bind(identity, session)
    }
}

async fn open_latest_with_id(
    core: &Core,
    cwd: PathBuf,
    identity: SessionId,
) -> Result<SessionId, CoreError> {
    if let Some(session) = core.idempotent_session(&identity) {
        return open_session(core, Attach::Resume { session }).await;
    }
    if core.session(&identity).is_some() || core.deps.store.get_session(&identity).await?.is_some()
    {
        let session = open_session(
            core,
            Attach::Resume {
                session: identity.clone(),
            },
        )
        .await?;
        return Ok(core.bind_idempotent_session(&identity, session));
    }

    let filter = pled_harness_store::SessionFilter {
        cwd: Some(cwd.clone()),
        limit: 1,
    };
    let selected = core
        .deps
        .store
        .list_sessions(filter)
        .await?
        .into_iter()
        .next();
    let Some(selected) = selected else {
        let lifecycle_lock = core.session_lock(&identity);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        let session = open_session_unlocked(
            core,
            Attach::New {
                cwd,
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            },
            Some(identity.clone()),
            OpenFor::Client,
        )
        .await?;
        return Ok(core.bind_idempotent_session(&identity, session));
    };
    let session = open_session(
        core,
        Attach::Resume {
            session: selected.id,
        },
    )
    .await?;
    Ok(core.bind_idempotent_session(&identity, session))
}

pub(crate) async fn open_session(core: &Core, attach: Attach) -> Result<SessionId, CoreError> {
    // Timed here so the reading covers the whole open, lock included: a resume
    // that waits behind another attach is part of what the user waits for.
    let started = std::time::Instant::now();
    let opened = if let Attach::Resume { session } = &attach {
        let lifecycle_lock = core.session_lock(session);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        open_session_unlocked(core, attach, None, OpenFor::Client).await
    } else {
        open_session_unlocked(core, attach, None, OpenFor::Client).await
    };
    core.record_resume(started.elapsed());
    opened
}

async fn open_session_unlocked(
    core: &Core,
    attach: Attach,
    preallocated_id: Option<SessionId>,
    purpose: OpenFor,
) -> Result<SessionId, CoreError> {
    match attach {
        Attach::Latest { cwd } => {
            let filter = pled_harness_store::SessionFilter {
                cwd: Some(cwd.clone()),
                limit: 1,
            };
            let list = core.deps.store.list_sessions(filter).await?;
            if let Some(first) = list.into_iter().next() {
                Box::pin(open_session(core, Attach::Resume { session: first.id })).await
            } else {
                Box::pin(open_session(
                    core,
                    Attach::New {
                        cwd,
                        model: None,
                        effort: None,
                        mode: None,
                        profile: None,
                        max_turns: None,
                        max_budget_usd: None,
                    },
                ))
                .await
            }
        }
        Attach::New {
            cwd,
            model,
            effort,
            mode,
            profile,
            max_turns,
            max_budget_usd,
        } => {
            if let Some(id) = preallocated_id.as_ref()
                && (core.session(id).is_some() || core.deps.store.get_session(id).await?.is_some())
            {
                return Box::pin(open_session_unlocked(
                    core,
                    Attach::Resume {
                        session: id.clone(),
                    },
                    None,
                    purpose,
                ))
                .await;
            }
            if max_turns == Some(0) {
                return Err(CoreError::Invalid("max_turns must be at least 1".into()));
            }
            if let Some(budget) = max_budget_usd
                && (!budget.is_finite() || budget <= 0.0)
            {
                return Err(CoreError::Invalid(
                    "max_budget_usd must be a positive finite number".into(),
                ));
            }
            let model_route = model
                .or_else(|| core.providers().default_route())
                .or_else(|| core.config().default_route())
                .ok_or(CoreError::NoModel)?;
            core.providers().check_model_allowed(&model_route)?;
            let effort = effort.unwrap_or_else(|| {
                crate::profile::unset_effort(&core.config(), &core.providers(), &model_route)
            });
            let mode = mode.unwrap_or(core.config().permissions.default_mode);
            let git_branch = crate::prompt::git_branch(&cwd);
            let id = preallocated_id.unwrap_or_else(SessionId::generate);
            let now = pled_harness_types::now_ms();

            let meta = pled_harness_types::SessionMeta {
                id: id.clone(),
                name: None,
                cwd: cwd.clone(),
                git_branch,
                git_dirty: None,
                created_at_ms: now,
                updated_at_ms: now,
                model: model_route.clone(),
                effort,
                auto_effort: pled_harness_types::AutoEffortMode::Off,
                mode,
                first_prompt: None,
                zdr: false,
                pinned: false,
                fusion: None,
                attached: Vec::new(),
                parent_session: None,
                branched_from_seq: None,
            };
            let session_model = meta.model.clone();
            core.deps.store.upsert_session(&meta).await?;

            // Attach must not wait on MCP servers starting: the session opens
            // with schema-cached MCP tools only, and the detached refresh
            // swaps the full set into `session.tools`/agents once it lands.
            let mut session_tools = core.deps.tools.clone();
            for tool in core.get_mcp_tools_cached() {
                session_tools.register(tool);
            }

            let main_info = pled_harness_types::AgentInfo {
                id: pled_harness_types::AgentId::main(),
                name: "main".to_string(),
                kind: pled_harness_types::AgentKind::Main,
                status: pled_harness_types::AgentStatus::Idle,
                activity: None,
                started_at_ms: now,
                finished_at_ms: None,
                tokens_in: 0,
                tokens_out: 0,
                model: model_route.clone(),
                effort,
                parent: None,
                summary: None,
                error: None,
            };
            core.deps.store.upsert_agent(&id, &main_info, None).await?;

            let main_agent = Arc::new(crate::agent::Agent::new(
                pled_harness_types::AgentId::main(),
                main_info,
                crate::agent::History::default(),
                pled_harness_tools::orchestrator_tools(&session_tools, false),
                core.deps.config.session.history_page,
                None,
            ));

            let mut agents = BTreeMap::new();
            agents.insert(pled_harness_types::AgentId::main(), main_agent);

            let skills = session_skills(core, &meta.cwd);
            let config = core.config();
            let permissions = crate::permissions::PermissionState::new(
                &config.permissions,
                &meta.cwd,
                Some(crate::permissions::grants::Grants::default_file(
                    &core.deps.paths.config_file,
                )),
            );
            let session = Arc::new(Session {
                id: id.clone(),
                meta: RwLock::new(meta),
                agents: RwLock::new(agents),
                agent_aliases: std::sync::Mutex::new(HashMap::new()),
                plan: RwLock::new(pled_harness_types::Plan::default()),
                usage: RwLock::new(pled_harness_types::UsageTotals::default()),
                permissions,
                questions: crate::questions::QuestionState::default(),
                events: crate::transcript::EventSink::new(),
                tasks: core.deps.tasks.clone(),
                git_mark: Default::default(),
                fusion_team: Default::default(),
                plan_write: Default::default(),
                meta_write: Default::default(),
                uploads_root: Some(core.deps.paths.uploads_dir()),
                store: core.deps.store.clone(),
                submit_lock: tokio::sync::Mutex::new(()),
                closed: std::sync::atomic::AtomicBool::new(false),
                beginner_mode: std::sync::atomic::AtomicBool::new(config.ui.beginner_mode),
                recovery_admissions: std::sync::Mutex::new(VecDeque::new()),
                config,
                providers: core.providers(),
                tools: RwLock::new(session_tools),
                mcp: core.deps.mcp.clone(),
                plugins: core.plugins(),
                app_version: core.deps.app_version.clone(),
                skills,
                scheduler: crate::schedule::Scheduler::new(),
                ledger: crate::ledger::FileLedger::new(),
                settings_lock: tokio::sync::Mutex::new(()),
                efforts_cache: Default::default(),
                model_flags: RwLock::new(
                    pled_harness_config::load_prefs(&core.deps.paths).model_flags,
                ),
                global_events: core.global_events.clone(),
                idle_watch: crate::core::IdleWatch::attach(core),
            });
            session.seed_context_window();

            start_scheduler(&session).await;
            crate::permissions::notify_rule_problems(&session);
            if let Ok(mut sessions) = core.sessions.write() {
                if let Some(existing) = sessions.get(&id) {
                    return Ok(existing.id.clone());
                }
                crate::profile::set_session_controls(&id, profile, max_turns, max_budget_usd);
                if max_budget_usd.is_some()
                    && session.billing_pricing(&session_model).is_none()
                    && let Some(main_agent) = session.main_agent()
                {
                    let model_route = &session_model;
                    let reason = if matches!(
                        session.route_pricing(model_route).map(|(kind, _)| kind),
                        Some(pled_harness_types::PriceKind::PlanReference)
                    ) {
                        "subscription plan has no metered USD rate"
                    } else {
                        "model has no metered USD pricing"
                    };
                    session.emit_notice(
                        &main_agent,
                        pled_harness_types::ToastLevel::Warn,
                        format!(
                            "--max-budget-usd has no effect on '{model_route}': {reason} (set [pricing] in config to meter it)"
                        ),
                    );
                }
                sessions.insert(id.clone(), session);
            }
            core.spawn_mcp_tools_refresh();

            Ok(id)
        }
        Attach::Resume {
            session: session_id,
        } => resume::resume_session(core, session_id, purpose).await,
    }
}

/// Load the session's persisted cron jobs and start the one task that fires both
/// them and its monitors. A resumed session keeps the jobs it had; their next run
/// is recomputed from now, so a daemon that was down does not replay every missed
/// firing at once.
async fn start_scheduler(session: &Arc<Session>) {
    let now = pled_harness_types::time::now_ms();
    match session.store.list_cron_jobs(&session.id).await {
        Ok(jobs) => session.scheduler.load_jobs(jobs, now),
        Err(e) => log::warn!("failed to load cron jobs for {}: {e}", session.id),
    }
    session.scheduler.start(Arc::downgrade(session));
}

/// The session's skills: its project's skill dirs over the daemon registry,
/// or nothing at all when `[skills] enabled = false`.
fn session_skills(core: &Core, cwd: &std::path::Path) -> pled_harness_skills::SkillOverlay {
    if core.config().skills.enabled {
        pled_harness_skills::SkillOverlay::for_project(core.deps.skills.clone(), cwd)
    } else {
        pled_harness_skills::SkillOverlay::default()
    }
}

#[cfg(test)]
#[path = "open_remote_tests.rs"]
mod open_remote_tests;
