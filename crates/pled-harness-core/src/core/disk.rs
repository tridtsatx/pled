//! The disk footprint requests (`DiskUsage`, `DiskClearCache`, `DiskDeleteOldLogs`): the
//! walk and the clean-ups are `pled_harness_disk`'s, run off the async runtime; this adds what
//! only the daemon knows (the plugin dir, whether work is running).

use pled_harness_disk::{Inputs, Limits};
use pled_harness_plugin::PluginHost;
use pled_harness_types::{Reply, Request};

use super::Core;

/// Run blocking file work off the runtime threads.
async fn off_runtime<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| format!("disk task failed: {error}"))
}

impl Core {
    fn disk_inputs(&self) -> Inputs {
        Inputs {
            paths: self.deps.paths.clone(),
            plugins_dir: Some(PluginHost::install_dir(&self.config().plugins)),
            exe: std::env::current_exe().ok(),
        }
    }

    /// Answers the `Disk*` requests with a fresh scan; an action's outcome rides in
    /// `DiskUsage::message`, so a refusal reaches the page that asked.
    pub(crate) async fn handle_disk(&self, req: &Request) -> Option<Reply> {
        let message = match req {
            Request::DiskUsage => None,
            Request::DiskClearCache => Some(self.clear_disk_cache().await),
            Request::DiskDeleteOldLogs => {
                let paths = self.deps.paths.clone();
                Some(
                    match off_runtime(move || pled_harness_disk::delete_old_logs(&paths)).await {
                        Ok(outcome) => outcome.summary("Old logs"),
                        Err(message) => message,
                    },
                )
            }
            _ => return None,
        };
        let inputs = self.disk_inputs();
        let scanned =
            off_runtime(move || pled_harness_disk::scan(&inputs, &Limits::default())).await;
        Some(match scanned {
            Ok(mut usage) => {
                usage.message = message;
                Reply::DiskUsage(Box::new(usage))
            }
            Err(message) => Reply::Error { message },
        })
    }

    /// Empties the cache dir while nothing runs: a turn or a task may be reading from it.
    async fn clear_disk_cache(&self) -> String {
        let work = self.running_work();
        if !work.is_none() {
            return format!("Cache not cleared: {work}; try again when it ends");
        }
        let paths = self.deps.paths.clone();
        match off_runtime(move || pled_harness_disk::clear_cache(&paths)).await {
            Ok(Ok(outcome)) => outcome.summary("Cache"),
            Ok(Err(error)) => format!("Cache not cleared: {error}"),
            Err(message) => message,
        }
    }
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod disk_tests;
