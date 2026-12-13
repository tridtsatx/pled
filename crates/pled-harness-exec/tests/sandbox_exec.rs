//! Tasks started under a sandbox policy. Where the host cannot create the OS
//! sandbox (nested bwrap, no `bwrap`) the confinement checks are skipped with
//! the reason printed, and the refusal/degradation behaviour is checked instead.

#[cfg(windows)]
#[path = "../../pled-harness-core/src/test_worker.rs"]
mod test_worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_exec::{ExecError, TaskManager, TaskSpec, WaitResult};
use pled_harness_sandbox::{OsSandboxStatus, SandboxLaunch, probe_os_sandbox};
use pled_harness_types::{AgentId, ExecConfig, SandboxMode, SandboxPolicy, SessionId};

struct Env {
    _guard: tempfile::TempDir,
    spool: PathBuf,
    proj: PathBuf,
    outside: PathBuf,
    tmp: PathBuf,
}

fn env() -> Env {
    let guard = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(guard.path()).unwrap();
    let env = Env {
        spool: base.join("spool"),
        proj: base.join("proj"),
        outside: base.join("outside"),
        tmp: base.join("tmp"),
        _guard: guard,
    };
    for dir in [&env.proj, &env.outside, &env.tmp] {
        std::fs::create_dir_all(dir).unwrap();
    }
    env
}

fn policy(env: &Env, mode: SandboxMode) -> SandboxPolicy {
    SandboxPolicy {
        mode,
        writable_roots: vec![env.proj.clone(), env.tmp.clone()],
        ..SandboxPolicy::off(env.proj.clone(), env.tmp.clone())
    }
}

fn spec(env: &Env, command: &str, policy: SandboxPolicy) -> TaskSpec {
    let mut spec = TaskSpec::new(
        SessionId::generate(),
        AgentId::generate(),
        command,
        env.proj.clone(),
    );
    spec.sandbox = Some(Arc::new(SandboxLaunch::new(Arc::new(policy), None)));
    spec
}

async fn run(env: &Env, spec: TaskSpec) -> Result<(Option<i32>, String), ExecError> {
    let mgr = TaskManager::new(env.spool.clone(), ExecConfig::default());
    let info = mgr.spawn(spec).await?;
    let WaitResult::Ended(ended) = mgr.wait(&info.id, Duration::from_secs(30), false).await else {
        panic!("task did not end");
    };
    assert!(ended.status.is_terminal());
    let output = std::fs::read_to_string(&ended.output_path).unwrap_or_default();
    Ok((ended.exit_code, output))
}

fn available() -> bool {
    match probe_os_sandbox() {
        OsSandboxStatus::Available => true,
        #[cfg(windows)]
        OsSandboxStatus::Partial { .. } => true,
        OsSandboxStatus::Unavailable { reason } => {
            eprintln!("SKIPPED live bwrap check: {reason}");
            false
        }
    }
}

#[tokio::test]
async fn off_mode_runs_unconfined() {
    let env = env();
    let target = env.outside.join("f");
    let cmd = "echo hi > ../outside/f";
    let (code, _) = run(&env, spec(&env, cmd, policy(&env, SandboxMode::Off)))
        .await
        .unwrap();
    assert_eq!(code, Some(0));
    assert!(target.exists());
}

#[tokio::test]
async fn default_mode_confines_or_degrades() {
    let env = env();
    let inside = env.proj.join("in");
    let outside = env.outside.join("out");
    #[cfg(not(windows))]
    let cmd = r#"echo a > in; echo b > ../outside/out; echo "$TMPDIR""#;
    #[cfg(windows)]
    let cmd =
        r#"echo a > in; echo b > ../outside/out; echo ok > "$TMPDIR/scratch"; echo "$TMPDIR""#;
    let (_, output) = run(&env, spec(&env, cmd, policy(&env, SandboxMode::Default)))
        .await
        .unwrap();
    assert!(inside.exists(), "the project is writable either way");
    if available() {
        assert!(!outside.exists(), "outside the project is read-only");
        #[cfg(not(windows))]
        assert!(output.contains(&env.tmp.display().to_string()), "{output}");
        #[cfg(windows)]
        assert_eq!(
            std::fs::read(env.tmp.join("scratch")).unwrap(),
            b"ok\n",
            "{output}"
        );
    } else {
        assert!(outside.exists(), "degraded mode runs unwrapped");
    }
}

#[tokio::test]
async fn strict_mode_runs_confined_or_refuses_and_cleans_up() {
    let env = env();
    let strict = policy(&env, SandboxMode::Strict);
    let result = run(&env, spec(&env, "echo ok", strict)).await;
    if available() {
        #[cfg(windows)]
        assert_eq!(result.as_ref().unwrap().0, Some(0), "{result:?}");
        // Strict hides everything not listed; with no system roots the shell
        // may not even start, so only the absence of a refusal is asserted.
        assert!(!matches!(result, Err(ExecError::Sandbox(_))));
    } else {
        let Err(ExecError::Sandbox(err)) = result else {
            panic!("strict must refuse without an OS sandbox");
        };
        assert!(err.to_string().contains("sandbox.mode"), "{err}");
        let leftovers = std::fs::read_dir(&env.spool)
            .map(|dir| dir.count())
            .unwrap_or(0);
        assert_eq!(leftovers, 0, "a refused task leaves no spool file");
    }
}

#[tokio::test]
async fn refused_spawn_is_not_registered() {
    let env = env();
    if available() {
        return;
    }
    let mgr = TaskManager::new(env.spool.clone(), ExecConfig::default());
    let refused = mgr
        .spawn(spec(&env, "true", policy(&env, SandboxMode::Strict)))
        .await;
    assert!(matches!(refused, Err(ExecError::Sandbox(_))));
    assert!(mgr.list(None).is_empty());
}
