//! GUI adapter over `pled_harness_app::app` orchestration.
//!
//! Supplies [`GuiAppHooks`] so `ClientState` event folding, attach lifecycle, prompt barriers,
//! history/panel paging, and seq-gap resync reuse `pled-harness-app` directly.

use std::sync::Arc;
use std::time::Instant;

use pled_harness_app::action::Action;
use pled_harness_app::app::{
    AttachRequest, BgResponse as CoreBgResponse, OrchestrationHooks, dedup_actions,
};
use pled_harness_app::state::{
    AlertKind, ClientState, EventHooks, PanelTarget, RailState, SessionContext,
};
use pled_harness_client::{Client, ClientError};
use pled_harness_types::{AgentId, Config, LoginStage, Reply, Request};
use tokio::sync::mpsc;

use super::render_cache::{GuiRenderedDiff, GuiTranscriptRender};

/// GUI-specific background jobs carried inside `BgResponse::Frontend`.
pub enum GuiBgResponse {
    /// Durable tool args/result/patches returned by `Request::GetToolCall`.
    ToolCallDetails {
        context: SessionContext,
        call_id: pled_harness_types::CallId,
        result: Result<Reply, ClientError>,
    },
    /// One page of a call's whole output (`Request::ReadToolOutput`) for the viewer.
    ToolOutputPage {
        context: SessionContext,
        call_id: pled_harness_types::CallId,
        result: Result<Reply, ClientError>,
    },
    /// `Request::StatPaths` for the paths the transcript names.
    PathStats {
        context: SessionContext,
        asked: Vec<String>,
        result: Result<Reply, ClientError>,
    },
    /// One page of the file viewer's file (`Request::ReadPath`).
    PathPage {
        context: SessionContext,
        asked: String,
        result: Result<Reply, ClientError>,
    },
    /// The last lines of a background task's output (`Request::GetTaskOutput`) for its row.
    TaskTail {
        context: SessionContext,
        task: pled_harness_types::TaskId,
        result: Result<Reply, ClientError>,
    },
    /// Trailing transcript items fetched for the anchored `AgentPeek` popover.
    PeekHistory {
        context: SessionContext,
        agent: AgentId,
        result: Result<Reply, ClientError>,
    },
    /// Persisted config mutation completed on a blocking thread.
    ConfigUpdated {
        config: Box<Config>,
        notice: Option<String>,
        is_error: bool,
    },
    /// First run has no attached session for a session-scoped ConfigChecked reply.
    FirstRunConfig(pled_harness_app::state::ConfigCheck),
    /// Startup disk cache snapshot loaded off the UI thread.
    StartupCacheLoaded {
        snapshot: pled_harness_app::cache::CacheSnapshot,
    },
    /// Daemon runtime stats fetched for Settings › Daemon.
    RuntimeStats { result: Result<Reply, ClientError> },
    /// Result of validating & storing an API key (or custom provider) via `Request::SetApiKey`.
    ApiKeySaved {
        provider: String,
        config: Option<Box<Config>>,
        result: Result<Reply, ClientError>,
    },
    /// A credential-independent provider/model config write and reload.
    ProviderConfigSaved {
        provider: String,
        result: Result<Box<Config>, String>,
    },
    /// The newest session on a remote host, asked once after connecting: the window opens it.
    RemoteLatest {
        result: Result<Vec<pled_harness_types::SessionMeta>, ClientError>,
    },
    /// The images and files of a message were uploaded (or one failed): `request` is
    /// the message without them.
    UploadsDone {
        context: SessionContext,
        request: Box<Request>,
        host: String,
        send_now: bool,
        result: Result<
            (
                Vec<pled_harness_types::ImageSource>,
                Vec<pled_harness_types::FileAttachment>,
            ),
            super::file_upload::UploadFailure,
        >,
    },
    /// Daemon `VoiceStart` and local microphone capture both settled.
    VoiceReady {
        trigger: crate::voice::VoiceTrigger,
        result: Result<super::voice::VoiceReadyPayload, super::voice::VoiceStartFailure>,
    },
    /// RMS energy sample from the capture thread for the composer waveform meter.
    VoiceLevel {
        stream_id: String,
        level: f32,
        bytes: usize,
    },
    /// Live-mode VAD trailing-silence progress or end-of-utterance trigger.
    VoiceVad {
        stream_id: String,
        silence_progress: f32,
        end_of_utterance: bool,
    },
    /// Forwarding a captured audio chunk failed.
    VoiceChunkFailed { stream_id: String, message: String },
    /// Final transcription reply for `Request::VoiceFinish`.
    VoiceFinished {
        stream_id: String,
        result: Result<Reply, ClientError>,
    },
    /// A shareable setup `.toml` bundle finished applying in the background.
    SetupApplied {
        reports: Vec<pled_harness_setup::ItemReport>,
        config: Box<Config>,
        default_model: Option<pled_harness_types::ModelRoute>,
        default_effort: Option<pled_harness_types::Effort>,
    },
}

/// Concrete background response type flowing over the daemon bridge channel.
pub type GuiBg = CoreBgResponse<GuiBgResponse>;

/// Side effects captured during a single hook-wrapped `pled-harness-app` reducer call.
#[derive(Clone, Debug, Default)]
pub struct HookEffects {
    pub left_session: bool,
    pub context_cleared: bool,
    pub onboarding_started: bool,
    pub sessions_changed: bool,
    pub file_index_ready: bool,
    pub history_prepended: bool,
    pub questions_active: Option<bool>,
    pub finished_agents: Vec<AgentId>,
    pub alerts: Vec<(AlertKind, String)>,
    pub login_progress: Vec<(String, LoginStage)>,
    pub prompt_insertions: Vec<String>,
}

