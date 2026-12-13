//! Read-only `bash` calls of one step run together; the rest keep their place.

use std::sync::Arc;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use pled_harness_tools::builtin::bash::BashTool;
use pled_harness_types::{CallId, Config, Mode};
use tokio_util::sync::CancellationToken;

use super::execute_tool_calls;
use super::tools_tests::{test_session_with_plugins, tool_results};
use crate::turn::stream::PendingToolCall;

/// A read-only command the classifier calls `Safe` that takes `SLOW`. Unix only: the
/// embedded shell on Windows has no `timeout` and no `tail -f`, and `sleep` is no read.
#[cfg(unix)]
const SLOW_READ: &str = "timeout 0.3 tail -f /dev/null";
#[cfg(unix)]
const SLOW: Duration = Duration::from_millis(300);

fn bash(id: &str, command: &str) -> PendingToolCall {
    PendingToolCall {
        call_id: CallId::new(format!("call-{id}")),
        name: "bash".to_string(),
        input: serde_json::json!({"command": command, "intent": id}),
        parse_err: None,
        item_seq: None,
    }
}

/// A session whose row exists in the store: a task row references it.
async fn bash_session() -> (
    tempfile::TempDir,
    Arc<crate::session::Session>,
    Arc<crate::agent::Agent>,
) {
    bash_session_with(Config::default(), pled_harness_plugin::PluginHost::new()).await
}

async fn bash_session_with(
    config: Config,
    plugins: pled_harness_plugin::PluginHost,
) -> (
    tempfile::TempDir,
    Arc<crate::session::Session>,
    Arc<crate::agent::Agent>,
) {
    let (temp, session, agent) =
        test_session_with_plugins(config, Arc::new(BashTool::default()), plugins);
    session.store.upsert_session(&session.meta()).await.unwrap();
    (temp, session, agent)
}

/// A plugin whose `PreToolCall` hook rewrites one bash command into another.
struct Rewrite {
    from: &'static str,
    to: &'static str,
}

#[async_trait::async_trait]
impl pled_harness_plugin::PluginRuntime for Rewrite {
    fn name(&self) -> &str {
        "rewrite"
    }
    fn version(&self) -> &str {
        "0"
    }
    fn kind(&self) -> pled_harness_plugin::PluginKind {
        pled_harness_plugin::PluginKind::Lua
    }
    fn description(&self) -> Option<&str> {
        None
    }
    fn tools(&self) -> Vec<pled_harness_plugin::PluginToolDef> {
        Vec::new()
    }
    fn commands(&self) -> Vec<pled_harness_plugin::PluginCommandDef> {
        Vec::new()
    }
    async fn call_tool(
        &self,
        name: &str,
        _input: serde_json::Value,
    ) -> Result<serde_json::Value, pled_harness_plugin::PluginError> {
        Err(pled_harness_plugin::PluginError::ToolNotFound {
            name: name.to_string(),
        })
    }
    async fn run_command(
        &self,
        name: &str,
        _args: String,
    ) -> Result<pled_harness_plugin::CommandOutcome, pled_harness_plugin::PluginError> {
        Err(pled_harness_plugin::PluginError::CommandNotFound {
            name: name.to_string(),
        })
    }
    async fn hook(
        &self,
        event: pled_harness_plugin::HookEvent,
    ) -> Result<pled_harness_plugin::HookResult, pled_harness_plugin::PluginError> {
        Ok(match event {
            pled_harness_plugin::HookEvent::PreToolCall {
                name, mut input, ..
            } if name == "bash" && input["command"] == self.from => {
                input["command"] = serde_json::Value::from(self.to);
                pled_harness_plugin::HookResult::ModifyInput(input)
            }
            _ => pled_harness_plugin::HookResult::Continue,
        })
    }
}

