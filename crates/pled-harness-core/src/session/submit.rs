//! Prepare attachments and persist user messages before starting or steering a turn.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use pled_harness_types::{AgentId, TurnId};

use super::Session;
use crate::CoreError;
use crate::agent::Agent;

impl Session {
    /// Start a turn on the main agent, or queue a steer injection when a turn is
    /// running. Persists the user message. Returns immediately.
    pub async fn submit_user_message(self: &Arc<Self>, text: String) -> Result<(), CoreError> {
        self.submit_user_message_inner(
            text,
            Vec::new(),
            Vec::new(),
            None,
            crate::path_read::Caller::Local,
        )
        .await
        .map(|_| ())
    }

    /// `submit_user_message` with client attachments (base64 images). They are
    /// validated, prepared and stored in the image store before any state
    /// changes, so a rejected image leaves history untouched; history then
    /// carries them as `ImageSource::Stored` blocks (metadata only).
    pub async fn submit_user_message_with(
        self: &Arc<Self>,
        text: String,
        attachments: Vec<pled_harness_types::Attachment>,
    ) -> Result<(), CoreError> {
        let sources = self.prepare_attachments(attachments).await?;
        self.submit_user_message_with_images(text, sources).await
    }

    /// Validate client attachments against the session model (it must accept
    /// images), prepare them and put them in the image store. Nothing is stored
    /// when any one fails.
    pub async fn prepare_attachments(
        &self,
        attachments: Vec<pled_harness_types::Attachment>,
    ) -> Result<Vec<pled_harness_types::ImageSource>, CoreError> {
        if attachments.is_empty() {
            return Ok(Vec::new());
        }
        let route = self.meta().model;
        let provider = self.providers.resolve(&route).await?;
        if !provider.model_info(&route.model).supports_vision {
            return Err(CoreError::Invalid(format!(
                "model {} does not accept images",
                route.model
            )));
        }
        let images = crate::attach::store_attachments(attachments).await?;
        Ok(images
            .iter()
            .map(pled_harness_types::ImageSource::stored)
            .collect())
    }

    /// Store prompt images given as a path, raw bytes, or upload (see `attach::store_sources`)
    /// so the persisted message holds `ImageSource::Stored` blocks. A model without
    /// vision never fails the message over an image: it gets the text placeholder
    /// the providers render for any image it cannot take.
    pub async fn prepare_images(
        &self,
        images: Vec<pled_harness_types::ImageSource>,
        uploads: Option<crate::uploads::UploadStore>,
    ) -> Result<Vec<pled_harness_types::ImageSource>, CoreError> {
        if images.iter().all(|source| source.image_ref().is_some()) {
            return Ok(images);
        }
        let route = self.meta().model;
        let vision = match self.providers.resolve(&route).await {
            Ok(provider) => provider.model_info(&route.model).supports_vision,
            Err(_) => false,
        };
        crate::attach::store_sources(images, vision, uploads).await
    }