/// UI context snapshot passed into `pled-harness-app` event & orchestration hooks.
#[derive(Clone, Debug, Default)]
pub struct GuiHookContext {
    pub focused_panel_target: Option<PanelTarget>,
    pub highlighted_agent: Option<AgentId>,
}

/// Frontend hooks implementation for the desktop GUI.
pub struct GuiAppHooks {
    ctx: GuiHookContext,
    pub effects: HookEffects,
}

impl GuiAppHooks {
    pub fn new(ctx: GuiHookContext) -> Self {
        Self {
            ctx,
            effects: HookEffects::default(),
        }
    }
}

impl EventHooks for GuiAppHooks {
    fn focused_panel_target(&self) -> Option<PanelTarget> {
        self.ctx.focused_panel_target.clone()
    }

    fn highlighted_agent(&self, _rail: &RailState) -> Option<AgentId> {
        self.ctx.highlighted_agent.clone()
    }

    fn on_agent_finished(&mut self, agent: &AgentId) {
        self.effects.finished_agents.push(agent.clone());
    }

    fn on_questions_active(&mut self, active: bool) {
        self.effects.questions_active = Some(active);
    }

    fn on_context_cleared(&mut self) {
        self.effects.context_cleared = true;
    }

    fn on_alert(&mut self, kind: AlertKind, body: &str) {
        self.effects.alerts.push((kind, body.to_owned()));
    }

    fn on_login_progress(&mut self, provider: &str, stage: &LoginStage) {
        self.effects
            .login_progress
            .push((provider.to_owned(), stage.clone()));
    }
}

impl OrchestrationHooks for GuiAppHooks {
    type FrontendBg = GuiBgResponse;

    fn on_leave_session(&mut self) {
        self.effects.left_session = true;
    }

    fn on_prompt_inserted(&mut self, text: String) {
        self.effects.prompt_insertions.push(text);
    }

    fn reopen_model_picker_hint(&self) -> Option<String> {
        Some("Alt+M".to_owned())
    }

    fn on_onboarding_started(&mut self) -> Vec<Action> {
        self.effects.onboarding_started = true;
        vec![
            Action::Send(Request::ListAuth),
            Action::Send(Request::ListModels),
        ]
    }

    fn on_history_prepended(&mut self, shift: usize) {
        if shift > 0 {
            self.effects.history_prepended = true;
        }
    }

    fn on_sessions_changed(&mut self) {
        self.effects.sessions_changed = true;
    }

    fn on_file_index_ready(&mut self) {
        self.effects.file_index_ready = true;
    }
}

pub type GuiClientState = ClientState<GuiTranscriptRender, GuiRenderedDiff>;

pub fn spawn_attach_request(
    core: &mut GuiClientState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<GuiBg>,
    request: AttachRequest,
) {
    pled_harness_app::app::attach::spawn_attach_request(core, client, bg_tx, request);
}

pub fn dispatch_pending_attach_retry(
    core: &mut GuiClientState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<GuiBg>,
) {
    pled_harness_app::app::attach::dispatch_pending_attach_retry(core, client, bg_tx);
}

pub fn snapshot_actions_after_apply(
    core: &mut GuiClientState,
    ctx: GuiHookContext,
    had_pending_attach: bool,
    snapshot_landed: bool,
    snapshot_applied: bool,
) -> (Vec<Action>, HookEffects) {
    let hooks = GuiAppHooks::new(ctx);
    let actions = pled_harness_app::app::attach::snapshot_actions_after_apply(
        core,
        had_pending_attach,
        snapshot_landed,
        snapshot_applied,
        &hooks,
    );
    (actions, hooks.effects)
}

pub fn dispatch_action(
    act: Action,
    core: &mut GuiClientState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<GuiBg>,
    ctx: GuiHookContext,
) -> HookEffects {
    let mut hooks = GuiAppHooks::new(ctx);
    pled_harness_app::app::dispatch::dispatch_action(act, core, client, bg_tx, &mut hooks);
    hooks.effects
}

pub fn dispatch_global_refresh_action(
    act: Action,
    core: &mut GuiClientState,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<GuiBg>,
    ctx: GuiHookContext,
) -> HookEffects {
    let mut hooks = GuiAppHooks::new(ctx);
    pled_harness_app::app::dispatch::dispatch_global_refresh_action(
        act, core, client, bg_tx, &mut hooks,
    );
    hooks.effects
}

pub fn handle_core_bg_response(
    res: GuiBg,
    core: &mut GuiClientState,
    ctx: GuiHookContext,
) -> (Vec<Action>, HookEffects) {
    let mut hooks = GuiAppHooks::new(ctx);
    let actions = pled_harness_app::app::handle_bg_response(res, core, &mut hooks);
    (dedup_actions(actions), hooks.effects)
}

pub fn clear_list_loading(core: &mut GuiClientState) {
    pled_harness_app::app::resync::clear_list_loading(core);
}

pub fn take_resync_action(core: &mut GuiClientState, now: Instant) -> Option<Action> {
    pled_harness_app::app::resync::take_resync_action(core, now)
}

pub fn take_global_resync_actions(core: &mut GuiClientState, requested: bool) -> Vec<Action> {
    pled_harness_app::app::resync::take_global_resync_actions(core, requested)
}

/// Converts a drained [`pled_harness_app::state::PromptBatch`] into the matching [`Action`].
pub fn prompt_batch_action(batch: pled_harness_app::state::PromptBatch) -> Option<Action> {
    match batch.requests.len() {
        0 => None,
        1 => batch.requests.into_iter().next().map(Action::Send),
        _ => Some(Action::SendSequence {
            requests: batch.requests,
        }),
    }
}
