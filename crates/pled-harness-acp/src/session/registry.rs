//! Create, resume and evict daemon sessions in the manager’s LRU registry.

use super::*;

/// Position in `order` of the least recently used session that may be dropped,
/// or `None` when every one of them has a turn in flight. Kept out of the
/// manager so the choice can be tested without a daemon connection.
pub(super) fn evict_candidate(
    order: &VecDeque<HarnessSessionId>,
    is_busy: impl Fn(&HarnessSessionId) -> bool,
) -> Option<usize> {
    order.iter().position(|candidate| !is_busy(candidate))
}

/// Move `id` to the most-recently-used end of `order`, if it is there at all.
pub(super) fn touch_order(order: &mut VecDeque<HarnessSessionId>, id: &HarnessSessionId) {
    if let Some(pos) = order.iter().position(|existing| existing == id) {
        order.remove(pos);
        order.push_back(id.clone());
    }
}

const MAX_SESSIONS: usize = 64;

impl SessionManager {
    pub fn new(client_opts: ClientOptions) -> Self {
        Self {
            client_opts,
            sessions: RwLock::new(HashMap::new()),
            closed_sessions: Mutex::new(HashSet::new()),
            order: Mutex::new(VecDeque::new()),
            resume_lock: Mutex::new(()),
            max_sessions: MAX_SESSIONS,
            config_options_supported: AtomicBool::new(false),
            boolean_options_supported: AtomicBool::new(false),
        }
    }

    /// Stores the config-option capabilities negotiated at initialize.
    /// Initialize arrives once before any session request, so relaxed
    /// ordering is enough.
    pub fn set_config_caps(&self, caps: ConfigOptionCaps) {
        self.config_options_supported
            .store(caps.select, Ordering::Relaxed);
        self.boolean_options_supported
            .store(caps.boolean, Ordering::Relaxed);
    }

    fn config_caps(&self) -> ConfigOptionCaps {
        ConfigOptionCaps {
            select: self.config_options_supported.load(Ordering::Relaxed),
            boolean: self.boolean_options_supported.load(Ordering::Relaxed),
        }
    }

    /// Fetches the model catalog for the config options — only when the
    /// client uses them. Errors degrade to an empty list (the picker then
    /// shows just the current route) and never fail the session attach.
    async fn fetch_models(&self, client: &Client) -> Vec<ModelInfo> {
        if !self.config_options_supported.load(Ordering::Relaxed) {
            return Vec::new();
        }
        match client.list_models().await {
            Ok(models) => models,
            Err(e) => {
                log::warn!(
                    "list_models failed; model picker will show the current route only: {e}"
                );
                Vec::new()
            }
        }
    }

    /// Builds a `SessionState` around a freshly attached client: populates
    /// the config-option cache and returns the initial option list to embed
    /// in the session response when the client advertised support.
    async fn build_state(
        &self,
        id: HarnessSessionId,
        client: Client,
        events: EventReceiver,
        snapshot: &SessionSnapshot,
    ) -> (Arc<SessionState>, Option<Vec<SessionConfigOption>>) {
        let caps = self.config_caps();
        let context = client.event_context();
        let models = self.fetch_models(&client).await;
        let options = caps
            .select
            .then(|| session_config_options(&snapshot.meta, &models, caps));
        let session = Arc::new(SessionState::new(
            id,
            context,
            client,
            events,
            InitialSnapshotState::from(snapshot),
            SessionConfigState {
                meta: snapshot.meta.clone(),
                models,
            },
            caps,
        ));
        (session, options)
    }

    /// Inserts a session, evicting the least recently used one at capacity.
    ///
    /// A session with a turn in flight is never evicted: dropping it would close
    /// the daemon socket mid-turn and the editor would see the answer stop with
    /// no explanation. If every candidate is busy the map is left one over the
    /// cap instead, which is the lesser problem and is logged.
    pub(super) async fn insert(
        &self,
        id: HarnessSessionId,
        session: Arc<SessionState>,
    ) -> Arc<SessionState> {
        self.closed_sessions.lock().await.remove(&id);
        let mut order = self.order.lock().await;
        let mut sessions = self.sessions.write().await;

        if let Some(existing) = sessions.get(&id) {
            if existing.is_usable() {
                let existing = Arc::clone(existing);
                touch_order(&mut order, &id);
                return existing;
            }
            sessions.insert(id.clone(), Arc::clone(&session));
            touch_order(&mut order, &id);
            return session;
        }

        if sessions.len() >= self.max_sessions {
            let victim = evict_candidate(&order, |candidate| {
                sessions.get(candidate).is_some_and(|state| state.is_busy())
            });
            match victim {
                Some(pos) => {
                    if let Some(evicted) = order.remove(pos) {
                        sessions.remove(&evicted);
                        log::debug!("evicted least recently used ACP session {evicted}");
                    }
                }
                None => log::warn!(
                    "all {} ACP sessions have a turn in flight; keeping one over the cap",
                    self.max_sessions
                ),
            }
        }

        order.retain(|existing| existing != &id);
        order.push_back(id.clone());
        sessions.insert(id, Arc::clone(&session));
        session
    }

    /// Marks `id` as most recently used.
    async fn touch(&self, id: &HarnessSessionId) {
        let mut order = self.order.lock().await;
        touch_order(&mut order, id);
    }

    /// Gets an existing session or resumes it from the daemon if known.
    pub(super) async fn get_or_resume_with_snapshot(
        &self,
        id: &HarnessSessionId,
    ) -> Result<ResumeResult, AcpError> {
        if self.closed_sessions.lock().await.contains(id) {
            return Err(AcpError::SessionNotFound(id.to_string()));
        }
        let _resume_guard = self.resume_lock.lock().await;
        if self.closed_sessions.lock().await.contains(id) {
            return Err(AcpError::SessionNotFound(id.to_string()));
        }
        {
            let sessions = self.sessions.read().await;
            if let Some(session) = sessions.get(id)
                && session.is_usable()
            {
                let session = Arc::clone(session);
                drop(sessions);
                self.touch(id).await;
                return Ok(ResumeResult {
                    session,
                    snapshot: None,
                    config_options: None,
                });
            }
        }

        let (client, events) = Client::connect(self.client_opts.clone()).await?;
        let snapshot = client
            .attach(Attach::Resume {
                session: id.clone(),
            })
            .await?;
        let (session, options) = self
            .build_state(id.clone(), client, events, &snapshot)
            .await;
        let session = self.insert(id.clone(), session).await;
        Ok(ResumeResult {
            session,
            snapshot: Some(snapshot),
            config_options: options,
        })
    }

    pub async fn get_or_resume(
        &self,
        id: &HarnessSessionId,
    ) -> Result<Arc<SessionState>, AcpError> {
        Ok(self.get_or_resume_with_snapshot(id).await?.session)
    }

    /// Handles `session/new`.
    pub async fn new_session(
        &self,
        req: NewSessionRequest,
    ) -> Result<NewSessionResponse, AcpError> {
        let (client, events) = Client::connect(self.client_opts.clone()).await?;
        let snapshot = client
            .attach(Attach::New {
                cwd: req.cwd,
                model: None,
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            })
            .await?;

        let session_id = snapshot.meta.id.clone();
        let acp_id = session_id_to_acp(&session_id);
        let (session, config_options) = self
            .build_state(session_id.clone(), client, events, &snapshot)
            .await;
        self.insert(session_id, session).await;

        Ok(NewSessionResponse::new(acp_id)
            .modes(modes_state(snapshot.meta.mode))
            .config_options(config_options))
    }
}
