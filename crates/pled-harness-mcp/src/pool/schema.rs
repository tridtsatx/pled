//! Discover tools, resources and prompts, and cache their schemas in memory and on disk.

use pled_harness_types::McpServerConfig;

use super::McpPool;
use crate::cache::{ServerSchemaCache, load_disk_cache, save_disk_cache};
use crate::{McpError, McpPrompt, McpResource, McpToolInfo};

#[cfg(test)]
#[path = "schema_tests.rs"]
mod schema_tests;

impl McpPool {
    pub(super) fn save_cache(
        &self,
        server: &str,
        cfg: &McpServerConfig,
        tools: &[McpToolInfo],
        resources: &[McpResource],
        prompts: &[McpPrompt],
    ) {
        {
            let mut mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
            mem.insert(
                server.to_string(),
                ServerSchemaCache {
                    tools: tools.to_vec(),
                    resources: resources.to_vec(),
                    prompts: prompts.to_vec(),
                },
            );
            self.invalidate_cli_index();
        }

        if let Some(cache_dir) = &self.cache_dir {
            let hash = schema_hash(cfg, tools, resources, prompts);
            {
                let mut hashes = self.disk_hashes.lock().unwrap_or_else(|p| p.into_inner());
                if hashes.get(server) == Some(&hash) {
                    return;
                }
                hashes.insert(server.to_string(), hash);
            }
            save_disk_cache(cache_dir, server, cfg, tools, resources, prompts);
        }
    }

    /// Prompt names from the in-memory schema cache; no RPC. Empty when unknown.
    pub fn cached_prompt_names(&self, server: &str) -> Vec<String> {
        let mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
        mem.get(server)
            .map(|s| s.prompts.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default()
    }

    pub(super) fn get_cached_schema(
        &self,
        server: &str,
        cfg: &McpServerConfig,
    ) -> Option<ServerSchemaCache> {
        let mut mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cache) = mem.get(server) {
            log::debug!("MCP schema cache memory hit for '{server}'");
            return Some(cache.clone());
        }
        if let Some(cache_dir) = &self.cache_dir {
            let disk_result = load_disk_cache(cache_dir, server, cfg, &mut mem);
            if disk_result.is_some() {
                self.invalidate_cli_index();
                log::debug!("MCP schema cache disk hit for '{server}'");
            } else {
                log::debug!("MCP schema cache miss for '{server}'");
            }
            disk_result
        } else {
            log::debug!("MCP schema cache miss for '{server}' (no cache dir)");
            None
        }
    }

