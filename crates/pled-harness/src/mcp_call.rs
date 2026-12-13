//! `pled mcp list|describe|call` as a session's command runs them: the daemon
//! that started the command (`PLED_SOCKET`) answers from its MCP pool, for
//! the session the command belongs to (`PLED_SESSION`). No second server
//! instance is ever started from here.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{MCP_CLI_ARGS_MAX_BYTES, McpCliOp, Reply, Request, SessionId};
use serde_json::Value;

use super::McpAction;

#[cfg(test)]
#[path = "mcp_call_tests.rs"]
mod mcp_call_tests;

/// A slow tool may run as long as its server's own timeout; the wait for the
/// daemon's answer must outlast it.
const REPLY_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub(super) fn is_session_action(action: Option<&McpAction>) -> bool {
    match action {
        None | Some(McpAction::List) => SessionEnv::from_env().is_some(),
        Some(McpAction::Describe { .. } | McpAction::Call { .. }) => true,
        Some(McpAction::Add { .. } | McpAction::Remove { .. }) => false,
    }
}

/// Which daemon and session the command runs for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEnv {
    pub socket: Option<PathBuf>,
    pub session: SessionId,
}

impl SessionEnv {
    /// `PLED_SESSION` (and `PLED_SOCKET`), set for the commands of a session.
    pub fn from_env() -> Option<Self> {
        Self::from_vars(
            std::env::var_os("PLED_SOCKET"),
            std::env::var("PLED_SESSION").ok(),
        )
    }

    fn from_vars(socket: Option<std::ffi::OsString>, session: Option<String>) -> Option<Self> {
        let session = session.filter(|s| !s.trim().is_empty())?;
        Some(Self {
            socket: socket.filter(|s| !s.is_empty()).map(PathBuf::from),
            session: SessionId::new(session),
        })
    }

    /// For the operations that only make sense inside a session.
    pub fn require() -> anyhow::Result<Self> {
        Self::from_env().with_context(|| t!("cli-mcp-session-missing"))
    }
}

/// The JSON arguments of `call`: `--json`, else what stdin holds (empty: `{}`).
pub fn call_args(json: Option<&str>, stdin: Option<String>) -> anyhow::Result<Value> {
    let text = match (json, stdin.as_deref()) {
        (Some(json), _) => json,
        (None, Some(stdin)) => stdin,
        (None, None) => "",
    };
    if text.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    let value: Value = serde_json::from_str(text).with_context(|| t!("cli-mcp-json-invalid"))?;
    if !value.is_object() {
        bail!("{}", t!("cli-mcp-json-object"));
    }
    if value.to_string().len() > MCP_CLI_ARGS_MAX_BYTES {
        bail!(
            "{}",
            t!("cli-mcp-args-too-large", limit = MCP_CLI_ARGS_MAX_BYTES)
        );
    }
    Ok(value)
}

/// Piped or redirected stdin, read whole (bounded); `None` on a terminal, so
/// a hand-typed `pled mcp call s t` does not wait for input.
pub fn read_stdin() -> anyhow::Result<Option<String>> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Ok(None);
    }
    let mut text = String::new();
    stdin
        .lock()
        .take(MCP_CLI_ARGS_MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .with_context(|| t!("cli-mcp-stdin-failed"))?;
    if text.len() > MCP_CLI_ARGS_MAX_BYTES {
        bail!(
            "{}",
            t!("cli-mcp-args-too-large", limit = MCP_CLI_ARGS_MAX_BYTES)
        );
    }
    Ok(Some(text))
}

/// Send `op` to the daemon, print its text, and fail (exit 1) on its error.
pub fn run(env: &SessionEnv, op: McpCliOp, paths: &Paths) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .with_context(|| t!("cli-runtime-create-failed"))?;
    let request = Request::McpCli {
        session: env.session.clone(),
        op: Box::new(op),
    };
    let socket = env
        .socket
        .clone()
        .with_context(|| t!("cli-mcp-socket-missing"))?;
    let paths = paths.clone();
    let reply = rt.block_on(async move {
        let mut options = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        options.socket = Some(socket);
        // The daemon that started this command is running; a missing one is an error.
        options.spawn_daemon = false;
        options.request_timeout = REPLY_TIMEOUT;
        let (client, _events) = Client::connect(options)
            .await
            .with_context(|| t!("cli-mcp-connect-failed"))?;
        client
            .request(request)
            .await
            .with_context(|| t!("cli-sessions-request-failed"))
    })?;
    match reply {
        Reply::McpCli(reply) if reply.is_error => bail!("{}", reply.text.trim_end()),
        Reply::McpCli(reply) => {
            print!("{}", with_newline(&reply.text));
            Ok(())
        }
        Reply::Error { message } => bail!("{message}"),
        other => bail!(
            "{}",
            t!("cli-unexpected-reply", reply = format!("{other:?}"))
        ),
    }
}

fn with_newline(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}
