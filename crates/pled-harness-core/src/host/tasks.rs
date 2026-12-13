//! Session-owned task launches, persistence, waiting, and output access.

use std::time::Duration;

use pled_harness_exec::TaskSpec;
use pled_harness_tools::{SpawnedTask, ToolError, WaitOutcome};
use pled_harness_types::{TaskId, TaskProgress};

use super::SessionHost;

impl SessionHost {
    pub(super) async fn spawn_task_inner(
        &self,
        mut spec: TaskSpec,
    ) -> Result<SpawnedTask, ToolError> {
        if spec.session != self.session.id {
            return Err(ToolError::Failed(
                "task does not belong to this session".to_string(),
            ));
        }
        spec.owner = self.owner_id();
        // Every command of the session runs under its current sandbox; the
        // exec layer wraps it (or refuses it in strict mode without an OS sandbox).
        if spec.sandbox.is_none() {
            spec.sandbox = self.session.sandbox.launch();
        }
        self.session
            .sandbox
            .configure_cli_env(&mut spec, &self.session);
        // Every command the model runs starts here, so this is the one place
        // that decides whether its commits lose their co-author trailers.
        spec.strip_co_authored_by = self.session.config.exec.strip_co_authored_by;
        // The guard exists before the row is written: a call dropped while
        // the store answers still hands its task over.
        let (info, spawned) = SpawnedTask::start(&self.session.tasks, spec)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))?;
        #[cfg(test)]
        crate::rpc::hooks::pass(
            self.session.id.as_str(),
            crate::rpc::hooks::Point::TaskRowWrite,
        )
        .await;
        if let Err(error) = self.session.store.upsert_task(&info).await {
            let _ = self.session.tasks.kill(&info.id).await;
            // This error is the call's report of the task.
            if let Some(guard) = spawned.foreground {
                guard.delivered();
            }
            return Err(ToolError::Failed(error.to_string()));
        }
        Ok(spawned)
    }

    pub(super) async fn wait_task_inner(
        &self,
        task: &TaskId,
        timeout: Duration,
        return_on_progress: bool,
    ) -> WaitOutcome {
        if self.task_info(task).is_none() {
            return WaitOutcome::Finished;
        }
        let res = self
            .session
            .tasks
            .wait_foreground(task, timeout, return_on_progress)
            .await;
        match res {
            pled_harness_exec::WaitResult::Ended(_) => WaitOutcome::Finished,
            pled_harness_exec::WaitResult::Progress(_) => WaitOutcome::Progress,
            pled_harness_exec::WaitResult::Timeout(_) => WaitOutcome::Timeout,
            pled_harness_exec::WaitResult::NotFound => WaitOutcome::Finished,
        }
    }

    pub(super) async fn kill_task_inner(&self, task: &TaskId) -> Result<(), ToolError> {
        if self.task_info(task).is_none() {
            return Err(ToolError::Failed("task not found".to_string()));
        }
        self.session
            .tasks
            .kill(task)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    pub(super) async fn task_tail_inner(
        &self,
        task: &TaskId,
        lines: usize,
    ) -> Result<Vec<String>, ToolError> {
        if self.task_info(task).is_none() {
            return Err(ToolError::Failed("task not found".to_string()));
        }
        self.session
            .tasks
            .tail(task, lines)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    pub(super) async fn task_output_inner(
        &self,
        task: &TaskId,
        max_chars: usize,
    ) -> Result<String, ToolError> {
        if self.task_info(task).is_none() {
            return Err(ToolError::Failed("task not found".to_string()));
        }
        self.session
            .tasks
            .output(task, max_chars)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    pub(super) fn report_task_progress_inner(
        &self,
        task: &TaskId,
        progress: TaskProgress,
    ) -> Result<(), ToolError> {
        if self.task_info(task).is_none() {
            return Err(ToolError::Failed("task not found".to_string()));
        }
        self.session
            .tasks
            .report_progress(task, progress)
            .map_err(|e| ToolError::Failed(e.to_string()))
    }
}