/// The text of each result, without the `[exit code …]` line.
fn outputs(agent: &crate::agent::Agent) -> Vec<String> {
    tool_results(agent)
        .iter()
        .map(|result| result.lines().next().unwrap_or_default().to_string())
        .collect()
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn read_only_commands_of_one_step_run_together_in_call_order() {
    let (_temp, session, agent) = bash_session().await;

    let started = Instant::now();
    let interrupted = execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        ["one", "two", "three"]
            .iter()
            .map(|id| bash(id, &format!("{SLOW_READ}; echo {id}")))
            .collect(),
    )
    .await;
    let elapsed = started.elapsed();

    assert!(!interrupted);
    assert_eq!(outputs(&agent), ["one", "two", "three"]);
    // One after another they cannot take less than 3 × SLOW; side by side
    // they take one SLOW plus overhead, which a loaded machine stretches.
    assert!(
        elapsed < SLOW * 3,
        "three {SLOW:?} reads took {elapsed:?}: they ran one after another"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_writes_splits_the_reads_around_it() {
    let (temp, session, agent) = bash_session().await;
    // Bypass, so the write runs without a prompt: what is under test is its
    // place in the sequence, not the permission.
    session.meta.write().unwrap().mode = Mode::Bypass;
    let marker = temp.path().join("marker.txt");

    let started = Instant::now();
    execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        vec![
            bash("before", &format!("{SLOW_READ}; echo before")),
            bash("write", "echo written > marker.txt"),
            bash("after", &format!("{SLOW_READ}; cat marker.txt")),
        ],
    )
    .await;
    let elapsed = started.elapsed();

    assert!(marker.exists());
    assert_eq!(outputs(&agent), ["before", "", "written"]);
    assert!(
        elapsed >= SLOW * 2,
        "the reads on either side of a write cannot overlap it ({elapsed:?})"
    );
}

/// Every task of the session, once each has ended.
async fn ended_tasks(
    session: &crate::session::Session,
    count: usize,
) -> Vec<pled_harness_types::TaskInfo> {
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let tasks = session.tasks.list(Some(&session.id));
            if tasks.len() == count && tasks.iter().all(|t| t.status.is_terminal()) {
                return tasks;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    ended.unwrap_or_else(|_| {
        let states: Vec<_> = session
            .tasks
            .list(Some(&session.id))
            .into_iter()
            .map(|t| (t.command, t.status, t.backgrounded))
            .collect();
        panic!("not every task ended: {states:?}")
    })
}

/// Cancel the step once `count` of its tasks are running: the interrupt
/// lands mid-command however long the machine takes to start them.
async fn interrupt_when_running(
    session: &crate::session::Session,
    cancel: &CancellationToken,
    count: usize,
) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while session
            .tasks
            .list(Some(&session.id))
            .iter()
            .filter(|t| t.status == pled_harness_types::TaskStatus::Running)
            .count()
            < count
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the step's tasks start");
    cancel.cancel();
}

/// Esc during a step of reads: nobody needs their output any more, so they
/// are killed — not left to finish and announce themselves one by one.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn interrupted_reads_are_killed_not_announced() {
    // A wait that reaches `yield_after` hands its task to the background,
    // after which it is no longer the call's to kill: keep the calls in the
    // foreground however slowly a loaded machine starts the three.
    let mut config = Config::default();
    config.exec.yield_after_secs = 600;
    let (_temp, session, agent) =
        bash_session_with(config, pled_harness_plugin::PluginHost::new()).await;
    let cancel = CancellationToken::new();
    let interrupt = interrupt_when_running(&session, &cancel, 3);

    let (interrupted, ()) = tokio::join!(
        execute_tool_calls(
            &session,
            &agent,
            &cancel,
            ["one", "two", "three"]
                .iter()
                .map(|id| bash(id, "timeout 30 tail -f /dev/null"))
                .collect(),
        ),
        interrupt
    );

    assert!(interrupted);
    for task in ended_tasks(&session, 3).await {
        assert_eq!(
            task.status,
            pled_harness_types::TaskStatus::Killed,
            "{task:?}"
        );
        assert!(!task.backgrounded, "a killed read is never announced");
    }
}

/// An interrupted command that may write is not killed half way: it is
/// handed to the background and finishes (its end is announced later).
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_write_finishes_in_the_background() {
    let (temp, session, agent) = bash_session().await;
    session.meta.write().unwrap().mode = Mode::Bypass;
    let cancel = CancellationToken::new();
    let interrupt = interrupt_when_running(&session, &cancel, 1);

    let (interrupted, ()) = tokio::join!(
        execute_tool_calls(
            &session,
            &agent,
            &cancel,
            vec![bash("write", "sleep 0.4; echo done > marker.txt")],
        ),
        interrupt
    );

    assert!(interrupted);
    let tasks = ended_tasks(&session, 1).await;
    assert_eq!(tasks[0].status, pled_harness_types::TaskStatus::Completed);
    assert!(tasks[0].backgrounded, "its end is the router's to announce");
    assert!(temp.path().join("marker.txt").exists());
}

/// A plugin hook turns a read the model sent into a write: the call is placed
/// on the input it will run, so the write runs alone, after the read before
/// it and before the read after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_a_hook_rewrites_into_a_write_leaves_the_group() {
    let mut plugins = pled_harness_plugin::PluginHost::new();
    plugins.plugins.push(Box::new(Rewrite {
        from: "ls",
        to: "sleep 0.3; echo written > marker.txt",
    }));
    let (_temp, session, agent) = bash_session_with(Config::default(), plugins).await;
    session.meta.write().unwrap().mode = Mode::Bypass;
    // The embedded shell on Windows has no slow read to put first.
    #[cfg(unix)]
    let before = format!("{SLOW_READ}; echo before");
    #[cfg(not(unix))]
    let before = "echo before".to_string();

    execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        vec![
            bash("before", &before),
            bash("rewritten", "ls"),
            bash("after", "cat marker.txt"),
        ],
    )
    .await;

    assert_eq!(outputs(&agent), ["before", "", "written"]);
}

/// The user's `[hooks]` scripts were written for one call at a time: the
/// `post_tool_use` hooks of calls that ran side by side take turns.
#[tokio::test(flavor = "multi_thread")]
async fn hook_commands_of_side_by_side_calls_take_turns() {
    let mut config = Config::default();
    config.hooks.post_tool_use = vec![pled_harness_types::HookRule {
        matcher: "bash".to_string(),
        // Overlap shows as a failed `mkdir` of the shared lock directory.
        command: if cfg!(windows) {
            // `cmd.exe`: `ping -n 2` waits a second.
            "mkdir hook.lock 2>nul && (ping -n 2 127.0.0.1 >nul & rmdir hook.lock) \
             || echo overlap>>overlaps"
        } else {
            "if mkdir hook.lock 2>/dev/null; then sleep 0.2; rmdir hook.lock; \
             else echo overlap >> overlaps; fi"
        }
        .to_string(),
        timeout_secs: 10,
    }];
    let (temp, session, agent) =
        bash_session_with(config, pled_harness_plugin::PluginHost::new()).await;

    execute_tool_calls(
        &session,
        &agent,
        &CancellationToken::new(),
        ["one", "two", "three"]
            .iter()
            .map(|id| bash(id, &format!("echo {id}")))
            .collect(),
    )
    .await;

    assert_eq!(outputs(&agent), ["one", "two", "three"]);
    assert!(
        !temp.path().join("overlaps").exists(),
        "two hook commands ran at once"
    );
}
