//! Global request handlers: MCP servers, plugins, models, sessions.

use pled_harness_types::{Event, Reply, Request};

use super::Core;

/// How long a `ListModels` with nothing cached waits for the background
/// catalog fetches before it answers with what it has.
const EMPTY_LIST_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

impl Core {
    /// Requests that need no session: the session list and its management
    /// (`core/sessions.rs`), `ListModels`, MCP, and Plugin requests.
    /// Used by the daemon for unattached connections too.
    pub async fn handle_global(&self, req: &Request) -> Option<Reply> {
        if !self.network.permits_request(req) {
            return Some(Reply::Error {
                message: std::io::ErrorKind::NetworkUnreachable.to_string(),
            });
        }
        match req {
            // A daemon-level reading, so it answers on an unattached connection
            // too: the point is to inspect a busy daemon from outside it.
            Request::RuntimeStats => {
                let (core, providers) = self.stats();
                Some(Reply::RuntimeStats {
                    stats: Box::new(pled_harness_types::RuntimeStatsReply { core, providers }),
                })
            }
            Request::ListSessions { limit, cwd, before } => Some(
                self.list_sessions_reply(*limit, cwd.as_deref(), before.as_ref())
                    .await,
            ),
            Request::DeleteSession { session } => Some(self.delete_session_reply(session).await),
            Request::RenameSession { session, name } => {
                Some(self.rename_session_reply(session, name.as_deref()).await)
            }
            Request::CloneSession {
                session,
                upto_item_seq,
                exclusive,
                name,
            } => Some(
                self.clone_session_reply(session, *upto_item_seq, *exclusive, name.as_deref())
                    .await,
            ),
            Request::ArchiveSession { session, archived } => {
                Some(self.archive_session_reply(session, *archived).await)
            }
            Request::PinSession { session, pinned } => {
                let pinned = *pinned;
                Some(
                    self.finish_mutation(session, |core, id| async move {
                        core.pin_session_reply(&id, pinned).await
                    })
                    .await,
                )
            }
            Request::BulkSessions { sessions, op } => {
                Some(self.bulk_sessions_reply(sessions, *op).await)
            }
            Request::SearchSessions { query, limit, cwd } => Some(
                self.search_sessions_reply(query, *limit, cwd.as_deref())
                    .await,
            ),
            Request::ListModels => {
                // Answers from what is known and never waits on a provider's
                // network: the client has a deadline, and one stuck catalog
                // (a transport that times out after 20 s) must not turn every
                // model-list request into a timeout. Stale or never-fetched
                // catalogs refresh in the background (`CatalogCache`: one
                // fetch per provider) and the fresh list is pushed below.
                let providers = self.providers();
                // The reference catalog's disk copy (first call only); a stale
                // one starts a background fetch, followed below like a
                // provider's.
                let reference = providers.reference();
                reference.ensure().await;
                // Promo windows ride the same refresh: their pages are read when
                // stale, and the push below follows that fetch too.
                let promos = providers.promos();
                promos.ensure().await;
                self.refresh_context_windows();
                let (mut models, mut waiters) = providers.list_models_nowait();
                waiters.extend(reference.in_flight().map(|n| n.notified_owned()));
                waiters.extend(promos.in_flight().map(|n| n.notified_owned()));
                if !waiters.is_empty() {
                    // One task per request; overlapping calls may broadcast a
                    // duplicate, which clients fold idempotently.
                    let core = self.self_weak.get().cloned().unwrap_or_default();
                    let known = models.clone();
                    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
                    tokio::spawn(async move {
                        for w in waiters {
                            w.await;
                        }
                        let _ = done_tx.send(());
                        let Some(core) = core.upgrade() else {
                            return;
                        };
                        // A refresh that failed or found nothing new changes
                        // nothing: no push.
                        let (models, _) = core.providers().list_models_nowait();
                        if models != known {
                            core.refresh_context_windows();
                            // Global: a client that has not attached a session
                            // (the picker before the first open) gets it too.
                            core.emit_global(Event::ModelsUpdated { models });
                        }
                    });
                    // Nothing known at all (first start), or an HTTP provider
                    // with no list yet whose first fetch is running (a partial
                    // answer would overwrite the client's cache and the picker
                    // would pop providers in): fast catalogs get a moment to
                    // land. A slow one is left to the push.
                    if models.is_empty() || providers.has_cold_catalog_in_flight() {
                        let _ = tokio::time::timeout(EMPTY_LIST_GRACE, done_rx).await;
                        models = providers.list_models_nowait().0;
                    }
                }
                Some(Reply::Models { models })
            }
            Request::RefreshModels => {
                // "Check again" also re-probes the CLI transports (a stale
                // install/sign-in status is what the user is trying to fix).
                self.invalidate_transport_statuses();
                let models = self.providers().refresh_all_models().await;
                self.refresh_context_windows();
                // Attached clients that did not ask keep their cached copy
                // otherwise — push the fresh catalog to them too.
                self.emit_global(Event::ModelsUpdated {
                    models: models.clone(),
                });
                Some(Reply::Models { models })
            }
            Request::ListMcpServers => {
                let statuses = self.deps.mcp.statuses();
                let mut servers = Vec::new();
                for (name, status) in statuses {
                    let is_enabled = self.deps.mcp.is_enabled(&name);
                    let (status_str, err_str, tools, resources, prompts, prompt_names) =
                        match status {
                            pled_harness_mcp::ServerStatus::Stopped => {
                                let s = if is_enabled { "stopped" } else { "disabled" };
                                (s.to_string(), None, 0, 0, 0, Vec::new())
                            }
                            pled_harness_mcp::ServerStatus::Starting => {
                                let s = if is_enabled { "starting" } else { "disabled" };
                                (s.to_string(), None, 0, 0, 0, Vec::new())
                            }
                            pled_harness_mcp::ServerStatus::Ready {
                                tools,
                                resources,
                                prompts,
                            } => {
                                let prompt_names = self.deps.mcp.cached_prompt_names(&name);
                                (
                                    "ready".to_string(),
                                    None,
                                    tools as u32,
                                    resources as u32,
                                    prompts as u32,
                                    prompt_names,
                                )
                            }
                            pled_harness_mcp::ServerStatus::AuthRequired { message, .. } => {
                                let s = if is_enabled {
                                    "auth_required"
                                } else {
                                    "disabled"
                                };
                                (s.to_string(), Some(message), 0, 0, 0, Vec::new())
                            }
                            pled_harness_mcp::ServerStatus::Failed(err) => {
                                let s = if is_enabled { "failed" } else { "disabled" };
                                (s.to_string(), Some(err), 0, 0, 0, Vec::new())
                            }
                        };
                    let auth_required = self.deps.mcp.is_auth_required(&name);
                    let oauth_signed_in = self.deps.mcp.is_oauth_signed_in(&name);
                    servers.push(pled_harness_types::protocol::McpServerInfo {
                        name,
                        status: status_str,
                        error: err_str,
                        tools,
                        resources,
                        prompts,
                        prompt_names,
                        auth_required,
                        oauth_signed_in,
                    });
                }
                Some(Reply::McpServers { servers })
            }
            Request::RestartMcpServer { server } => {
                if let Ok(mut guard) = self.cached_mcp_tools.lock() {
                    *guard = None;
                }
                match self.deps.mcp.restart(server).await {
                    Ok(()) => Some(Reply::Ok),
                    Err(e) => Some(Reply::Error {
                        message: e.to_string(),
                    }),
                }
            }
            Request::SetMcpServerEnabled { server, enabled } => {
                match self.deps.mcp.set_enabled(server, *enabled).await {
                    Ok(()) => {
                        let fresh_mcp_tools =
                            pled_harness_tools::builtin::mcp::mcp_tools(self.deps.mcp.clone())
                                .await;
                        if let Ok(mut guard) = self.cached_mcp_tools.lock() {
                            *guard = Some(fresh_mcp_tools.clone());
                        }
                        let mut new_tools = self.deps.tools.clone();
                        for tool in &fresh_mcp_tools {
                            new_tools.register(tool.clone());
                        }
                        if let Ok(sessions) = self.sessions.read() {
                            for session in sessions.values() {
                                if let Ok(mut g) = session.tools.write() {
                                    *g = new_tools.clone();
                                }
                                if let Some(main) = session.main_agent()
                                    && let Ok(mut g) = main.tools.write()
                                {
                                    *g = pled_harness_tools::orchestrator_tools(
                                        &new_tools,
                                        session.fusion_active(),
                                    );
                                }
                            }
                        }
                        Some(Reply::Ok)
                    }
                    Err(e) => Some(Reply::Error {
                        message: e.to_string(),
                    }),
                }
            }
            Request::McpCli { session, op } => Some(self.mcp_cli_reply(session, op).await),
            Request::GetMcpPrompt { server, name, args } => {
                let val_args = serde_json::to_value(args).unwrap_or(serde_json::Value::Null);
                match self.deps.mcp.get_prompt(server, name, val_args).await {
                    Ok(text) => Some(Reply::McpPrompt { text }),
                    Err(e) => Some(Reply::Error {
                        message: e.to_string(),
                    }),
                }
            }
            Request::BrowseMarketplace { source, query } => {
                Some(self.browse_marketplace(source, query).await)
            }
            Request::InstallPlugin { source, name } => {
                Some(self.install_plugin(source, name).await)
            }
            Request::UninstallPlugin { name } => Some(self.uninstall_plugin(name).await),
            Request::ListPlugins => Some(Reply::Plugins {
                plugins: self.installed_plugins(),
            }),
            Request::ReloadPlugins => Some(self.reload_plugins().await),
            Request::GetUsageOverview {
                period,
                refresh_quotas,
            } => Some(match self.usage_overview(*period, *refresh_quotas).await {
                Ok(overview) => Reply::UsageOverview(Box::new(overview)),
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            }),
            Request::GenerateMedia {
                kind,
                prompt,
                model,
                size,
                aspect_ratio,
                duration_secs,
                count,
                reference_images,
                output_path,
            } => {
                let cwd = self.deps.paths.data_dir.join("media");
                let res = crate::media::generate(
                    self,
                    &cwd,
                    crate::media::MediaParams {
                        kind: *kind,
                        prompt: prompt.clone(),
                        model: model.clone(),
                        size: size.clone(),
                        aspect_ratio: aspect_ratio.clone(),
                        duration_secs: *duration_secs,
                        count: *count,
                        reference_images: reference_images.clone(),
                        output_path: output_path.clone(),
                    },
                )
                .await;
                Some(match res {
                    Ok(result) => Reply::MediaGenerated(Box::new(result)),
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                })
            }
            Request::ListMemories {
                query,
                scope,
                kind,
                limit,
                cwd,
            } => Some(
                self.list_memories(query.clone(), *scope, *kind, *limit, cwd.clone())
                    .await,
            ),
            Request::SaveMemory {
                id,
                scope,
                kind,
                title,
                text,
                tags,
                pinned,
                cwd,
            } => Some(
                self.save_memory(super::memory_handlers::SaveMemoryArgs {
                    id: id.clone(),
                    scope: *scope,
                    kind: *kind,
                    title: title.clone(),
                    text: text.clone(),
                    tags: tags.clone(),
                    pinned: *pinned,
                    cwd: cwd.clone(),
                })
                .await,
            ),
            Request::DeleteMemory { id, scope, cwd } => {
                Some(self.delete_memory(id.clone(), *scope, cwd.clone()).await)
            }
            Request::SetMemoryPinned {
                id,
                scope,
                pinned,
                cwd,
            } => Some(
                self.set_memory_pinned(id.clone(), *scope, *pinned, cwd.clone())
                    .await,
            ),
            Request::ListPermissionRules { cwd } => {
                Some(self.list_permission_rules(None, cwd.as_deref()).await)
            }
            Request::MutatePermissionRule {
                scope,
                kind,
                rule,
                remove,
                cwd,
            } => {
                if *scope == pled_harness_types::admin::PermissionRuleScopeWire::Session {
                    None
                } else {
                    Some(
                        self.mutate_permission_rule(
                            None,
                            *scope,
                            *kind,
                            rule.clone(),
                            *remove,
                            cwd.as_deref(),
                        )
                        .await,
                    )
                }
            }
            Request::McpAuth { server } => Some(self.handle_mcp_auth(server.clone()).await),
            Request::CancelMcpAuth { server } => {
                Some(self.handle_cancel_mcp_auth(server.clone()).await)
            }
            Request::McpLogout { server } => Some(self.handle_mcp_logout(server.clone()).await),
            Request::ListAuth => Some(self.handle_list_auth().await),
            Request::NetworkStatus | Request::NetworkRetest => self.handle_network(req),
            Request::UpdateStatus | Request::UpdateCheck | Request::UpdateInstall => {
                self.handle_update(req)
            }
            Request::DiskUsage | Request::DiskClearCache | Request::DiskDeleteOldLogs => {
                self.handle_disk(req).await
            }
            // A piece belongs to its connection's upload scope (`Core::handle_upload`): the
            // daemon routes it there before this point, and nothing else may start an upload.
            Request::UploadChunk { .. } => Some(Reply::Error {
                message: "an upload needs the connection it belongs to".to_owned(),
            }),
            Request::VoiceStart { .. }
            | Request::VoiceChunk { .. }
            | Request::VoiceFinish { .. }
            | Request::VoiceCancel { .. } => Some(Reply::Error {
                message: "voice requests need the connection they belong to".to_owned(),
            }),
            Request::RemoteStartLocalPairing => Some(Reply::Error {
                message: "remote_start_local_pairing is handled by the daemon".to_owned(),
            }),
            Request::TelemetryStatus
            | Request::TelemetrySetEnabled { .. }
            | Request::TelemetryNewId
            | Request::TelemetryDeleteData => self.handle_telemetry(req).await,
            Request::PreviewBugReport { .. }
            | Request::SubmitBugReport { .. }
            | Request::SubmitFeedback { .. } => self.handle_reports(req).await,
            Request::Login { provider } => Some(self.handle_login(provider.clone()).await),
            Request::CancelLogin { provider } => {
                Some(self.handle_cancel_login(provider.clone()).await)
            }
            Request::RefreshRateLimits { provider } => {
                self.refresh_rate_limits(provider);
                Some(Reply::Ok)
            }
            Request::ResetCredits { .. } | Request::RedeemResetCredit { .. } => {
                self.handle_reset_credits(req).await
            }
            Request::SetApiKey {
                provider,
                key,
                new_account,
                extra,
            } => Some(
                self.handle_set_api_key(provider.clone(), key.clone(), *new_account, extra.clone())
                    .await,
            ),
            Request::Logout { provider, label } => {
                Some(self.handle_logout(provider.clone(), label.clone()).await)
            }
            Request::SetAuthAccount { provider, label } => Some(
                self.handle_set_auth_account(provider.clone(), label.clone())
                    .await,
            ),
            Request::RunPluginCommand { name, args } => {
                match self.plugins().run_command(name, args.clone()).await {
                    Ok(outcome) => {
                        let proto_outcome = match outcome {
                            pled_harness_plugin::CommandOutcome::InsertText(text) => {
                                pled_harness_types::protocol::PluginCommandOutcome::InsertText {
                                    text,
                                }
                            }
                            pled_harness_plugin::CommandOutcome::SendPrompt(text) => {
                                pled_harness_types::protocol::PluginCommandOutcome::SendPrompt {
                                    text,
                                }
                            }
                            pled_harness_plugin::CommandOutcome::Nothing => {
                                pled_harness_types::protocol::PluginCommandOutcome::Nothing
                            }
                        };
                        Some(Reply::PluginCommand(proto_outcome))
                    }
                    Err(e) => Some(Reply::Error {
                        message: e.to_string(),
                    }),
                }
            }
            _ => None,
        }
    }
}