    pub async fn list_all_tools(&self) -> Vec<(String, McpToolInfo)> {
        self.reap_idle().await;
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let cached = self.get_cached_schema(&server, &cfg);
            let tools = if cfg.lazy {
                if let Some(schema) = cached {
                    self.update_status_ready(&server);
                    schema.tools
                } else {
                    self.list_tools(&server).await.unwrap_or_default()
                }
            } else {
                self.list_tools(&server).await.unwrap_or_default()
            };
            for tool in tools {
                all.push((server.clone(), tool));
            }
        }
        all.sort_by(|a, b| {
            (a.0.as_str(), a.1.name.as_str()).cmp(&(b.0.as_str(), b.1.name.as_str()))
        });
        all
    }

    pub async fn list_tools(&self, server: &str) -> Result<Vec<McpToolInfo>, McpError> {
        let cfg = self.server_config(server)?;
        let (client, guard) = self.acquire_client(server).await?;
        let tools_res = client.list_tools().await;
        drop(guard);
        if let Err(ref err @ McpError::AuthRequired { .. }) = tools_res {
            self.record_auth_required(server, err);
        }
        let tools = tools_res?;
        let (resources, prompts) = {
            let mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(server)
                .map(|s| (s.resources.clone(), s.prompts.clone()))
                .unwrap_or_default()
        };
        self.save_cache(server, &cfg, &tools, &resources, &prompts);
        self.update_status_ready(server);
        Ok(tools)
    }

    /// [`Self::list_all_tools`] answered purely from the schema cache: a hit
    /// serves the cached schema — for an enabled lazy server it also marks the
    /// status `Ready`, exactly like the live variant's lazy branch — and a
    /// miss contributes nothing. Nothing here spawns a server or reaps idle
    /// clients, so the attach path can call it synchronously without paying
    /// for MCP startup.
    pub fn list_all_tools_cached(&self) -> Vec<(String, McpToolInfo)> {
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let Some(schema) = self.get_cached_schema(&server, &cfg) else {
                continue;
            };
            if cfg.lazy {
                self.update_status_ready(&server);
            }
            for tool in schema.tools {
                all.push((server.clone(), tool));
            }
        }
        all.sort_by(|a, b| {
            (a.0.as_str(), a.1.name.as_str()).cmp(&(b.0.as_str(), b.1.name.as_str()))
        });
        all
    }

    pub async fn list_all_resources(&self) -> Vec<(String, McpResource)> {
        self.reap_idle().await;
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let cached = self.get_cached_schema(&server, &cfg);
            let items = if cfg.lazy {
                if let Some(s) = cached {
                    s.resources
                } else {
                    self.list_resources(&server).await.unwrap_or_default()
                }
            } else {
                self.list_resources(&server).await.unwrap_or_default()
            };
            for item in items {
                all.push((server.clone(), item));
            }
        }
        all.sort_by(|a, b| (a.0.as_str(), a.1.uri.as_str()).cmp(&(b.0.as_str(), b.1.uri.as_str())));
        all
    }

    pub async fn list_resources(&self, server: &str) -> Result<Vec<McpResource>, McpError> {
        let cfg = self.server_config(server)?;
        let (client, guard) = self.acquire_client(server).await?;
        let res_result = client.list_resources().await;
        drop(guard);
        if let Err(ref err @ McpError::AuthRequired { .. }) = res_result {
            self.record_auth_required(server, err);
        }
        let resources = res_result?;
        let (tools, prompts) = {
            let mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(server)
                .map(|s| (s.tools.clone(), s.prompts.clone()))
                .unwrap_or_default()
        };
        self.save_cache(server, &cfg, &tools, &resources, &prompts);
        self.update_status_ready(server);
        Ok(resources)
    }

    /// [`Self::list_all_resources`] answered purely from the schema cache —
    /// a hit serves the cached resources, a miss contributes nothing, and no
    /// server is spawned or reaped. Matches the live variant's lazy branch,
    /// which likewise leaves the status untouched.
    pub fn list_all_resources_cached(&self) -> Vec<(String, McpResource)> {
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let Some(schema) = self.get_cached_schema(&server, &cfg) else {
                continue;
            };
            for item in schema.resources {
                all.push((server.clone(), item));
            }
        }
        all.sort_by(|a, b| (a.0.as_str(), a.1.uri.as_str()).cmp(&(b.0.as_str(), b.1.uri.as_str())));
        all
    }

    pub async fn list_all_prompts(&self) -> Vec<(String, McpPrompt)> {
        self.reap_idle().await;
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let cached = self.get_cached_schema(&server, &cfg);
            let items = if cfg.lazy {
                if let Some(s) = cached {
                    s.prompts
                } else {
                    self.list_prompts(&server).await.unwrap_or_default()
                }
            } else {
                self.list_prompts(&server).await.unwrap_or_default()
            };
            for item in items {
                all.push((server.clone(), item));
            }
        }
        all.sort_by(|a, b| {
            (a.0.as_str(), a.1.name.as_str()).cmp(&(b.0.as_str(), b.1.name.as_str()))
        });
        all
    }

    pub async fn list_prompts(&self, server: &str) -> Result<Vec<McpPrompt>, McpError> {
        let cfg = self.server_config(server)?;
        let (client, guard) = self.acquire_client(server).await?;
        let prompts_res = client.list_prompts().await;
        drop(guard);
        if let Err(ref err @ McpError::AuthRequired { .. }) = prompts_res {
            self.record_auth_required(server, err);
        }
        let prompts = prompts_res?;
        let (tools, resources) = {
            let mem = self.schema_cache.lock().unwrap_or_else(|p| p.into_inner());
            mem.get(server)
                .map(|s| (s.tools.clone(), s.resources.clone()))
                .unwrap_or_default()
        };
        self.save_cache(server, &cfg, &tools, &resources, &prompts);
        self.update_status_ready(server);
        Ok(prompts)
    }

    /// [`Self::list_all_prompts`] answered purely from the schema cache —
    /// a hit serves the cached prompts, a miss contributes nothing, and no
    /// server is spawned or reaped. Matches the live variant's lazy branch,
    /// which likewise leaves the status untouched.
    pub fn list_all_prompts_cached(&self) -> Vec<(String, McpPrompt)> {
        let mut all = Vec::new();
        for (server, cfg) in self.all_server_configs() {
            if !cfg.enabled {
                continue;
            }
            let Some(schema) = self.get_cached_schema(&server, &cfg) else {
                continue;
            };
            for item in schema.prompts {
                all.push((server.clone(), item));
            }
        }
        all.sort_by(|a, b| {
            (a.0.as_str(), a.1.name.as_str()).cmp(&(b.0.as_str(), b.1.name.as_str()))
        });
        all
    }
}

/// Content hash of a server's schema plus its launch fingerprint (disk-write dedup).
fn schema_hash(
    cfg: &McpServerConfig,
    tools: &[McpToolInfo],
    resources: &[McpResource],
    prompts: &[McpPrompt],
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    crate::cache::fingerprint(cfg).hash(&mut hasher);
    for json in [
        serde_json::to_string(tools),
        serde_json::to_string(resources),
        serde_json::to_string(prompts),
    ] {
        json.unwrap_or_default().hash(&mut hasher);
    }
    hasher.finish()
}
