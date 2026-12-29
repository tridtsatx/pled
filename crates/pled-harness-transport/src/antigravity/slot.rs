//! `ProcessSlot` lifecycle and initialized `agy acp` subprocess spawning.

use std::sync::Arc;

use pled_harness_types::AntigravityProcessMode;
use tokio::sync::Mutex;

use crate::TransportError;
use crate::antigravity::agent_file::write_agent_file;
use crate::antigravity::args::build_spawn_args;
use crate::antigravity::protocol::{build_initialize_params, parse_initialize_result};
use crate::antigravity::rpc::RpcProcess;
use crate::antigravity::{
    AUTO_COMPACT_ENV_KEY, AUTO_COMPACT_ENV_VALUE, AntigravityConfig, CONTROL_RPC_TIMEOUT,
    LOGIN_HINT, TransportInner,
};

pub(crate) struct ProcessSlot {
    pub(super) stable: String,
    pub(super) native_web_search: bool,
    pub(super) process: Mutex<Option<Arc<RpcProcess>>>,
}

impl ProcessSlot {
    pub(super) async fn ensure_process(
        &self,
        inner: &TransportInner,
        use_per_session: bool,
        use_http_mcp: bool,
    ) -> Result<Arc<RpcProcess>, TransportError> {
        let mut process = self.process.lock().await;
        if let Some(existing) = process.as_ref()
            && existing.is_alive()
        {
            return Ok(Arc::clone(existing));
        }

        inner.maybe_cleanup_orphans();
        let proc = spawn_initialized_process(
            &inner.config,
            &self.stable,
            self.native_web_search,
            use_per_session,
            use_http_mcp,
        )
        .await?;
        inner.set_detected_version(proc.capabilities().server_version);

        // If `Auto` requested single-process but the binary did not advertise HTTP MCP,
        // fall back once to `--process-per-session`.
        let proc = if inner.config.process_mode == AntigravityProcessMode::Auto
            && !use_per_session
            && !proc.capabilities().mcp_http
            && use_http_mcp
        {
            proc.shutdown().await;
            let fallback = spawn_initialized_process(
                &inner.config,
                &self.stable,
                self.native_web_search,
                true,
                use_http_mcp,
            )
            .await?;
            inner.set_detected_version(fallback.capabilities().server_version);
            fallback
        } else {
            proc
        };

        *process = Some(Arc::clone(&proc));
        Ok(proc)
    }

    pub(super) async fn release(self: Arc<Self>) {
        if let Some(mut slot) = Arc::into_inner(self)
            && let Some(proc) = slot.process.get_mut().take()
        {
            proc.shutdown().await;
        }
    }
}

impl Drop for ProcessSlot {
    fn drop(&mut self) {
        if let Some(proc) = self.process.get_mut() {
            proc.kill_now_sync();
        }
    }
}

async fn spawn_initialized_process(
    config: &AntigravityConfig,
    stable: &str,
    native_web_search: bool,
    use_per_session: bool,
    include_loopback_no_proxy: bool,
) -> Result<Arc<RpcProcess>, TransportError> {
    let workspace = write_agent_file(
        &config.data_dir,
        stable,
        native_web_search,
        config.mcp_tool_timeout_secs,
    )?;
    let args = build_spawn_args(
        &config.args,
        use_per_session,
        &config.cli_dir_name,
        workspace.path(),
    );
    let proc = RpcProcess::spawn(
        &config.command,
        &args,
        workspace,
        &[(AUTO_COMPACT_ENV_KEY, AUTO_COMPACT_ENV_VALUE)],
        &config.extra_env,
        include_loopback_no_proxy,
    )?;

    let init_resp = match proc
        .request(
            "initialize",
            build_initialize_params(),
            Some(CONTROL_RPC_TIMEOUT),
        )
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            proc.shutdown().await;
            return Err(err.into_transport_error(LOGIN_HINT));
        }
    };
    proc.set_capabilities(parse_initialize_result(&init_resp));
    Ok(proc)
}
