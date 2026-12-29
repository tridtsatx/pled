//! Restore resident sessions and recover interrupted client work.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, RwLock};

use pled_harness_types::SessionId;

use crate::CoreError;
use crate::core::Core;
use crate::session::Session;

use super::history::{MAIN_HISTORY_PAGES, hydrate_agent_history, resume_window};
use super::{OpenFor, load_subagent_history, session_skills, start_scheduler};

pub(super) async fn resume_session(
    core: &Core,
    session_id: SessionId,
    purpose: OpenFor,
) -> Result<SessionId, CoreError> {
    if let Some(existing) = core.session(&session_id) {
        if purpose == OpenFor::Client && core.take_deferred_recovery(&session_id) {
            recover_for_client(core, &existing).await;
        }
        return Ok(existing.id.clone());
    }

    let meta = core
        .deps
        .store
        .get_session(&session_id)
        .await?
        .ok_or_else(|| CoreError::SessionNotFound(session_id.clone()))?;

    let plan = core
        .deps
        .store
        .load_plan(&session_id)
        .await
        .unwrap_or_default();

    let mut usage = core.deps.store.usage_totals(&session_id).await?;
    if usage.unpriced_requests > 0
        && let Some(ref_index) = core.providers().reference().snapshot()
        && let Ok(routes) = core.deps.store.session_unbilled_routes(&session_id).await
    {
        let mut est_total = 0.0_f64;
        let mut priced_requests = 0_u32;
        for bucket in routes {
            let (provider, model) = bucket
                .route
                .split_once('/')
                .unwrap_or(("unknown", bucket.route.as_str()));
            let Some(pricing) = ref_index.reference_api_price(provider, model) else {
                continue;
            };
            let u = pled_harness_types::Usage {
                input_tokens: bucket.input_tokens,
                output_tokens: bucket.output_tokens,
                cache_read_tokens: bucket.cache_read_tokens,
                cache_write_tokens: bucket.cache_write_tokens,
                reasoning_tokens: 0,
            };
            let cost = pricing.prices_at(0).cost_usd(&u);
            if cost.is_finite() && cost > 0.0 {
                est_total += cost;
                priced_requests = priced_requests.saturating_add(bucket.unpriced_requests);
            }
        }
        if est_total > 0.0 {
            usage.estimated_api_cost_usd = Some(est_total);
            usage.unpriced_requests = usage.unpriced_requests.saturating_sub(priced_requests);
        }
    }

    let mut stored_agents = core.deps.store.agents_with_restore(&session_id).await?;
    let persisted_tasks = core.deps.store.list_tasks(&session_id).await?;
    let mut hydrated_tasks = Vec::with_capacity(persisted_tasks.len());
    let mut stale_tasks = Vec::new();
    for mut task in persisted_tasks {
        if task.status == pled_harness_types::TaskStatus::Running {
            task.status = pled_harness_types::TaskStatus::Killed;
            task.ended_at_ms.get_or_insert(pled_harness_types::now_ms());
            stale_tasks.push(task.clone());
        }
        hydrated_tasks.push(task);
    }
    core.deps.tasks.hydrate(hydrated_tasks);

    // Same cache-only rule as `Attach::New` — resuming must not start
    // MCP servers on the attach path either.
    let mut session_tools = core.deps.tools.clone();
    for tool in core.get_mcp_tools_cached() {
        session_tools.register(tool);
    }

    let main_id = pled_harness_types::AgentId::main();
    let compaction = core
        .deps
        .store
        .load_compaction(&session_id, &main_id)
        .await?;
    let main_hydrated = hydrate_agent_history(
        &core.deps.store,
        &session_id,
        &main_id,
        compaction,
        resume_window(core.deps.config.session.history_page, MAIN_HISTORY_PAGES),
        None,
    )
    .await?;
    let main_history = main_hydrated.history;

    // The transcript keeps a bounded tail, so only that tail is worth
    // rendering into items: converting the whole history and letting the
    // cap evict most of it was work thrown away on every resume.
    let tail_cap = core.deps.config.session.history_page as usize * 2;
    let mut transcript_state =
        crate::transcript::TranscriptState::from_rows(&main_id, &main_hydrated.ui_rows, tail_cap);
    if main_hydrated.ui_rows.is_empty() && main_history.next_seq > 0 {
        transcript_state.seed_from_store(main_history.next_seq);
    }

    let mut agents = BTreeMap::new();
    let (mut main_info, main_restore) = stored_agents
        .iter()
        .position(|(info, _)| info.id.is_main())
        .map(|index| stored_agents.swap_remove(index))
        .unwrap_or_else(|| {
            let now = pled_harness_types::now_ms();
            (
                pled_harness_types::AgentInfo {
                    id: pled_harness_types::AgentId::main(),
                    name: "main".to_string(),
                    kind: pled_harness_types::AgentKind::Main,
                    status: pled_harness_types::AgentStatus::Idle,
                    activity: None,
                    started_at_ms: now,
                    finished_at_ms: None,
                    tokens_in: 0,
                    tokens_out: 0,
                    model: meta.model.clone(),
                    effort: meta.effort,
                    parent: None,
                    summary: None,
                    error: None,
                },
                Default::default(),
            )
        });
    // Meta is authoritative for the session route/effort; agent rows
    // written before `set_model` propagated to agents hold a stale
    // snapshot that would otherwise resume the old model.
    main_info.model = meta.model.clone();
    main_info.effort = meta.effort;
    main_info.status = pled_harness_types::AgentStatus::Idle;
    main_info.activity = None;
    main_info.error = None;
    main_info.finished_at_ms = None;

    let main_agent = Arc::new(crate::agent::Agent::new_with_transcript(
        pled_harness_types::AgentId::main(),
        main_info,
        main_history,
        pled_harness_tools::orchestrator_tools(&session_tools, meta.fusion.is_some()),
        transcript_state,
        None,
    ));
    main_agent.set_persisted_external_session(main_restore.external_session);
    agents.insert(pled_harness_types::AgentId::main(), main_agent);

    let mut stale_subagents = Vec::new();
    for (mut sub_info, restore) in stored_agents {
        // An agent that reported dropped its history right then (the
        // turn lifecycle clears it), and `agent send` reloads it on
        // demand (`rpc::resume`). Resume keeps it the same way rather
        // than reading every finished agent's window, one after another,
        // before the session opens. A stale live agent never reported,
        // and a stopped one keeps its history for `continue`.
        let reported = {
            use pled_harness_types::AgentStatus;
            match sub_info.status {
                AgentStatus::Finished | AgentStatus::Failed => true,
                AgentStatus::Idle
                | AgentStatus::Thinking
                | AgentStatus::RunningTool
                | AgentStatus::WaitingApproval
                | AgentStatus::WaitingParent
                | AgentStatus::Stopped => false,
            }
        };
        if sub_info.status.is_live() {
            sub_info.status = pled_harness_types::AgentStatus::Finished;
            stale_subagents.push(sub_info.clone());
        }
        let sub_history = if reported {
            crate::agent::History::default()
        } else {
            load_subagent_history(
                &core.deps.store,
                &session_id,
                &sub_info.id,
                restore.prompt.clone(),
                core.deps.config.session.history_page,
            )
            .await?
        };
        // The set it was narrowed to at spawn; the default for rows
        // that carry none (older ones, a detached turn).
        let names = restore
            .tools
            .unwrap_or_else(|| pled_harness_tools::subagent_tool_names(&session_tools));
        let id = sub_info.id.clone();
        let sub_agent = Arc::new(crate::agent::Agent::new(
            id.clone(),
            sub_info,
            sub_history,
            // Depth 1 holds whatever the row says.
            session_tools.subset(
                names
                    .iter()
                    .map(String::as_str)
                    .filter(|name| *name != pled_harness_tools::builtin::agent::NAME),
            ),
            core.deps.config.session.history_page,
            restore.prompt,
        ));
        if reported {
            sub_agent.seed_history_floor(Some(crate::transcript::STORE_END));
        }
        // Who stopped it outlives the daemon: an agent the user
        // stopped stays the user's to resume.
        if let Some(origin) = restore
            .stopped_by
            .as_deref()
            .and_then(crate::rpc::StopOrigin::parse)
        {
            sub_agent.mailbox.note_stop(&sub_agent, origin);
        }
        sub_agent.set_persisted_external_session(restore.external_session);
        agents.insert(id, sub_agent);
    }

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
        id: session_id.clone(),
        meta: RwLock::new(meta),
        agents: RwLock::new(agents),
        agent_aliases: std::sync::Mutex::new(HashMap::new()),
        plan: RwLock::new(plan),
        usage: RwLock::new(usage),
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
        model_flags: RwLock::new(pled_harness_config::load_prefs(&core.deps.paths).model_flags),
        global_events: core.global_events.clone(),
        idle_watch: crate::core::IdleWatch::attach(core),
    });
    session.seed_context_window();
    session.seed_resumed_context().await;

    start_scheduler(&session).await;
    crate::permissions::notify_rule_problems(&session);
    let (session, inserted) = {
        let mut sessions = core.sessions.write().unwrap_or_else(|p| p.into_inner());
        insert_if_absent(&mut sessions, session_id.clone(), session)
    };
    if !commit_resume_statuses(
        &core.deps.store,
        &session_id,
        inserted,
        stale_tasks,
        stale_subagents,
    )
    .await
    {
        return Ok(session.id.clone());
    }
    match purpose {
        OpenFor::Client => {
            core.take_deferred_recovery(&session_id);
            recover_for_client(core, &session).await;
        }
        OpenFor::Schedule => {
            core.deferred_recovery
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(session_id.clone());
        }
    }

    Ok(session.id.clone())
}

