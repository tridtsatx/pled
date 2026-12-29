//! The transports on Windows, against `.cmd` shims: what an npm-installed `claude` is, and
//! what std starts only when told the extension. No real CLI and no network; the process a
//! shim starts is this test binary running the `sleeper` role below, so a test can tell
//! whether a killed tree took it along.
#![cfg(windows)]

use std::os::windows::io::{AsRawHandle, HandleOrNull, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pled_harness_transport::antigravity::{AntigravityConfig, AntigravityTransport};
use pled_harness_transport::claude::{ClaudeConfig, ClaudeTransport};
use pled_harness_transport::{
    LoopTransport, McpServerSpec, SessionSpec, SystemPrompt, TransportSession, UserInput,
};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// Answers what `claude --version` and `claude auth status` ask, as a package manager's shim.
const CLAUDE_STATUS: &str = "@echo off\r\nif \"%~1\"==\"auth\" goto auth\r\n\
    echo 2.1.326 (Claude Code)\r\nexit /b 0\r\n:auth\r\n\
    echo {\"loggedIn\":true,\"authMethod\":\"claude.ai\"}\r\nexit /b 0\r\n";

/// Starts two sleepers (one with `start /b`, one in the foreground) and never reads stdin.
const CLAUDE_TREE: &str = "@echo off\r\n\
    start /b \"\" \"%PLED_W_SLEEPER%\" --ignored --exact sleeper\r\n\
    \"%PLED_W_SLEEPER%\" --ignored --exact sleeper\r\n";

/// An `agy acp` that answers `initialize`, `session/new` and `session/close`, then starts the
/// two sleepers and lingers.
const AGY_TREE: &str = "@echo off\r\nset /p line=\r\n\
    echo {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1}}\r\nset /p line=\r\n\
    echo {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"s1\"}}\r\nset /p line=\r\n\
    echo {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\r\n\
    start /b \"\" \"%PLED_W_SLEEPER%\" --ignored --exact sleeper\r\n\
    \"%PLED_W_SLEEPER%\" --ignored --exact sleeper\r\n";

/// Not a test: the long-lived process the shims start. It leaves a marker named by its pid,
/// then sleeps until something kills it.
#[test]
#[ignore = "a role the other tests start, not a test"]
fn sleeper() {
    let marks = std::env::var_os("PLED_W_MARKS").expect("set by the test that starts it");
    std::fs::write(
        Path::new(&marks).join(format!("{}.pid", std::process::id())),
        "",
    )
    .expect("marker");
    std::thread::sleep(Duration::from_secs(120));
}

/// A directory of shims, a directory for the sleepers' markers, and the environment that
/// makes both reachable for a CLI.
struct Shims {
    root: tempfile::TempDir,
    env: Vec<(String, String)>,
}

impl Shims {
    fn new(files: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let bin = root.path().join("bin");
        let marks = root.path().join("marks");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::create_dir_all(&marks).expect("marks");
        for (name, text) in files {
            std::fs::write(bin.join(name), text).expect("shim");
        }
        let mut dirs = vec![bin];
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        let path = std::env::join_paths(dirs).expect("a PATH");
        let sleeper = std::env::current_exe().expect("this test binary");
        let env = vec![
            ("PATH".to_string(), path.to_string_lossy().into_owned()),
            ("PLED_W_SLEEPER".to_string(), sleeper.display().to_string()),
            ("PLED_W_MARKS".to_string(), marks.display().to_string()),
        ];
        Self { root, env }
    }

    fn bin(&self) -> PathBuf {
        self.root.path().join("bin")
    }

    /// The pids of the sleepers that have started.
    fn sleepers(&self) -> Vec<u32> {
        std::fs::read_dir(self.root.path().join("marks"))
            .expect("marks")
            .filter_map(|entry| entry.ok()?.path().file_stem()?.to_str()?.parse().ok())
            .collect()
    }

    async fn sleepers_started(&self, count: usize) -> Vec<u32> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let pids = self.sleepers();
            if pids.len() >= count {
                return pids;
            }
            assert!(Instant::now() < deadline, "only {pids:?} sleepers started");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

fn open_to_wait(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: a plain access-rights open of a process id.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    // SAFETY: `raw` is a new handle or null, owned by nothing else.
    OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) }).ok()
}

/// A process that is no longer there, or ends within ten seconds.
fn gone_soon(pid: u32) -> bool {
    let Some(process) = open_to_wait(pid) else {
        return true;
    };
    // SAFETY: a valid process handle opened with SYNCHRONIZE.
    unsafe { WaitForSingleObject(process.as_raw_handle(), 10_000) == WAIT_OBJECT_0 }
}

fn claude_transport(shims: &Shims, command: PathBuf) -> ClaudeTransport {
    ClaudeTransport::new(
        ClaudeConfig {
            command,
            max_live: 2,
            runtime_dir: shims.root.path().join("rt"),
            extra_env: shims.env.clone(),
        },
        None,
    )
}

