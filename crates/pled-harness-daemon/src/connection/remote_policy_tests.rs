use std::collections::BTreeMap;
use std::path::PathBuf;

use pled_harness_types::{Attach, McpCliOp, Mode, Request, SessionId};

use super::{allowed_for_origin, check_request};
use crate::remote::{ConnectionOrigin, RemoteDevice};

fn device() -> RemoteDevice {
    RemoteDevice {
        id: "dev-1".into(),
        name: "Phone".into(),
    }
}

#[test]
fn denied_external_remote_requests_are_refused() {
    let external = ConnectionOrigin::ExternalRemote(device());
    let denied = [
        Request::McpCli {
            session: SessionId::new("ses-1"),
            op: Box::new(McpCliOp::List),
        },
        Request::InstallPlugin {
            source: "a/b".into(),
            name: "p".into(),
        },
        Request::UninstallPlugin { name: "p".into() },
        Request::BrowseMarketplace {
            source: "a/b".into(),
            query: String::new(),
        },
        Request::RunPluginCommand {
            name: "cmd".into(),
            args: String::new(),
        },
        Request::SetMcpServerEnabled {
            server: "s".into(),
            enabled: true,
        },
        Request::RestartMcpServer { server: "s".into() },
        Request::Login {
            provider: "p".into(),
        },
        Request::CancelLogin {
            provider: "p".into(),
        },
        Request::SetApiKey {
            provider: "p".into(),
            key: "k".into(),
            new_account: false,
            extra: BTreeMap::new(),
        },
        Request::Logout {
            provider: "p".into(),
            label: None,
        },
        Request::SetAuthAccount {
            provider: "p".into(),
            label: "l".into(),
        },
        Request::UpdateCheck,
        Request::UpdateInstall,
        Request::NetworkRetest,
        Request::AddCronJob {
            name: "j".into(),
            schedule: pled_harness_types::CronSchedule::Every { secs: 60 },
            prompt: "hi".into(),
        },
        Request::RunCronJobNow {
            id: pled_harness_types::CronJobId::new("c1"),
        },
        Request::SetModelFlag {
            model: "p/m".into(),
            flags: Default::default(),
        },
        Request::RemoteStartPairing,
        Request::RemoteStartLocalPairing,
        Request::RemoteCancelPairing,
        Request::RemoteRenameDevice {
            device: "d".into(),
            name: "n".into(),
        },
        Request::RemoteRevokeDevice { device: "d".into() },
        Request::TelemetrySetEnabled { enabled: false },
        Request::TelemetryNewId,
        Request::TelemetryDeleteData,
        Request::PreviewBugReport {
            session: None,
            source: pled_harness_types::ReportSource::SlashCommand,
            category: pled_harness_types::BugCategory::General,
            title: "t".into(),
            description: "description here".into(),
            include_diagnostics: false,
        },
        Request::SubmitBugReport {
            session: None,
            source: pled_harness_types::ReportSource::SlashCommand,
            category: pled_harness_types::BugCategory::General,
            title: "t".into(),
            description: "description here".into(),
            include_diagnostics: false,
        },
        Request::SubmitFeedback {
            session: None,
            source: pled_harness_types::ReportSource::SlashCommand,
            category: pled_harness_types::FeedbackCategory::Feature,
            message: "feedback".into(),
        },
        Request::DiskClearCache,
        Request::DiskDeleteOldLogs,
        Request::Shutdown { force: true },
        Request::ShutdownIfIdle,
        Request::SetZdr { enabled: false },
    ];
    for req in denied {
        assert!(
            !allowed_for_origin(&req, &external),
            "expected denial for {}",
            req.name()
        );
        assert!(check_request(&req, &external).is_err(), "{}", req.name());
    }
}

#[test]
fn local_tcp_allows_onboarding_clone_and_bypass_while_blocking_admin() {
    let local_tcp = ConnectionOrigin::LocalTcp(device());
    let allowed = [
        Request::ListAuth,
        Request::Login {
            provider: "p".into(),
        },
        Request::CancelLogin {
            provider: "p".into(),
        },
        Request::SetApiKey {
            provider: "p".into(),
            key: "k".into(),
            new_account: false,
            extra: BTreeMap::new(),
        },
        Request::Logout {
            provider: "p".into(),
            label: None,
        },
        Request::SetAuthAccount {
            provider: "p".into(),
            label: "l".into(),
        },
        Request::ListModels,
        Request::RefreshModels,
        Request::SetMode { mode: Mode::Build },
        Request::SetMode { mode: Mode::Auto },
        Request::SetMode { mode: Mode::Plan },
        Request::SetMode { mode: Mode::Bypass },
        Request::Attach(Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: Some(Mode::Bypass),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
        Request::CloneSession {
            session: SessionId::new("ses-1"),
            upto_item_seq: None,
            exclusive: false,
            name: None,
        },
    ];
    for req in allowed {
        assert!(
            allowed_for_origin(&req, &local_tcp),
            "expected allow for {}",
            req.name()
        );
        assert!(check_request(&req, &local_tcp).is_ok(), "{}", req.name());
    }

    let denied = [
        Request::McpCli {
            session: SessionId::new("ses-1"),
            op: Box::new(McpCliOp::List),
        },
        Request::InstallPlugin {
            source: "a/b".into(),
            name: "p".into(),
        },
        Request::UninstallPlugin { name: "p".into() },
        Request::BrowseMarketplace {
            source: "a/b".into(),
            query: String::new(),
        },
        Request::RunPluginCommand {
            name: "cmd".into(),
            args: String::new(),
        },
        Request::RemoteStartPairing,
        Request::RemoteStartLocalPairing,
        Request::RemoteCancelPairing,
        Request::RemoteRenameDevice {
            device: "d".into(),
            name: "n".into(),
        },
        Request::RemoteRevokeDevice { device: "d".into() },
        Request::Shutdown { force: true },
        Request::ShutdownIfIdle,
    ];
    for req in denied {
        assert!(
            !allowed_for_origin(&req, &local_tcp),
            "expected denial for {}",
            req.name()
        );
        assert!(check_request(&req, &local_tcp).is_err(), "{}", req.name());
    }
}

#[test]
fn allowed_external_remote_requests_pass() {
    let external = ConnectionOrigin::ExternalRemote(device());
    let allowed = [
        Request::Ping,
        Request::GetSnapshot,
        Request::RemoteStatus,
        Request::TelemetryStatus,
        Request::SetZdr { enabled: true },
        Request::SetMode { mode: Mode::Plan },
        Request::SetMode { mode: Mode::Build },
        Request::SetMode { mode: Mode::Bypass },
        Request::Attach(Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: Some(Mode::Bypass),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
        Request::CloneSession {
            session: SessionId::new("ses-1"),
            upto_item_seq: Some(5),
            exclusive: false,
            name: Some("branch".into()),
        },
        Request::Attach(Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: Some(Mode::Build),
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        }),
        Request::ListSessions {
            limit: 10,
            cwd: None,
            before: None,
        },
    ];
    for req in allowed {
        assert!(
            allowed_for_origin(&req, &external),
            "expected allow for {}",
            req.name()
        );
        assert!(check_request(&req, &external).is_ok(), "{}", req.name());
    }
}