impl Core {
    /// Everything the `/plugins` Installed tab lists: plugins live in the
    /// runtime merged with what the marketplace installed, by name. A plugin
    /// that is both keeps one row.
    fn installed_plugins(&self) -> Vec<pled_harness_types::protocol::PluginInfo> {
        use pled_harness_types::protocol::PluginInfo;

        let mut out: Vec<PluginInfo> = self
            .plugins()
            .list()
            .into_iter()
            .map(|p| PluginInfo {
                loaded: p.error.is_none(),
                name: p.name,
                version: p.version,
                kind: p.kind.map(|k| k.to_string()).unwrap_or_default(),
                tools: p.tools.into_iter().map(|t| t.name).collect(),
                commands: p.commands.into_iter().map(|c| c.name).collect(),
                error: p.error,
                description: p.description.unwrap_or_default(),
                ..PluginInfo::default()
            })
            .collect();

        let mut installed = self.deps.marketplace.installed();
        installed.sort_by(|a, b| a.name.cmp(&b.name));
        for record in installed {
            let manifest = self.deps.marketplace.installed_manifest(&record.name);
            let mcp_servers = manifest
                .as_ref()
                .map(|m| {
                    m.mcp_server_decls()
                        .into_iter()
                        .map(|(name, _)| name)
                        .collect()
                })
                .unwrap_or_default();
            let unsupported = manifest
                .as_ref()
                .map(|m| {
                    pled_harness_plugin::marketplace::manifest::unsupported_components(m)
                        .into_iter()
                        .map(|c| c.as_str().to_string())
                        .collect()
                })
                .unwrap_or_default();
            let skill_dirs = self.deps.marketplace.skill_count(&record.name) as u32;

            // A plugin that is both installed and loaded merges into its row:
            // runtime data wins, the record adds where it came from.
            if let Some(p) = out.iter_mut().find(|p| p.name == record.name) {
                p.source = record.source;
                p.installed_at_ms = record.installed_at_ms;
                if p.version.is_empty() {
                    p.version = record.version;
                }
                if p.description.is_empty() {
                    p.description = manifest
                        .as_ref()
                        .map(|m| m.description.clone())
                        .unwrap_or_default();
                }
                p.author = manifest
                    .as_ref()
                    .map(|m| m.author.display())
                    .unwrap_or_default();
                p.mcp_servers = mcp_servers;
                p.skill_dirs = skill_dirs;
                p.unsupported = unsupported;
            } else {
                let manifest = manifest.as_ref();
                out.push(PluginInfo {
                    name: record.name,
                    version: if record.version.is_empty() {
                        manifest.map(|m| m.version.clone()).unwrap_or_default()
                    } else {
                        record.version
                    },
                    description: manifest.map(|m| m.description.clone()).unwrap_or_default(),
                    author: manifest.map(|m| m.author.display()).unwrap_or_default(),
                    source: record.source,
                    installed_at_ms: record.installed_at_ms,
                    mcp_servers,
                    skill_dirs,
                    unsupported,
                    ..PluginInfo::default()
                });
            }
        }
        out
    }