    /// [`submit_user_message`](Self::submit_user_message) plus image attachments:
    /// each `ImageSource` is appended to the persisted user message as a
    /// `ContentBlock::Image` so providers can encode it (or degrade it to a
    /// placeholder when the model lacks vision).
    pub async fn submit_user_message_with_images(
        self: &Arc<Self>,
        text: String,
        images: Vec<pled_harness_types::ImageSource>,
    ) -> Result<(), CoreError> {
        self.submit_user_message_inner(
            text,
            images,
            Vec::new(),
            None,
            crate::path_read::Caller::Local,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn submit_user_message_with_images_idempotent(
        self: &Arc<Self>,
        text: String,
        images: Vec<pled_harness_types::ImageSource>,
        message_id: String,
        fingerprint: u64,
    ) -> Result<(), CoreError> {
        self.submit_user_message_inner(
            text,
            images,
            Vec::new(),
            Some((message_id, fingerprint)),
            crate::path_read::Caller::Local,
        )
        .await
        .map(|_| ())
    }

    /// The submit every path ends in. `files` are the attachments the daemon resolved: the
    /// model reads one reference line each after the text, the message stores them
    /// (`MessageMeta::files`) and the transcript shows them as chips.
    pub(crate) async fn submit_user_message_inner(
        self: &Arc<Self>,
        text: String,
        images: Vec<pled_harness_types::ImageSource>,
        files: Vec<pled_harness_types::FileRef>,
        admission: Option<(String, u64)>,
        caller: crate::path_read::Caller,
    ) -> Result<(), CoreError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        // Run `user_prompt_submit` BEFORE acquiring `submit_lock` so slow or
        // blocking hooks never stall concurrent agent/stop/clear operations.
        let hook_context = match crate::hooks::user_prompt_submit(self, &text).await {
            crate::hooks::UserPromptDecision::Allow { context } => context,
            crate::hooks::UserPromptDecision::Block(reason) => {
                return Err(CoreError::Invalid(format!(
                    "user_prompt_submit hook blocked submission: {reason}"
                )));
            }
        };
        let _submit_guard = self.submit_lock.lock().await;
        // A message without an id of its own gets one nobody can retry, so what its
        // fingerprint says about the files does not matter.
        let admission = admission.or_else(|| {
            Some((
                format!("internal-{}", TurnId::generate()),
                crate::core::user_message_fingerprint(&text, &images),
            ))
        });
        if self.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        let main = self
            .main_agent()
            .ok_or_else(|| CoreError::AgentNotFound(AgentId::main()))?;
        if main.stop_requested() {
            return Err(CoreError::Invalid("session is closed".into()));
        }
        main.clear_user_interrupt();

        if let Some((message_id, fingerprint)) = admission.as_ref()
            && let Some(existing) = self
                .store
                .get_message_admission(&self.id, message_id)
                .await?
        {
            if existing.fingerprint != *fingerprint {
                return Err(CoreError::Invalid(format!(
                    "message_id {message_id:?} was already used with different content"
                )));
            }
            if existing.state != pled_harness_store::MessageAdmissionState::Terminal
                || existing.message_id.starts_with("acp-")
            {
                let owner = self
                    .agent_for_host(&existing.agent)
                    .ok_or_else(|| CoreError::AgentNotFound(existing.agent.clone()))?;
                self.redrive_admission(&owner, &existing).await?;
            }
            return Ok(());
        }

        if let Some(limit_msg) = self.check_limits() {
            return Err(CoreError::Invalid(limit_msg));
        }

        // Hard isolation: while ZDR is active the chat endpoint must be a
        // `zdr_capable` route. Normally the enable flow picks one first; this
        // guards resumes and flag removals.
        let meta = self.meta();
        self.providers.check_zdr(&meta.model)?;
        if self.zdr_active() && !self.route_zdr_capable(&meta.model.to_string()) {
            return Err(CoreError::Invalid(format!(
                "zdr_blocked: current model {} is not ZDR-capable; pick a ZDR model or disable session ZDR",
                meta.model
            )));
        }
        drop(meta);

        // Stored images (client attachments) also get their own transcript row.
        let stored_images: Vec<pled_harness_types::ImageRef> = images
            .iter()
            .filter_map(|source| source.image_ref())
            .collect();

        let cwd = self.meta().cwd;
        let expanded_text = match caller {
            crate::path_read::Caller::Remote => text.clone(),
            crate::path_read::Caller::Local => {
                let text_for_expand = text.clone();
                let cap = self.config.context.tool_output_cap_chars;
                tokio::task::spawn_blocking(move || {
                    crate::expand::expand_user_message(&text_for_expand, &cwd, cap)
                })
                .await
                .unwrap_or_else(|_| text.clone())
            }
        };

        let expanded_text = pled_harness_types::with_reference_block(expanded_text, &files);
        let expanded_text = match hook_context {
            Some(ctx) => format!("{expanded_text}\n\n<system-reminder>{ctx}</system-reminder>"),
            None => expanded_text,
        };
        let mut content = vec![pled_harness_types::ContentBlock::Text {
            text: expanded_text,
        }];
        content.extend(
            images
                .into_iter()
                .map(|source| pled_harness_types::ContentBlock::Image { source }),
        );
        let mut message = pled_harness_types::Message::new(pled_harness_types::Role::User, content);
        message.meta.files = files.clone();
        if let Some(max_seq) = self.store.max_message_seq(&self.id, &main.id()).await? {
            let mut history = main.history.lock().unwrap_or_else(|p| p.into_inner());
            history.next_seq = history.next_seq.max(max_seq.saturating_add(1));
        }
        let reservation = match admission.as_ref() {
            Some((message_id, _)) => {
                main.reserve_user_message_with_admission(message, message_id.clone())
            }
            None => main.reserve_user_message(message),
        };
        let admission_result = match admission.as_ref() {
            None => self
                .store
                .append_message(
                    &self.id,
                    &main.id(),
                    reservation.seq(),
                    reservation.message(),
                )
                .await
                .map(|_| pled_harness_store::MessageAdmissionResult::Appended),
            Some((message_id, fingerprint)) => {
                let turn_id = format!("trn_{message_id}");
                self.store
                    .append_user_message_with_turn(
                        &self.id,
                        &main.id(),
                        reservation.seq(),
                        message_id,
                        *fingerprint,
                        Some(turn_id.as_str()),
                        reservation.message(),
                    )
                    .await
            }
        };
        match admission_result {
            Ok(pled_harness_store::MessageAdmissionResult::Appended) => {}
            Ok(pled_harness_store::MessageAdmissionResult::Duplicate) => {
                main.rollback_user_message(&reservation);
                if let Some(message_id) = admission.as_ref().map(|(message_id, _)| message_id)
                    && let Some(existing) = self
                        .store
                        .get_message_admission(&self.id, message_id)
                        .await?
                {
                    let owner = self
                        .agent_for_host(&existing.agent)
                        .ok_or_else(|| CoreError::AgentNotFound(existing.agent.clone()))?;
                    self.redrive_admission(&owner, &existing).await?;
                }
                return Ok(());
            }
            Ok(pled_harness_store::MessageAdmissionResult::Conflict) => {
                main.rollback_user_message(&reservation);
                let message_id = admission
                    .as_ref()
                    .map(|(message_id, _)| message_id.as_str())
                    .unwrap_or_default();
                return Err(CoreError::Invalid(format!(
                    "message_id {message_id:?} was already used with different content"
                )));
            }
            Err(error) => {
                main.rollback_user_message(&reservation);
                return Err(error.into());
            }
        }
        reservation.persist();
        // The message is in: only now do the files it carries become ones the main agent's
        // read-only tools take without the secret-file prompt (`touch` below stores that
        // with the session). A refused or conflicting message grants nothing.
        self.allow_attached(&files);

        // `history_before_turn` is the detach baseline: history as it stood
        // before the user message that started the next turn. Snapshot it
        // whenever none is pending — not only when the agent is idle: a submit
        // landing mid-turn (steer) or in the post-block gap still precedes
        // the turn that will consume this message, and only here is the
        // pre-message history still known.
        {
            let mut hbt = main
                .history_before_turn
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if hbt.is_none() {
                *hbt = Some(
                    main.history
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone(),
                );
            }
        }

        let item = pled_harness_types::TranscriptItem {
            seq: crate::transcript::store_item_seq(reservation.seq(), 0),
            agent: main.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: pled_harness_types::TranscriptKind::User { text: text.clone() },
        };
        main.transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert_message(item.clone(), reservation.seq());
        self.events.emit(pled_harness_types::Event::ItemAdded(item));

        // Rows after the text, in the order `history_to_items` rebuilds them: images, then files.
        let mut rows = Vec::new();
        if !stored_images.is_empty() {
            rows.push(pled_harness_types::TranscriptKind::Images {
                images: stored_images,
            });
        }
        if !files.is_empty() {
            rows.push(pled_harness_types::TranscriptKind::Files { files });
        }
        for (index, kind) in rows.into_iter().enumerate() {
            let item = pled_harness_types::TranscriptItem {
                seq: crate::transcript::store_item_seq(reservation.seq(), index + 1),
                agent: main.id(),
                ts_ms: pled_harness_types::now_ms(),
                kind,
            };
            main.transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert_message(item.clone(), reservation.seq());
            self.events.emit(pled_harness_types::Event::ItemAdded(item));
        }

        {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            if meta.first_prompt.is_none() {
                meta.first_prompt = Some(text.clone());
            }
        }
        self.touch();

        let _ = self
            .plugins
            .run_hooks(&pled_harness_plugin::HookEvent::OnMessage {
                role: "user".to_string(),
                text: text.clone(),
            })
            .await;

        crate::turn::lifecycle::start_turn_or_steer(
            self.clone(),
            main,
            admission
                .as_ref()
                .map(|(message_id, _)| message_id.as_str()),
        )
        .await?;

        Ok(())
    }

    pub(crate) async fn append_agent_message(
        &self,
        agent: &Agent,
        seq: u64,
        message: &pled_harness_types::Message,
    ) -> Result<(), CoreError> {
        let _guard = agent.message_write_lock.clone().lock_owned().await;
        self.store
            .append_message(&self.id, &agent.id(), seq, message)
            .await?;
        Ok(())
    }
}
