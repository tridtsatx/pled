//! The session's allowlist proxy and the launch handed to spawned commands.

use std::sync::Arc;

#[cfg(any(unix, windows))]
use pled_harness_net::sandbox_proxy::{ProxyConfig, SandboxProxy};
#[cfg(any(unix, windows))]
use pled_harness_sandbox::NetBridge;
use pled_harness_sandbox::SandboxLaunch;
use pled_harness_types::{NetworkPolicy, SandboxPolicy, SessionId};

use super::{SandboxCtl, State};

/// The running allowlist proxy of a session and the hosts it was started for.
#[cfg(any(unix, windows))]
pub(super) struct Proxy {
    pub(super) server: SandboxProxy,
    pub(super) hosts: Vec<String>,
}

/// Start, restart or stop the session's allowlist proxy so it runs exactly
/// while `policy` allows named hosts, for exactly those hosts. Returns a
/// status warning when it cannot start (commands then refuse: they never run
/// with an open network).
#[cfg(any(unix, windows))]
pub(super) fn reconcile_proxy(
    state: &mut State,
    ctl: &SandboxCtl,
    session: &SessionId,
    policy: &SandboxPolicy,
) -> Option<String> {
    #[cfg(windows)]
    let _ = ctl;
    let wanted = match &policy.network {
        NetworkPolicy::Allowlist(hosts) => Some(hosts),
        NetworkPolicy::Full | NetworkPolicy::Blocked => None,
    };
    match (wanted, &state.proxy) {
        (None, _) => state.proxy = None,
        (Some(hosts), Some(running)) if running.hosts == *hosts => {}
        (Some(hosts), _) => {
            // Retire old connections before the replacement can accept any.
            state.proxy = None;
            #[cfg(unix)]
            let socket = ctl.proxy_socket(session);
            #[cfg(unix)]
            let result = SandboxProxy::start(&socket, ProxyConfig::new(hosts.clone()));
            #[cfg(windows)]
            let result = SandboxProxy::start(ProxyConfig::new(hosts.clone()));
            match result {
                Ok(server) => {
                    state.proxy = Some(Proxy {
                        server,
                        hosts: hosts.clone(),
                    });
                }
                Err(err) => {
                    #[cfg(unix)]
                    log::warn!("sandbox proxy {}: {err}", socket.display());
                    #[cfg(windows)]
                    log::warn!("sandbox proxy {session}: {err}");
                    return Some(pled_harness_i18n::t!(
                        "sandbox-proxy-failed",
                        error = err.to_string()
                    ));
                }
            }
        }
    }
    None
}

#[cfg(not(any(unix, windows)))]
pub(super) fn reconcile_proxy(
    _state: &mut State,
    _ctl: &SandboxCtl,
    _session: &SessionId,
    policy: &SandboxPolicy,
) -> Option<String> {
    matches!(policy.network, NetworkPolicy::Allowlist(_))
        .then(|| pled_harness_i18n::t!("common-sandbox-no-proxy"))
}

/// What spawned commands run under for `policy` with the proxy as it now is.
pub(super) fn launch_for(
    state: &State,
    policy: &Arc<SandboxPolicy>,
    ctl: &SandboxCtl,
) -> Option<Arc<SandboxLaunch>> {
    if !policy.is_enforced() {
        return None;
    }
    #[cfg(not(any(unix, windows)))]
    let bridge = {
        let _ = (state, ctl);
        None
    };
    #[cfg(unix)]
    let bridge = state.proxy.as_ref().and_then(|proxy| {
        match ctl
            .cli
            .get()
            .map_or_else(std::env::current_exe, |cli| Ok(cli.exe.clone()))
        {
            Ok(exe) => Some(NetBridge::new(proxy.server.socket().to_path_buf(), exe)),
            Err(err) => {
                log::warn!("sandbox proxy bridge: cannot find the pled binary: {err}");
                None
            }
        }
    });
    #[cfg(windows)]
    let bridge = {
        let _ = ctl;
        state
            .proxy
            .as_ref()
            .map(|proxy| NetBridge::loopback(proxy.server.port()))
    };
    Some(Arc::new(SandboxLaunch::new(policy.clone(), bridge)))
}