    /// Plugins a marketplace offers, with their installed state.
    async fn browse_marketplace(&self, source: &str, query: &str) -> Reply {
        let source = match pled_harness_plugin::marketplace::MarketplaceSource::parse(source) {
            Ok(s) => s,
            Err(e) => {
                return Reply::Error {
                    message: e.to_string(),
                };
            }
        };
        match self
            .deps
            .marketplace
            .list(&source, query, pled_harness_types::now_ms())
            .await
        {
            Ok(listings) => {
                // Whether the listing is stale is a property of the index, so it
                // is read once rather than per plugin.
                let stale = self
                    .deps
                    .marketplace
                    .index(&source, pled_harness_types::now_ms())
                    .await
                    .map(|i| i.stale)
                    .unwrap_or(false);
                Reply::MarketplacePlugins {
                    plugins: listings.iter().map(to_info).collect(),
                    stale,
                }
            }
            Err(e) => Reply::Error {
                message: e.to_string(),
            },
        }
    }

    async fn install_plugin(&self, source: &str, name: &str) -> Reply {
        let parsed = match pled_harness_plugin::marketplace::MarketplaceSource::parse(source) {
            Ok(s) => s,
            Err(e) => {
                return Reply::Error {
                    message: e.to_string(),
                };
            }
        };
        match self
            .deps
            .marketplace
            .install(&parsed, name, pled_harness_types::now_ms())
            .await
        {
            Ok(record) => {
                log::info!("installed plugin {} from {}", record.name, record.source);
                self.browse_marketplace(source, "").await
            }
            Err(e) => Reply::Error {
                message: e.to_string(),
            },
        }
    }

