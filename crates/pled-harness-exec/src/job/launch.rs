//! One spawn path for shell workers and MCP stdio servers. Tokio cannot
//! construct a Child from CreateProcessAsUserW's process handle; only the
//! wait differs. Pipe draining, supervision, limits and kills are shared.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::pin::Pin;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;

use pled_harness_sandbox::SandboxLaunch;
use pled_harness_sandbox::windows::WindowsCommand;
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio_util::task::AbortOnDropHandle;

use super::Job;
use crate::ExecError;

pub struct Child {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    wait: Option<Pin<Box<dyn Future<Output = io::Result<ExitStatus>> + Send>>>,
}

impl Child {
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        let wait = self
            .wait
            .as_mut()
            .ok_or_else(|| io::Error::other("process already reaped"))?;
        let result = wait.await;
        self.wait = None;
        result
    }
}

/// Bind before spawn, but accept requests only after job registration. A weak
/// reference cannot extend the job or its ACL leases.
pub type StartEndpoint = Box<dyn FnOnce(std::sync::Weak<Job>) -> AbortOnDropHandle<()> + Send>;

pub trait TaskEndpoint: std::fmt::Debug + Send + Sync {
    fn bind(
        &self,
        run: &mut pled_harness_sandbox::windows::RestrictedCommand,
    ) -> io::Result<StartEndpoint>;
}

/// Tasks have a session and closed stdin. MCP servers use the input pipe.
pub async fn launch(
    cmd: Command,
    sandbox: Option<Arc<SandboxLaunch>>,
    memory_limit: Option<u64>,
    below_normal: bool,
    task: Option<&crate::TaskSpec>,
) -> Result<(Child, Arc<Job>), ExecError> {
    let session = task.map(|task| &task.session);
    // ACL propagation can take time on large workspaces. Do not start a
    // command if its caller was cancelled during that preparation.
    let cmd = if let Some(launch) = sandbox {
        tokio::task::spawn_blocking(move || launch.wrap(cmd))
            .await
            .map_err(io::Error::other)?
            .map_err(ExecError::Sandbox)?
    } else {
        WindowsCommand::Plain(cmd)
    };
    match cmd {
        WindowsCommand::Plain(cmd) => {
            let mut cmd = tokio::process::Command::from(cmd);
            cmd.stdin(if session.is_some() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(session.is_none());
            let (mut child, job) = super::spawn(&mut cmd, memory_limit, below_normal, session)
                .map_err(ExecError::Spawn)?;
            Ok((
                Child {
                    stdin: child.stdin.take(),
                    stdout: child.stdout.take(),
                    stderr: child.stderr.take(),
                    wait: Some(Box::pin(async move { child.wait().await })),
                },
                job,
            ))
        }
        WindowsCommand::Restricted(mut run) => {
            let endpoint = task
                .and_then(|task| task.endpoint.as_ref())
                .map(|endpoint| endpoint.bind(&mut run))
                .transpose()
                .map_err(ExecError::Spawn)?;
            let handle = super::create_job(memory_limit).map_err(ExecError::Spawn)?;
            let child = run.spawn(&handle, below_normal).map_err(ExecError::Spawn)?;
            let job = super::register(handle, child.process.id, session, Some(child.lease));
            let stdin = if session.is_some() {
                None
            } else {
                child
                    .stdin
                    .map(|pipe| ChildStdin::from_std(OwnedHandle::from(pipe).into()))
                    .transpose()?
            };
            let stdout = ChildStdout::from_std(OwnedHandle::from(child.stdout).into())?;
            let stderr = ChildStderr::from_std(OwnedHandle::from(child.stderr).into())?;
            // Store a single future: select! cancels each losing wait, but
            // never registers multiple blocking waits for the same process.
            let process = child.process;
            let endpoint = endpoint.map(|start| start(Arc::downgrade(&job)));
            let wait = Box::pin(async move {
                let _endpoint = endpoint;
                tokio::task::spawn_blocking(move || process.wait(u32::MAX))
                    .await
                    .map_err(io::Error::other)?
            });
            Ok((
                Child {
                    stdin,
                    stdout: Some(stdout),
                    stderr: Some(stderr),
                    wait: Some(wait),
                },
                job,
            ))
        }
    }
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod launch_tests;
