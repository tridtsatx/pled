//! `Request::McpCli`: `pled mcp list|describe|call` run by a command of a
//! session, answered from the daemon's one MCP pool. The command's permission
//! was settled in the `bash` tool before it ran (see `pled_harness_risk::mcp_cli`),
//! so this only enforces what holds regardless of how the request arrived.
//!
//! Files a call writes (images, audio, resources, long text) go to
//! `Paths::mcp_blob_dir()/<session>`: bounded per session by
//! `pled_harness_mcp::blobs`, swept when the daemon starts.

use pled_harness_tools::ToolKind;
use pled_harness_types::{MCP_CLI_OUTPUT_MAX_CHARS, McpCliOp, McpCliReply, Reply, SessionId};

use super::Core;

#[cfg(windows)]
pub(crate) mod windows {
    use std::io;
    use std::sync::{Arc, Weak};

    use pled_harness_exec::job::{Job, StartEndpoint, TaskEndpoint};
    use pled_harness_ipc::{Endpoint, Listener, Stream};
    use pled_harness_risk::mcp_cli::{McpCli, parse};
    use pled_harness_sandbox::windows::RestrictedCommand;
    use pled_harness_types::{
        Envelope, MCP_CLI_ARGS_MAX_BYTES, McpCliOp, PROTOCOL_VERSION, Reply, Request,
        ServerMessage, SessionId,
    };
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio_util::task::AbortOnDropHandle;

    use crate::{Core, Session};

    // Never open the daemon pipe to restricted tokens. Only a literal, standalone
    // CLI command can authorize an operation. Neither shell chains nor MCP servers
    // receive a general-purpose session connection.
    #[derive(Debug)]
    struct Grant {
        core: Weak<Core>,
        request: Request,
    }

    fn authorized(session: &SessionId, command: &str) -> Option<Request> {
        let op = match parse(command)? {
            McpCli::List => McpCliOp::List,
            McpCli::Describe { server, tool } => McpCliOp::Describe { server, tool },
            McpCli::Call { server, tool, args } => {
                let args: serde_json::Value =
                    serde_json::from_str(args.as_deref().unwrap_or("{}")).ok()?;
                if !args.is_object() {
                    return None;
                }
                McpCliOp::Call { server, tool, args }
            }
        };
        Some(Request::McpCli {
            session: session.clone(),
            op: Box::new(op),
        })
    }

    pub(crate) fn configure(spec: &mut pled_harness_exec::TaskSpec, session: &Session) {
        if let Some(request) = authorized(&session.id, &spec.command)
            && let Some(core) = session.idle_watch.core()
        {
            spec.endpoint = Some(Arc::new(Grant {
                core: Arc::downgrade(&core),
                request,
            }));
        }
    }

    impl TaskEndpoint for Grant {
        fn bind(&self, run: &mut RestrictedCommand) -> io::Result<StartEndpoint> {
            let endpoint = Endpoint::new(format!("pled-mcp-{:032x}", rand::random::<u128>()));
            let capability = run.set_cli_endpoint(endpoint.path());
            let listener = pled_harness_ipc::bind_launch(&endpoint, capability)?;
            let core = self.core.clone();
            let request = self.request.clone();
            Ok(Box::new(move |job| {
                AbortOnDropHandle::new(tokio::spawn(async move {
                    if let Err(error) = serve(listener, job, core, request).await {
                        log::debug!("sandbox MCP pipe: {error}");
                    }
                }))
            }))
        }
    }

    async fn receive(reader: &mut BufReader<Stream>) -> io::Result<Envelope> {
        let mut bytes = Vec::new();
        let limit = MCP_CLI_ARGS_MAX_BYTES + 4096;
        reader
            .take(limit as u64)
            .read_until(b'\n', &mut bytes)
            .await?;
        if bytes.last() != Some(&b'\n') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let env: Envelope = serde_json::from_slice(&bytes)?;
        env.req.validate().map_err(io::Error::other)?;
        Ok(env)
    }

    async fn send(stream: &mut Stream, id: u64, reply: Reply) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&ServerMessage::Reply { id, reply })?;
        bytes.push(b'\n');
        stream.write_all(&bytes).await
    }

    async fn serve(
        listener: Listener,
        job: Weak<Job>,
        core: Weak<Core>,
        expected: Request,
    ) -> io::Result<()> {
        let stream = listener.accept().await?;
        drop(listener);
        let denied = io::ErrorKind::PermissionDenied;
        let pid = stream.peer_pid().ok_or(denied)?;
        if !job.upgrade().is_some_and(|job| job.contains_pid(pid)) {
            return Err(denied.into());
        }
        let mut reader = BufReader::new(stream);
        let hello = receive(&mut reader).await?;
        if !matches!(&hello.req, Request::Hello(client) if client.protocol == PROTOCOL_VERSION) {
            return Err(denied.into());
        }
        send(
            reader.get_mut(),
            hello.id,
            Reply::Hello {
                daemon_version: pled_harness_config::APP_VERSION.to_owned(),
                protocol: PROTOCOL_VERSION,
                pid: std::process::id(),
            },
        )
        .await?;
        let env = receive(&mut reader).await?;
        if env.req != expected {
            return Err(denied.into());
        }
        let core = core.upgrade().ok_or(io::ErrorKind::NotConnected)?;
        let reply = core.handle_global(&expected).await.ok_or(denied)?;
        send(reader.get_mut(), env.id, reply).await
    }

    #[test]
    fn cli_grant_excludes_chains_and_is_bound_to_session_and_arguments() {
        let id = SessionId::generate();
        let call = r#"pled mcp call fake echo --json '{"text":"one"}'"#;
        let expected = authorized(&id, call).unwrap();
        assert!(authorized(&id, &format!("echo ok && {call}")).is_none());
        assert_ne!(authorized(&SessionId::generate(), call).unwrap(), expected);
        assert_ne!(
            authorized(&id, &call.replace("one", "two")).unwrap(),
            expected
        );
    }
}

fn failed(text: impl Into<String>) -> Reply {
    Reply::McpCli(McpCliReply {
        text: text.into(),
        is_error: true,
    })
}

impl Core {
    pub(crate) async fn mcp_cli_reply(&self, session: &SessionId, op: &McpCliOp) -> Reply {
        let session_id = session;
        let Some(session) = self.session(session_id) else {
            return failed(format!("session {session_id} is not open in this daemon"));
        };
        if let McpCliOp::Call { server, tool, .. } = op {
            // Native MCP tools never run under retention; neither does this path.
            let name = pled_harness_mcp::tool_name(server, tool);
            if let Some(reason) =
                crate::permissions::zdr_tool_violation(&session, &name, ToolKind::Exec)
            {
                return failed(reason);
            }
        }
        let out_dir = self.deps.paths.mcp_blob_dir().join(session_id.as_str());
        let cap = session
            .config
            .context
            .tool_output_cap_chars
            .min(MCP_CLI_OUTPUT_MAX_CHARS);
        Reply::McpCli(self.deps.mcp.run_cli(op, out_dir, cap).await)
    }
}
