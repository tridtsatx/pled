//! Session work tracking: task admissions, ownership, scheduled jobs and plans.

use pled_harness_types::{AgentId, Plan, SessionId, TaskId, TaskInfo};

use super::Store;
use crate::queries::{TaskAdmission, TaskAdmissionResult};
use crate::{StoreError, queries};

impl Store {
    pub async fn upsert_task(&self, info: &TaskInfo) -> Result<(), StoreError> {
        let info = info.clone();
        self.call(move |conn| queries::upsert_task(conn, &info))
            .await
    }

    pub async fn upsert_task_checked(&self, info: &TaskInfo) -> Result<bool, StoreError> {
        let info = info.clone();
        self.call(move |conn| queries::upsert_task_checked(conn, &info))
            .await
    }

    pub async fn admit_task(
        &self,
        session: &SessionId,
        idempotency_key: &str,
        fingerprint: &str,
        task_id: &TaskId,
        owner: &AgentId,
    ) -> Result<TaskAdmissionResult, StoreError> {
        let session = session.clone();
        let idempotency_key = idempotency_key.to_string();
        let fingerprint = fingerprint.to_string();
        let task_id = task_id.clone();
        let owner = owner.clone();
        self.call(move |conn| {
            queries::admit_task(
                conn,
                &session,
                &idempotency_key,
                &fingerprint,
                &task_id,
                &owner,
            )
        })
        .await
    }

    pub async fn get_task_admission(
        &self,
        session: &SessionId,
        idempotency_key: &str,
    ) -> Result<Option<TaskAdmission>, StoreError> {
        let session = session.clone();
        let idempotency_key = idempotency_key.to_string();
        self.call(move |conn| queries::get_task_admission(conn, &session, &idempotency_key))
            .await
    }

    pub async fn get_task_admission_by_task(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<TaskAdmission>, StoreError> {
        let task_id = task_id.clone();
        self.call(move |conn| queries::get_task_admission_by_task(conn, &task_id))
            .await
    }

    pub async fn list_tasks(&self, session: &SessionId) -> Result<Vec<TaskInfo>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::list_tasks(conn, &session))
            .await
    }

    pub async fn reassign_task_owner(
        &self,
        session: &SessionId,
        from: &AgentId,
        to: &AgentId,
    ) -> Result<Vec<TaskInfo>, StoreError> {
        let session = session.clone();
        let from = from.clone();
        let to = to.clone();
        self.call(move |conn| queries::reassign_task_owner(conn, &session, &from, &to))
            .await
    }

    // --- cron jobs ---
    pub async fn upsert_cron_job(
        &self,
        session: &SessionId,
        job: &pled_harness_types::CronJob,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let job = job.clone();
        self.call(move |conn| queries::upsert_cron_job(conn, &session, &job))
            .await
    }

    pub async fn delete_cron_job(
        &self,
        id: &pled_harness_types::CronJobId,
    ) -> Result<bool, StoreError> {
        let id = id.clone();
        self.call(move |conn| queries::delete_cron_job(conn, &id))
            .await
    }

    pub async fn sessions_with_enabled_cron(
        &self,
        limit: usize,
    ) -> Result<Vec<SessionId>, StoreError> {
        self.call(move |conn| queries::sessions_with_enabled_cron(conn, limit))
            .await
    }

    pub async fn list_cron_jobs(
        &self,
        session: &SessionId,
    ) -> Result<Vec<pled_harness_types::CronJob>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::list_cron_jobs(conn, &session))
            .await
    }

    // --- plan ---
    pub async fn save_plan(&self, session: &SessionId, plan: &Plan) -> Result<(), StoreError> {
        let session = session.clone();
        let plan = plan.clone();
        self.call(move |conn| queries::save_plan(conn, &session, &plan))
            .await
    }

    pub async fn load_plan(&self, session: &SessionId) -> Result<Plan, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::load_plan(conn, &session))
            .await
    }
}
