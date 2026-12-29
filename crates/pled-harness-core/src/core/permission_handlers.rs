//! GUI handlers for listing, mutating, and hot-reloading permission rules and grants.

use std::path::Path;
use std::sync::Arc;

use pled_harness_types::Reply;
use pled_harness_types::admin::{
    PermissionRuleKindWire, PermissionRuleScopeWire, PermissionRuleWire,
};

use super::Core;
use crate::permissions::{grants::Grants, rules};
use crate::session::Session;

impl Core {
    /// List global `[permissions]` rules, project grants (when a cwd is known), and
    /// active-session `AllowSession` grants (when attached to a session).
    pub(crate) async fn list_permission_rules(
        &self,
        session: Option<&Session>,
        cwd: Option<&Path>,
    ) -> Reply {
        let mut out: Vec<PermissionRuleWire> = Vec::new();
        let cfg = self.config();
        for rule in &cfg.permissions.allow {
            out.push(PermissionRuleWire {
                scope: PermissionRuleScopeWire::Global,
                kind: PermissionRuleKindWire::Allow,
                rule: rule.clone(),
            });
        }
        for rule in &cfg.permissions.deny {
            out.push(PermissionRuleWire {
                scope: PermissionRuleScopeWire::Global,
                kind: PermissionRuleKindWire::Deny,
                rule: rule.clone(),
            });
        }

        let effective_cwd = cwd
            .map(Path::to_path_buf)
            .or_else(|| session.map(|s| s.meta().cwd));
        if let Some(dir) = effective_cwd.as_deref() {
            let grants = self.project_grants(dir);
            match grants.list_raw().await {
                Ok(list) => {
                    for rule in list {
                        out.push(PermissionRuleWire {
                            scope: PermissionRuleScopeWire::Project,
                            kind: PermissionRuleKindWire::Allow,
                            rule,
                        });
                    }
                }
                Err(e) => {
                    log::warn!("failed to list project permission grants: {e}");
                }
            }
        }

        if let Some(s) = session {
            for rule in s.permissions.session_grants() {
                out.push(PermissionRuleWire {
                    scope: PermissionRuleScopeWire::Session,
                    kind: PermissionRuleKindWire::Allow,
                    rule,
                });
            }
        }

        Reply::PermissionRules { rules: out }
    }

    /// Add or remove a global, project, or session permission rule, persisting
    /// global/project edits and hot-reloading live sessions immediately.
    pub(crate) async fn mutate_permission_rule(
        &self,
        session: Option<&Session>,
        scope: PermissionRuleScopeWire,
        kind: PermissionRuleKindWire,
        rule: String,
        remove: bool,
        cwd: Option<&Path>,
    ) -> Reply {
        let trimmed = rule.trim().to_string();
        if trimmed.is_empty() {
            return err("permission rule cannot be empty");
        }

        let res = match (scope, kind) {
            (PermissionRuleScopeWire::Global, kind) => {
                self.mutate_global_permission_rule(kind, trimmed, remove)
            }
            (PermissionRuleScopeWire::Project, PermissionRuleKindWire::Deny) => {
                Err("project-scoped deny rules are not supported; use global scope".to_string())
            }
            (PermissionRuleScopeWire::Project, PermissionRuleKindWire::Allow) => {
                let effective_cwd = cwd
                    .map(Path::to_path_buf)
                    .or_else(|| session.map(|s| s.meta().cwd));
                let Some(dir) = effective_cwd else {
                    return err("project cwd is required for project-scoped permission rules");
                };
                if !remove && let Err(e) = rules::Rule::parse(&trimmed) {
                    return err(format!("invalid permission rule: {e}"));
                }
                let grants = self.project_grants(&dir);
                if remove {
                    grants
                        .remove(&trimmed)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                } else {
                    grants.add(trimmed).await.map_err(|e| e.to_string())
                }
            }
            (PermissionRuleScopeWire::Session, PermissionRuleKindWire::Deny) => {
                Err("session-scoped deny rules are not supported; use global scope".to_string())
            }
            (PermissionRuleScopeWire::Session, PermissionRuleKindWire::Allow) => {
                let Some(s) = session else {
                    return err("attach to a session to modify session permission grants");
                };
                if remove {
                    s.permissions.remove_session_grant(&trimmed);
                } else {
                    s.permissions.allow_for_session(trimmed);
                }
                Ok(())
            }
        };

        if let Err(message) = res {
            return err(message);
        }
        self.list_permission_rules(session, cwd).await
    }

    fn mutate_global_permission_rule(
        &self,
        kind: PermissionRuleKindWire,
        rule: String,
        remove: bool,
    ) -> Result<(), String> {
        if !remove {
            rules::Rule::parse(&rule).map_err(|e| format!("invalid permission rule: {e}"))?;
        }
        let mut next_permissions = pled_harness_config::load(&self.deps.paths)
            .map(|c| c.permissions)
            .unwrap_or_else(|_| self.config().permissions.clone());

        let (key, list) = match kind {
            PermissionRuleKindWire::Allow => ("permissions.allow", &mut next_permissions.allow),
            PermissionRuleKindWire::Deny => ("permissions.deny", &mut next_permissions.deny),
        };

        if remove {
            list.retain(|existing| existing.trim() != rule);
        } else if !list.iter().any(|existing| existing.trim() == rule) {
            if list.len() >= rules::MAX_RULES {
                return Err(format!("{key} already has {} rules", rules::MAX_RULES));
            }
            list.push(rule);
        }

        let toml_array = pled_harness_config::toml::Value::Array(
            list.iter()
                .cloned()
                .map(pled_harness_config::toml::Value::String)
                .collect(),
        );
        pled_harness_config::update_config_value(&self.deps.paths, key, toml_array)
            .map_err(|e| format!("failed to write config: {e}"))?;

        if let Ok(mut cfg_guard) = self.config.write() {
            let mut updated = (**cfg_guard).clone();
            updated.permissions = next_permissions.clone();
            *cfg_guard = Arc::new(updated);
        }
        if let Ok(sessions) = self.sessions.read() {
            for session in sessions.values() {
                session.permissions.reload_rules(&next_permissions);
            }
        }
        Ok(())
    }

    fn project_grants(&self, cwd: &Path) -> Grants {
        let project = rules::Project::new(cwd);
        Grants::new(
            Grants::default_file(&self.deps.paths.config_file),
            &project.real,
        )
    }
}

fn err(message: impl ToString) -> Reply {
    Reply::Error {
        message: message.to_string(),
    }
}