    async fn uninstall_plugin(&self, name: &str) -> Reply {
        // The reply refreshes the picker's Discover tab with the marketplace
        // the record came from, so read the source before it is gone.
        let source = self
            .deps
            .marketplace
            .installed()
            .into_iter()
            .find(|i| i.name == name)
            .map(|i| i.source);
        match self.deps.marketplace.uninstall(name) {
            Ok(()) => match source {
                Some(source) => self.browse_marketplace(&source, "").await,
                None => Reply::Ok,
            },
            Err(e) => Reply::Error {
                message: e.to_string(),
            },
        }
    }
    /// Hot-reload plugins from disk via [`arc_swap::ArcSwap`], preserving the old
    /// host if every previously loaded plugin fails to reload.
    async fn reload_plugins(&self) -> Reply {
        if !self.network.online() {
            return Reply::Plugins {
                plugins: self.installed_plugins(),
            };
        }
        let cfg = self.config();
        let ui_sink = std::sync::Arc::new(CoreUiSink {
            core: self.self_weak.get().cloned().unwrap_or_default(),
        });
        let new_host =
            std::sync::Arc::new(pled_harness_plugin::PluginHost::load(&cfg.plugins, ui_sink).await);
        let old_host = self.plugins();
        if !old_host.plugins.is_empty()
            && new_host.plugins.is_empty()
            && !new_host.errors.is_empty()
        {
            let detail = new_host
                .errors
                .iter()
                .map(|(name, err)| format!("{name}: {err}"))
                .collect::<Vec<_>>()
                .join("; ");
            return Reply::Error {
                message: format!("plugin reload failed (keeping previous plugins): {detail}"),
            };
        }

        self.plugins.store(std::sync::Arc::clone(&new_host));
        let old_tool_names: Vec<String> = old_host.tools().into_iter().map(|t| t.name).collect();
        let mut new_tools = self.deps.tools.clone();
        for name in &old_tool_names {
            new_tools = new_tools.without(name);
        }
        for tool in pled_harness_tools::builtin::plugin::plugin_tools(new_host) {
            new_tools.register(tool);
        }
        let cached_mcp = self
            .cached_mcp_tools
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_default();
        for tool in &cached_mcp {
            new_tools.register(tool.clone());
        }
        if let Ok(sessions) = self.sessions.read() {
            for session in sessions.values() {
                if let Ok(mut g) = session.tools.write() {
                    *g = new_tools.clone();
                }
                if let Some(main) = session.main_agent()
                    && let Ok(mut g) = main.tools.write()
                {
                    *g =
                        pled_harness_tools::orchestrator_tools(&new_tools, session.fusion_active());
                }
            }
        }
        Reply::Plugins {
            plugins: self.installed_plugins(),
        }
    }
}

struct CoreUiSink {
    core: std::sync::Weak<Core>,
}

impl pled_harness_plugin::UiSink for CoreUiSink {
    fn toast(&self, text: &str) {
        if let Some(core) = self.core.upgrade() {
            core.broadcast_event(Event::PluginToast {
                plugin: String::new(),
                text: text.to_string(),
            });
        }
    }

    fn status(&self, text: &str) {
        if let Some(core) = self.core.upgrade() {
            core.broadcast_event(Event::PluginStatus {
                plugin: String::new(),
                text: text.to_string(),
            });
        }
    }
}

fn to_info(
    listing: &pled_harness_plugin::marketplace::PluginListing,
) -> pled_harness_types::MarketplacePluginInfo {
    pled_harness_types::MarketplacePluginInfo {
        name: listing.entry.name.clone(),
        description: listing.entry.description.clone(),
        version: listing.entry.version.clone(),
        author: listing.entry.author.display(),
        category: listing.entry.category.clone(),
        marketplace: listing.marketplace.clone(),
        installed: listing.installed.is_some(),
        installed_version: listing.installed.as_ref().map(|i| i.version.clone()),
        update_available: listing.update_available(),
    }
}
