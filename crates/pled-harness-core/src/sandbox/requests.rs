//! `SandboxStatus`, `SandboxApprove` and `SandboxRevoke`.

use pled_harness_i18n::t;
use pled_harness_sandbox::{ResolveRequest, resolve_policy};
use pled_harness_types::{Reply, Request};

use super::refresh;
use crate::session::Session;

/// `SandboxStatus`, `SandboxApprove` and `SandboxRevoke`; `None` for any other request.
pub(crate) async fn handle_request(session: &Session, req: &Request) -> Option<Reply> {
    let reply = match req {
        Request::SandboxStatus => match refresh(session).await {
            Some(status) => Reply::SandboxStatus(Box::new(status)),
            None => error(t!("sandbox-unavailable")),
        },
        Request::SandboxApprove { sha256 } => approve(session, sha256).await,
        Request::SandboxRevoke => revoke(session).await,
        _ => return None,
    };
    Some(reply)
}

fn error(message: impl Into<String>) -> Reply {
    Reply::Error {
        message: message.into(),
    }
}

async fn approve(session: &Session, sha256: &str) -> Reply {
    let Some(ctl) = session.sandbox.ctl.clone() else {
        return error(t!("sandbox-unavailable"));
    };
    let cwd = session.meta().cwd;
    let tmp_dir = session.sandbox.tmp_dir.clone();
    let reviewed = sha256.to_owned();
    // Never approve from refresh's fail-safe copy of an earlier status.
    let result = tokio::task::spawn_blocking(move || {
        let env = ctl.env.as_ref().map_err(|_| t!("sandbox-unavailable"))?;
        let resolved = resolve_policy(&ResolveRequest {
            config: &ctl.config(),
            project_root: &cwd,
            consent: &ctl.consent.lock().unwrap_or_else(|p| p.into_inner()),
            env,
            tmp_dir: &tmp_dir,
        })
        .map_err(|_| t!("sandbox-unavailable"))?;
        let pending = resolved
            .pending_consent
            .ok_or_else(|| t!("sandbox-no-pending"))?;
        if pending.review_key() != Some(reviewed.as_str()) {
            return Err(t!("sandbox-changed"));
        }
        ctl.approve(&pending.project_root, &pending.sha256)
            .map_err(|err| t!("sandbox-approve-failed", reason = err.to_string()))
    })
    .await;
    refresh(session).await;
    match result {
        Ok(Ok(())) => Reply::Ok,
        Ok(Err(message)) => error(message),
        Err(err) => error(t!("sandbox-approve-failed", reason = err.to_string())),
    }
}

async fn revoke(session: &Session) -> Reply {
    let Some(ctl) = session.sandbox.ctl.clone() else {
        return error(t!("sandbox-unavailable"));
    };
    let Some(status) = refresh(session).await else {
        return error(t!("sandbox-unavailable"));
    };
    let root = status.project_root;
    match tokio::task::spawn_blocking(move || ctl.revoke(&root)).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return error(t!("sandbox-revoke-failed", reason = err.to_string())),
        Err(err) => return error(t!("sandbox-revoke-failed", reason = err.to_string())),
    }
    refresh(session).await;
    Reply::Ok
}
