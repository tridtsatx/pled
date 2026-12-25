//! Session lifecycle, attach admission, listing and search.

use std::path::Path;
use std::sync::atomic::Ordering;

use pled_harness_types::{SessionId, SessionMeta, TaskInfo};

use super::{SEARCH_BUDGET, Store};
use crate::queries::{
    AttachAdmission, AttachAdmissionResult, SearchHit, SessionCursor, SessionFilter, SessionPage,
};
use crate::{StoreError, queries};

impl Store {
    pub async fn upsert_session(&self, meta: &SessionMeta) -> Result<(), StoreError> {
        let meta = meta.clone();
        self.call(move |conn| queries::upsert_session(conn, &meta))
            .await
    }

    /// Narrow branch update: never recreates a deleted row, never reverts the
    /// other columns.
    pub async fn set_session_branch(
        &self,
        id: &SessionId,
        branch: Option<String>,
    ) -> Result<(), StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::set_session_branch(conn, &id, branch.as_deref()))
            .await
    }

    pub async fn get_session(&self, id: &SessionId) -> Result<Option<SessionMeta>, StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::get_session(conn, &id)).await
    }

    /// Most recently updated first.
    pub async fn list_sessions(
        &self,
        filter: SessionFilter,
    ) -> Result<Vec<SessionMeta>, StoreError> {
        self.call(move |conn| queries::list_sessions(conn, filter))
            .await
    }

    pub async fn list_sessions_page(
        &self,
        filter: &SessionFilter,
        cursor: Option<&SessionCursor>,
    ) -> Result<SessionPage, StoreError> {
        let filter = filter.clone();
        let cursor = cursor.cloned();
        self.call(move |conn| queries::list_sessions_page(conn, &filter, cursor.as_ref()))
            .await
    }

    pub async fn get_attach_admission(
        &self,
        client_id: &pled_harness_types::ClientId,
        idempotency_key: &str,
    ) -> Result<Option<AttachAdmission>, StoreError> {
        let client_id = client_id.clone();
        let idempotency_key = idempotency_key.to_string();
        self.call(move |conn| queries::get_attach_admission(conn, &client_id, &idempotency_key))
            .await
    }

    pub async fn admit_attach(
        &self,
        client_id: &pled_harness_types::ClientId,
        idempotency_key: &str,
        fingerprint: &str,
        session_id: &SessionId,
        allow_create: bool,
    ) -> Result<AttachAdmissionResult, StoreError> {
        let client_id = client_id.clone();
        let idempotency_key = idempotency_key.to_string();
        let fingerprint = fingerprint.to_string();
        let session_id = session_id.clone();
        self.call(move |conn| {
            queries::admit_attach(
                conn,
                &client_id,
                &idempotency_key,
                &fingerprint,
                &session_id,
                allow_create,
            )
        })
        .await
    }

    /// A generated title — see [`queries::set_generated_title`].
    pub async fn set_generated_title(
        &self,
        id: &SessionId,
        title: &str,
        updated_at_ms: u64,
    ) -> Result<bool, StoreError> {
        let id = id.clone();
        let title = title.to_string();
        self.call(move |conn| queries::set_generated_title(conn, &id, &title, updated_at_ms))
            .await
    }

    /// Hides or shows a session in the paged list; `false` when there is no
    /// such session.
    pub async fn set_session_archived(
        &self,
        id: &SessionId,
        archived: bool,
    ) -> Result<bool, StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::set_session_archived(conn, &id, archived))
            .await
    }

    /// Pins or unpins a session; refused beyond [`pled_harness_types::MAX_PINNED_SESSIONS`] pins.
    pub async fn set_session_pinned(
        &self,
        id: &SessionId,
        pinned: bool,
    ) -> Result<queries::PinOutcome, StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::set_session_pinned(conn, &id, pinned))
            .await
    }

    /// Test barrier inside the first message deletion, before its transaction commits.
    /// Dropping the release sender also lets the writer through.
    #[cfg(debug_assertions)]
    pub async fn pause_message_purge(
        &self,
    ) -> Result<
        (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ),
        StoreError,
    > {
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        self.call(move |conn| {
            let mut gate = Some((entered, resume));
            conn.update_hook(Some(move |action, _: &str, table: &str, _: i64| {
                if action == rusqlite::hooks::Action::SQLITE_DELETE
                    && table == "messages"
                    && let Some((entered, resume)) = gate.take()
                {
                    let _ = entered.send(());
                    let _ = resume.blocking_recv();
                }
            }))?;
            Ok(())
        })
        .await?;
        Ok((waiting, release))
    }

    /// Clones or branches `source` into `new_id` in one transaction — see
    /// [`queries::clone_session`] for the exact copy/drop invariants.
    pub async fn clone_session(
        &self,
        source: &SessionId,
        new_id: &SessionId,
        upto_seq: Option<u64>,
        exclusive: bool,
        name: Option<&str>,
    ) -> Result<SessionMeta, StoreError> {
        let source = source.clone();
        let new_id = new_id.clone();
        let name = name.map(str::to_string);
        self.call(move |conn| {
            queries::clone_session(conn, &source, &new_id, upto_seq, exclusive, name.as_deref())
        })
        .await
    }

    /// Deletes the session and everything owned by it; `false` when there
    /// was no such session.
    pub async fn delete_session(&self, id: &SessionId) -> Result<bool, StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::delete_session(conn, &id))
            .await
    }

    /// Forgets the session's conversation and keeps the session — see
    /// [`queries::clear_context`] for exactly what goes.
    /// Returns the finished tasks it removed, for their output files.
    pub async fn clear_context(&self, session: &SessionId) -> Result<Vec<TaskInfo>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::clear_context(conn, &session))
            .await
    }

    /// Full-text session search — see [`queries::search_sessions`]. A file
    /// store runs it on its read-only connection on a blocking thread, never
    /// on the writer, and interrupts it after [`SEARCH_BUDGET`]
    /// ([`StoreError::OutOfTime`]).
    pub async fn search_sessions(
        &self,
        query: &str,
        cwd: Option<&Path>,
        limit: u32,
    ) -> Result<Vec<pled_harness_types::SessionSearchHit>, StoreError> {
        if self.inner.closing.load(Ordering::Acquire) {
            return Err(StoreError::Closed);
        }
        let query = query.to_string();
        let cwd = cwd.map(Path::to_path_buf);
        let Some(reader) = self.inner.reader.clone() else {
            return self
                .call(move |conn| queries::search_sessions(conn, &query, cwd.as_deref(), limit))
                .await;
        };
        let read = tokio::task::spawn_blocking(move || {
            reader.read(SEARCH_BUDGET, |conn| {
                queries::search_sessions(conn, &query, cwd.as_deref(), limit)
            })
        })
        .await
        .map_err(|error| StoreError::ReadTask(error.to_string()))??;
        match read {
            crate::reader::ReadOutcome::Done(hits) => Ok(hits),
            crate::reader::ReadOutcome::OutOfTime => Err(StoreError::OutOfTime),
        }
    }

    pub async fn search(&self, query: &str, limit: u32) -> Result<Vec<SearchHit>, StoreError> {
        let query = query.to_string();
        self.call(move |conn| queries::search(conn, &query, limit))
            .await
    }
}