/// What a client's resume does once the session is resident: redrive the
/// turns a crash left admitted but unanswered, and refresh MCP tools.
async fn recover_for_client(core: &Core, session: &Arc<Session>) {
    if let Err(error) = session.recover_message_admissions().await {
        log::warn!(
            "failed to recover message admissions for {}: {error}",
            session.id
        );
    }
    core.spawn_mcp_tools_refresh();
}

impl Core {
    /// Whether `session` still waits for the recovery the cron restore skipped;
    /// clears the mark.
    fn take_deferred_recovery(&self, session: &SessionId) -> bool {
        self.deferred_recovery
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session)
    }
}

async fn commit_resume_statuses(
    store: &pled_harness_store::Store,
    session_id: &SessionId,
    inserted: bool,
    tasks: Vec<pled_harness_types::TaskInfo>,
    subagents: Vec<pled_harness_types::AgentInfo>,
) -> bool {
    if !inserted {
        return false;
    }
    // The session is already resident and the in-memory state is correct, so a
    // failed write is logged, not propagated: the next close rewrites the rows.
    for task in tasks {
        if let Err(error) = store.upsert_task(&task).await {
            log::warn!(
                "failed to persist stale task {} of session {session_id} on resume: {error}",
                task.id
            );
        }
    }
    for info in subagents {
        if let Err(error) = store.upsert_agent(session_id, &info, None).await {
            log::warn!(
                "failed to persist stale subagent {} of session {session_id} on resume: {error}",
                info.id
            );
        }
    }
    true
}

fn insert_if_absent<T>(
    sessions: &mut BTreeMap<SessionId, Arc<T>>,
    id: SessionId,
    candidate: Arc<T>,
) -> (Arc<T>, bool) {
    match sessions.entry(id) {
        std::collections::btree_map::Entry::Occupied(entry) => (entry.get().clone(), false),
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(candidate.clone());
            (candidate, true)
        }
    }
}

#[cfg(test)]
#[path = "../open_tests.rs"]
mod tests;
