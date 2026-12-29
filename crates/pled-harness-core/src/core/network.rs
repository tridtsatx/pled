//! The daemon side of the network autotune (`pled_harness_net`): installing the
//! policy, the `NetworkStatus` / `NetworkRetest` requests, the global
//! `Event::NetworkStatus`, and pre-warming a session's provider connection.

use std::sync::Arc;

use pled_harness_types::{Config, Event, ModelRoute, Reply, Request, ToastLevel};

use super::Core;

/// Isolated daemons use only their injected provider. Remote-control integration
/// tests can additionally pin one local relay, never a URL from a later reload.
pub enum NetworkMode {
    Online,
    Isolated { relay: Option<String> },
}

impl NetworkMode {
    pub fn online(&self) -> bool {
        matches!(self, Self::Online)
    }

    // Explicit requests bypass background settings (notably UpdateCheck).
    pub(super) fn permits_request(&self, req: &Request) -> bool {
        self.online()
            || !matches!(
                req,
                Request::UpdateCheck
                    | Request::UpdateInstall
                    | Request::NetworkRetest
                    | Request::BrowseMarketplace { .. }
                    | Request::InstallPlugin { .. }
                    | Request::UninstallPlugin { .. }
                    | Request::Login { .. }
                    | Request::SetApiKey { .. }
                    | Request::SetAuthAccount { .. }
                    | Request::Logout { .. }
                    | Request::SubmitBugReport { .. }
                    | Request::SubmitFeedback { .. }
                    | Request::GetUsageOverview {
                        refresh_quotas: true,
                        ..
                    }
                    | Request::GenerateMedia { .. }
                    | Request::McpAuth { .. }
            )
    }

    pub fn permits_relay(&self, url: &str) -> bool {
        match self {
            Self::Online => true,
            Self::Isolated { relay } => relay.as_deref() == Some(url),
        }
    }
}

/// Apply to the in-memory session config only, never the user's files.
pub(super) fn isolate(config: &mut Config) {
    config.update.check = false;
    config.update.auto = false;
    config.telemetry.enabled = false;
    config.telemetry.heartbeat = false;
    config.network.autotune.prewarm = false;
    config.plugins.marketplace.clear();
    // A session-start hook can itself run an arbitrary network client.
    config.hooks = Default::default();
}

/// Install `[network]` for every HTTP client the daemon builds from now on.
/// Call before the provider registry is built; never waits on the network
/// (the resolver measurement runs in the background).
pub fn install(config: &Config, paths: &pled_harness_config::Paths) {
    pled_harness_net::runtime::install(
        &config.network,
        pled_harness_net::NetworkPaths {
            dns_pick: paths.dns_pick_file(),
            http1_hosts: paths.http1_hosts_file(),
        },
    );
}

impl Core {
    pub(crate) fn handle_network(&self, req: &Request) -> Option<Reply> {
        let status = match req {
            Request::NetworkStatus => pled_harness_net::runtime::status(),
            Request::NetworkRetest => pled_harness_net::runtime::retest(),
            _ => return None,
        };
        Some(Reply::NetworkStatus(Box::new(status)))
    }

    /// Forward every network status change to all clients. The task sleeps on
    /// a watch channel: nothing runs while nothing changes. Ends with the core.
    pub fn spawn_network_events(self: &Arc<Self>) {
        let Some(mut changed) = pled_harness_net::runtime::subscribe() else {
            return;
        };
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut warned: Option<String> = None;
            while changed.changed().await.is_ok() {
                let Some(core) = core.upgrade() else {
                    return;
                };
                let status = pled_harness_net::runtime::status();
                // The fallback is worth a toast in every open session, once per episode;
                // the settings page shows it for as long as it lasts.
                if status.fallback_warning != warned {
                    warned = status.fallback_warning.clone();
                    if let Some(detail) = &warned {
                        core.broadcast_event(Event::Toast {
                            level: ToastLevel::Warn,
                            title: "Encrypted DNS unavailable".to_string(),
                            detail: Some(detail.clone()),
                        });
                    }
                }
                core.emit_global(Event::NetworkStatus(Box::new(status)));
            }
        });
    }

    /// Open the connection to `route`'s provider in the background, so the
    /// session's first request skips DNS and the TLS handshake.
    pub(crate) fn prewarm_route(&self, route: &ModelRoute) {
        let Some(provider) = self.providers().get(&route.provider) else {
            return;
        };
        tokio::spawn(async move { provider.prewarm().await });
    }
}