fn agy_transport(shims: &Shims, command: PathBuf) -> AntigravityTransport {
    let data_dir = shims.root.path().join("data");
    AntigravityTransport::new(AntigravityConfig {
        command,
        args: vec![],
        extra_env: shims.env.clone(),
        ..AntigravityConfig::new(data_dir)
    })
}

fn spec(cwd: &Path) -> SessionSpec {
    SessionSpec {
        cwd: cwd.to_path_buf(),
        model: String::new(),
        effort: None,
        system: SystemPrompt::default(),
        mcp: McpServerSpec {
            command: PathBuf::new(),
            args: Vec::new(),
            tools: Vec::new(),
            http: None,
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    }
}

#[tokio::test]
async fn claude_status_runs_the_cmd_shim_a_bare_name_finds_on_path() {
    // The `sh` script npm writes beside the shim cannot run on Windows and must not win.
    let shims = Shims::new(&[
        ("claude.cmd", CLAUDE_STATUS),
        ("claude", "#!/bin/sh\nexit 1\n"),
    ]);
    let status = claude_transport(&shims, PathBuf::from("claude"))
        .status()
        .await;

    assert!(status.installed, "{status:?}");
    assert_eq!(status.version.as_deref(), Some("2.1.326"));
    assert_eq!(status.signed_in, Some(true));
    assert_eq!(status.detail, "Claude Code 2.1.326 · claude.ai");
}

#[tokio::test]
async fn claude_status_runs_the_shim_beside_a_command_given_without_its_extension() {
    let shims = Shims::new(&[("claude.cmd", CLAUDE_STATUS)]);
    let status = claude_transport(&shims, shims.bin().join("claude"))
        .status()
        .await;

    assert!(status.installed, "{status:?}");
    assert_eq!(status.version.as_deref(), Some("2.1.326"));
}

#[tokio::test]
async fn agy_status_runs_its_cmd_shim() {
    let shims = Shims::new(&[("agy.cmd", "@echo off\r\necho agy 1.5.24\r\n")]);
    let status = agy_transport(&shims, PathBuf::from("agy")).status().await;

    assert!(status.installed, "{status:?}");
    assert_eq!(status.version.as_deref(), Some("1.5.24"));
}

#[tokio::test]
async fn a_cli_nobody_installed_is_reported_as_missing() {
    let shims = Shims::new(&[]);
    let claude = claude_transport(&shims, PathBuf::from("pled-no-such-claude"))
        .status()
        .await;
    assert!(!claude.installed, "{claude:?}");
    let agy = agy_transport(&shims, PathBuf::from("pled-no-such-agy"))
        .status()
        .await;
    assert!(!agy.installed, "{agy:?}");
}

/// Opens a Claude session on a shim that starts two sleepers, runs one turn so the CLI is
/// spawned, and returns what is needed to end it and to look at the sleepers.
async fn claude_with_sleepers(
    shims: &Shims,
) -> (ClaudeTransport, Box<dyn TransportSession>, Vec<u32>) {
    let transport = claude_transport(shims, PathBuf::from("claude"));
    let session = transport.open(spec(shims.root.path())).await.expect("open");
    let stream = session
        .send(UserInput {
            text: "hello".into(),
            images: vec![],
        })
        .await
        .expect("send spawns the shim");
    let sleepers = shims.sleepers_started(2).await;
    drop(stream);
    (transport, session, sleepers)
}

#[tokio::test]
async fn closing_a_claude_session_ends_the_shim_and_its_children() {
    let shims = Shims::new(&[("claude.cmd", CLAUDE_TREE)]);
    let (_transport, session, sleepers) = claude_with_sleepers(&shims).await;

    session.close().await;

    for pid in sleepers {
        assert!(gone_soon(pid), "sleeper {pid} survived close()");
    }
}

#[tokio::test]
async fn dropping_a_claude_session_ends_the_shim_and_its_children() {
    let shims = Shims::new(&[("claude.cmd", CLAUDE_TREE)]);
    let (transport, session, sleepers) = claude_with_sleepers(&shims).await;

    drop(session);
    drop(transport);

    for pid in sleepers {
        assert!(gone_soon(pid), "sleeper {pid} survived the drop");
    }
}

#[tokio::test]
async fn shutting_down_agy_ends_the_shim_and_its_children() {
    let shims = Shims::new(&[("agy.cmd", AGY_TREE)]);
    let transport = agy_transport(&shims, PathBuf::from("agy"));

    // Starts `agy acp`, asks for the models in a throwaway session, then shuts the idle
    // process down: close stdin, wait, stop the tree.
    transport
        .models()
        .await
        .expect("the shim answers the handshake");

    let sleepers = shims.sleepers();
    assert!(!sleepers.is_empty(), "the shim never started a sleeper");
    for pid in sleepers {
        assert!(gone_soon(pid), "sleeper {pid} survived the shutdown");
    }
}
