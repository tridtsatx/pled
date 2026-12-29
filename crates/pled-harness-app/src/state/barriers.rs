//! Requests the prompt path waits behind, from send to reply. A prompt sent
//! after a settings change (route, effort, mode, ZDR) must not reach the daemon
//! ahead of it and run on the old settings; a prompt queued before a `/clear`
//! belongs to the conversation being cleared and must not drain into the gap,
//! where the clear would sweep it or it would open the cleared context.
//!
//! A barrier drops on its own reply (`BgResponse::BarrierReply`, whenever the
//! reply still belongs to this session generation and deferred epoch,
//! even while a snapshot is awaited), on `ContextCleared` for a clear, and
//! whenever the deferred epoch advances (connection change, disconnect, seq-gap
//! resync) or the link starts reconnecting, after which its reply is stale
//! and never folds. A clear dropped that way leaves its outcome to the next
//! snapshot (`settle_lost_clear`). A session switch resets the session
//! state, barriers included.

use std::time::Instant;

use pled_harness_i18n::t;
use pled_harness_types::Request;
use pled_harness_types::state::ToastLevel;

use super::transcript::TranscriptRender;
use super::{ClientState, SessionState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestBarrier {
    Clear,
    Settings,
}

impl RequestBarrier {
    pub fn for_request(request: &Request) -> Option<Self> {
        match request {
            Request::ClearContext => Some(Self::Clear),
            Request::SetModel(_)
            | Request::SetFusion { .. }
            | Request::SetEffort { .. }
            | Request::SetAutoEffort { .. }
            | Request::SetMode { .. }
            | Request::SetZdr { .. } => Some(Self::Settings),
            Request::Hello(_)
            | Request::Attach(_)
            | Request::Detach
            | Request::Shutdown { .. }
            | Request::ShutdownIfIdle
            | Request::Ping
            | Request::ListSessions { .. }
            | Request::DeleteSession { .. }
            | Request::RenameSession { .. }
            | Request::CloneSession { .. }
            | Request::ArchiveSession { .. }
            | Request::PinSession { .. }
            | Request::BulkSessions { .. }
            | Request::SearchSessions { .. }
            | Request::RuntimeStats
            | Request::DebugStats
            | Request::Subscribe { .. }
            | Request::ListModels
            | Request::RefreshModels
            | Request::ListMcpServers
            | Request::McpCli { .. }
            | Request::RestartMcpServer { .. }
            | Request::SetMcpServerEnabled { .. }
            | Request::GetMcpPrompt { .. }
            | Request::ListPlugins
            | Request::RunPluginCommand { .. }
            | Request::BrowseMarketplace { .. }
            | Request::InstallPlugin { .. }
            | Request::UninstallPlugin { .. }
            | Request::ListAuth
            | Request::Login { .. }
            | Request::CancelLogin { .. }
            | Request::RefreshRateLimits { .. }
            | Request::ResetCredits { .. }
            | Request::RedeemResetCredit { .. }
            | Request::NetworkStatus
            | Request::NetworkRetest
            | Request::RemoteStatus
            | Request::RemoteStartPairing
            | Request::RemoteStartLocalPairing
            | Request::RemoteCancelPairing
            | Request::RemoteRenameDevice { .. }
            | Request::RemoteRevokeDevice { .. }
            | Request::UpdateStatus
            | Request::UpdateCheck
            | Request::UpdateInstall
            | Request::TelemetryStatus
            | Request::TelemetrySetEnabled { .. }
            | Request::TelemetryNewId
            | Request::TelemetryDeleteData
            | Request::PreviewBugReport { .. }
            | Request::SubmitBugReport { .. }
            | Request::SubmitFeedback { .. }
            | Request::DiskUsage
            | Request::DiskClearCache
            | Request::DiskDeleteOldLogs
            | Request::UploadChunk { .. }
            | Request::VoiceStart { .. }
            | Request::VoiceChunk { .. }
            | Request::VoiceFinish { .. }
            | Request::VoiceCancel { .. }
            | Request::SetApiKey { .. }
            | Request::Logout { .. }
            | Request::SetAuthAccount { .. }
            | Request::ContextBreakdown
            | Request::PruneContext { .. }
            | Request::UserMessage { .. }
            | Request::Interrupt
            | Request::InterruptAll
            | Request::CloseSession
            | Request::PermissionReply { .. }
            | Request::ExplainPermission { .. }
            | Request::SetModelFlag { .. }
            | Request::StopAgent { .. }
            | Request::SteerAgent { .. }
            | Request::GetToolCall { .. }
            | Request::ReadToolOutput { .. }
            | Request::StatPaths { .. }
            | Request::ReadPath { .. }
            | Request::KillTask { .. }
            | Request::AckTask { .. }
            | Request::GetSnapshot
            | Request::GetHistory { .. }
            | Request::GetAgents { .. }
            | Request::GetTaskOutput { .. }
            | Request::Compact
            | Request::DetachTurn
            | Request::AnswerQuestion { .. }
            | Request::ListCronJobs
            | Request::ListSkills
            | Request::AddCronJob { .. }
            | Request::RemoveCronJob { .. }
            | Request::SetCronEnabled { .. }
            | Request::RunCronJobNow { .. }
            | Request::ListMonitors
            | Request::StopMonitor { .. }
            | Request::GetUsageOverview { .. }
            | Request::GenerateMedia { .. }
            | Request::ListMemories { .. }
            | Request::SaveMemory { .. }
            | Request::DeleteMemory { .. }
            | Request::SetMemoryPinned { .. }
            | Request::ListPermissionRules { .. }
            | Request::MutatePermissionRule { .. }
            | Request::ClearSessionPermissionGrants
            | Request::SetProfile { .. }
            | Request::McpAuth { .. }
            | Request::CancelMcpAuth { .. }
            | Request::McpLogout { .. }
            | Request::ReloadPlugins => None,
        }
    }
}

impl<T: TranscriptRender, D> SessionState<T, D> {
    /// Whether queued prompts, retries and pending sequences must wait.
    pub fn prompt_path_held(&self) -> bool {
        self.clear_in_flight || self.settings_in_flight > 0
    }

    pub fn raise_barrier(&mut self, barrier: RequestBarrier) {
        match barrier {
            RequestBarrier::Clear => self.clear_in_flight = true,
            RequestBarrier::Settings => self.settings_in_flight += 1,
        }
    }

    pub fn lower_barrier(&mut self, barrier: RequestBarrier) {
        match barrier {
            RequestBarrier::Clear => self.clear_in_flight = false,
            RequestBarrier::Settings => {
                self.settings_in_flight = self.settings_in_flight.saturating_sub(1);
            }
        }
    }

    /// No reply in flight will fold any more. A clear whose reply is lost
    /// may or may not have happened; the next snapshot tells.
    pub fn drop_request_barriers(&mut self) {
        self.clear_outcome_unknown |= self.clear_in_flight;
        self.clear_in_flight = false;
        self.settings_in_flight = 0;
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// A reply from before a session switch or reconnect cannot lower a newer barrier.
    pub fn owns_barrier_reply(&self, generation: u64, deferred_epoch: u64) -> bool {
        generation == self.session.generation && deferred_epoch == self.session.deferred_epoch
    }

    /// A snapshot landed after a clear lost its reply: an empty transcript
    /// means the clear went through, and the queued prompts belonged to what
    /// it cleared; otherwise they stay. The touched-files rows came from the
    /// conversation too (the snapshot's tasks already follow the daemon).
    pub fn settle_lost_clear(&mut self, transcript_empty: bool, now: Instant) {
        if std::mem::take(&mut self.session.clear_outcome_unknown) && transcript_empty {
            self.drop_prompts_of_cleared_context(now);
            self.files.forget_rows();
        }
    }

    /// The conversation was cleared (our `/clear` answered `Ok`, or any
    /// client's `ContextCleared` arrived): the prompts waiting to go out were
    /// typed for it, so they go too, and a toast says how many.
    pub fn drop_prompts_of_cleared_context(&mut self, now: Instant) {
        self.clear_in_flight = false;
        self.clear_outcome_unknown = false;
        let mut dropped = self.input.prompt_queue.len();
        self.input.prompt_queue.clear();
        self.session.pending_sequences.retain(|sequence| {
            let prompt = sequence
                .requests
                .iter()
                .any(|request| matches!(request, Request::UserMessage { .. }));
            dropped += usize::from(prompt);
            !prompt
        });
        if dropped == 0 {
            return;
        }
        self.push_toast(
            ToastLevel::Warn,
            t!("app-barriers-dropped-title", count = dropped),
            Some(t!("app-barriers-dropped-detail")),
            now,
        );
    }
}
