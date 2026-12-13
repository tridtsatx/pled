//! A connection owns the wait for a reply, not the publication of a session change.

use std::sync::{Arc, Weak};
use std::task::Poll;

use pled_harness_types::{Reply, Request, SessionId};

use super::{Caller, Core};

impl Core {
    /// [`Self::handle`] for a request from `caller`, which decides the paths `StatPaths` and
    /// `ReadPath` serve (`crate::path_read`).
    pub async fn handle_from(&self, id: &SessionId, req: Request, caller: Caller) -> Reply {
        if let Some(reply) = self.handle_global(&req).await {
            return reply;
        }
        // Only handlers with a mutation and an await before publication need an owner.
        // Reads stay cancellable. Global mutations take ownership per target (also in bulk).
        if matches!(
            req,
            Request::ClearContext
                | Request::Compact
                | Request::DetachTurn
                | Request::CloseSession
                | Request::UserMessage { .. }
                | Request::InterruptAll
                | Request::StopAgent { .. }
                | Request::SteerAgent { .. }
                | Request::SetModel(_)
                | Request::SetFusion { .. }
                | Request::SetEffort { .. }
                | Request::SetNoticeLock { .. }
                | Request::SandboxApprove { .. }
                | Request::SandboxRevoke
                | Request::KillTask { .. }
                | Request::AddCronJob { .. }
                | Request::RemoveCronJob { .. }
                | Request::SetCronEnabled { .. }
        ) {
            return self
                .finish_mutation(id, |core, id| async move {
                    core.dispatch_session(&id, req, caller).await
                })
                .await;
        }
        self.dispatch_session(id, req, caller).await
    }

    /// Start inline so the request lease and session are claimed before the connection
    /// can detach. SQLite cannot retract a queued write. The owner keeps the very same
    /// future (including all locks) through commit, in-memory changes and publication;
    /// dropping the join handle only discards the reply.
    pub(in crate::core) async fn finish_mutation<F>(
        &self,
        id: &SessionId,
        start: impl FnOnce(Arc<Core>, SessionId) -> F,
    ) -> Reply
    where
        F: Future<Output = Reply> + Send + 'static,
    {
        let Some(core) = self.self_weak.get().and_then(Weak::upgrade) else {
            return Reply::Error {
                message: std::io::ErrorKind::NotConnected.to_string(),
            };
        };
        let mut operation = Box::pin(start(core, id.clone()));
        if let Poll::Ready(reply) = futures::poll!(&mut operation) {
            return reply;
        }
        tokio::spawn(operation)
            .await
            .unwrap_or_else(|error| Reply::Error {
                message: error.to_string(),
            })
    }
}
