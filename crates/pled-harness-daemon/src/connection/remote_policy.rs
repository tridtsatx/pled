//! Explicit authorization boundary for requests coming from a paired device (`LocalTcp` or
//! `ExternalRemote`).
//!
//! The match is exhaustive with no wildcard arm so every future `Request` variant forces
//! an explicit security decision before it can compile.

use pled_harness_types::Request;

use crate::remote::ConnectionOrigin;

/// Returns whether `origin` may send `request`.
pub(super) fn allowed_for_origin(request: &Request, origin: &ConnectionOrigin) -> bool {
    let is_local_tcp = match origin {
        ConnectionOrigin::LocalSocket => return true,
        ConnectionOrigin::LocalTcp(_) => true,
        ConnectionOrigin::ExternalRemote(_) => false,
    };
    match request {
        // Explicit denials on both `LocalTcp` and `ExternalRemote`.
        Request::McpCli { .. }
        | Request::InstallPlugin { .. }
        | Request::UninstallPlugin { .. }
        | Request::BrowseMarketplace { .. }
        | Request::RunPluginCommand { .. }
        | Request::SetMcpServerEnabled { .. }
        | Request::RestartMcpServer { .. }
        | Request::UpdateCheck
        | Request::UpdateInstall
        | Request::NetworkRetest
        | Request::AddCronJob { .. }
        | Request::RunCronJobNow { .. }
        | Request::SetModelFlag { .. }
        | Request::RemoteStartPairing
        | Request::RemoteStartLocalPairing
        | Request::RemoteCancelPairing
        | Request::RemoteRenameDevice { .. }
        | Request::RemoteRevokeDevice { .. }
        | Request::TelemetrySetEnabled { .. }
        | Request::TelemetryNewId
        | Request::TelemetryDeleteData
        | Request::PreviewBugReport { .. }
        | Request::SubmitBugReport { .. }
        | Request::SubmitFeedback { .. }
        | Request::DiskClearCache
        | Request::DiskDeleteOldLogs
        | Request::MutatePermissionRule { .. }
        | Request::SaveMemory { .. }
        | Request::DeleteMemory { .. }
        | Request::SetMemoryPinned { .. }
        | Request::ReloadPlugins
        | Request::Shutdown { .. }
        | Request::ShutdownIfIdle => false,

        // Onboarding/auth RPCs: allowed from paired local loopback app, blocked over external relay.
        Request::Login { .. }
        | Request::CancelLogin { .. }
        | Request::McpAuth { .. }
        | Request::CancelMcpAuth { .. }
        | Request::McpLogout { .. }
        | Request::SetApiKey { .. }
        | Request::Logout { .. }
        | Request::SetAuthAccount { .. } => is_local_tcp,

        // Prevent disabling ZDR from a remote device.
        Request::SetZdr { enabled } => *enabled,
        Request::SetMode { .. } | Request::Attach(_) => true,

        // Allowed operations (further scoped by workspace/secret/upload checks downstream).
        Request::Hello(_)
        | Request::Detach
        | Request::CloseSession
        | Request::UserMessage { .. }
        | Request::UploadChunk { .. }
        | Request::Interrupt
        | Request::InterruptAll
        | Request::PermissionReply { .. }
        | Request::ExplainPermission { .. }
        | Request::SetModel(_)
        | Request::SetFusion { .. }
        | Request::SetEffort { .. }
        | Request::SetAutoEffort { .. }
        | Request::StopAgent { .. }
        | Request::SteerAgent { .. }
        | Request::GetToolCall { .. }
        | Request::ReadToolOutput { .. }
        | Request::StatPaths { .. }
        | Request::ReadPath { .. }
        | Request::KillTask { .. }
        | Request::AckTask { .. }
        | Request::GetSnapshot
        | Request::GetAgents { .. }
        | Request::GetHistory { .. }
        | Request::GetTaskOutput { .. }
        | Request::RuntimeStats
        | Request::ListSessions { .. }
        | Request::CloneSession { .. }
        | Request::DeleteSession { .. }
        | Request::ArchiveSession { .. }
        | Request::PinSession { .. }
        | Request::BulkSessions { .. }
        | Request::ContextBreakdown
        | Request::PruneContext { .. }
        | Request::RenameSession { .. }
        | Request::SearchSessions { .. }
        | Request::ListModels
        | Request::RefreshModels
        | Request::Compact
        | Request::ClearContext
        | Request::DetachTurn
        | Request::Ping
        | Request::ListMcpServers
        | Request::GetMcpPrompt { .. }
        | Request::ListPlugins
        | Request::ListSkills
        | Request::AnswerQuestion { .. }
        | Request::ListCronJobs
        | Request::RemoveCronJob { .. }
        | Request::SetCronEnabled { .. }
        | Request::ListMonitors
        | Request::StopMonitor { .. }
        | Request::ListAuth
        | Request::RefreshRateLimits { .. }
        | Request::ResetCredits { .. }
        | Request::RedeemResetCredit { .. }
        | Request::Subscribe { .. }
        | Request::DebugStats
        | Request::NetworkStatus
        | Request::RemoteStatus
        | Request::UpdateStatus
        | Request::TelemetryStatus
        | Request::DiskUsage
        | Request::VoiceStart { .. }
        | Request::VoiceChunk { .. }
        | Request::VoiceFinish { .. }
        | Request::VoiceCancel { .. }
        | Request::GetUsageOverview { .. }
        | Request::GenerateMedia { .. }
        | Request::ListMemories { .. }
        | Request::ListPermissionRules { .. }
        | Request::ClearSessionPermissionGrants
        | Request::SetProfile { .. } => true,
    }
}

/// Checks whether `origin` may issue `request`, returning a clear refusal reason if not.
pub(super) fn check_request(request: &Request, origin: &ConnectionOrigin) -> Result<(), String> {
    if allowed_for_origin(request, origin) {
        return Ok(());
    }
    let message = match request {
        Request::SetZdr { enabled: false } => {
            "a remote device cannot disable zero-data-retention".to_owned()
        }
        other => format!(
            "request '{}' is not permitted from a remote device",
            other.name()
        ),
    };
    Err(message)
}

#[cfg(test)]
#[path = "remote_policy_tests.rs"]
mod remote_policy_tests;
