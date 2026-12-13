//! What is counted in one period: models, tools, bash and error kinds, as counts only.
//!
//! The lists are the wire types themselves (a lookup over at most [`MAX_LIST`] entries
//! is cheaper than a second representation). A key that arrives when a list is full is
//! dropped: the ceiling is the report's own cap, and a user with more distinct models
//! or tools than that is not who this is for.

use std::collections::BTreeSet;

use pled_harness_telemetry_wire::{Counts, ErrorCount, MAX_LIST, MAX_STR, ModelUse, ToolUse};
use pled_harness_types::ClientFrontend;
use serde::{Deserialize, Deserializer, Serialize, de::IntoDeserializer};

/// What a tool name stands for in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolClass {
    /// One of Pled Harness's own tools: reported under its name.
    Builtin,
    /// A tool of an MCP server: reported as `mcp`.
    Mcp,
    /// A tool a plugin declares: reported as `plugin`.
    Plugin,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counters {
    #[serde(deserialize_with = "deserialize_frontends")]
    pub frontends: BTreeSet<ClientFrontend>,
    pub models: Vec<ModelUse>,
    pub tools: Vec<ToolUse>,
    pub bash: Counts,
    pub errors: Vec<ErrorCount>,
}

/// Drop the retired frontend from stored periods without losing their other counters.
fn deserialize_frontends<'de, D>(deserializer: D) -> Result<BTreeSet<ClientFrontend>, D::Error>
where
    D: Deserializer<'de>,
{
    Vec::<String>::deserialize(deserializer)?
        .into_iter()
        .filter(|name| name != "tui")
        .map(|name| ClientFrontend::deserialize(name.into_deserializer()))
        .collect()
}

/// `s` cut to [`MAX_STR`] bytes on a char boundary.
pub fn cap_str(s: &str) -> String {
    if s.len() <= MAX_STR {
        return s.to_string();
    }
    let end = (0..=MAX_STR)
        .rev()
        .find(|&i| s.is_char_boundary(i))
        .unwrap_or(0);
    s[..end].to_string()
}

fn bump(n: &mut u32) {
    *n = n.saturating_add(1);
}

impl Counters {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Older periods knew only the provider id, not whether its endpoint was overridden.
    pub(crate) fn anonymize_legacy_models(&mut self) {
        if self.models.is_empty() {
            return;
        }
        let mut custom = ModelUse {
            provider: "custom".into(),
            model: "custom".into(),
            ..Default::default()
        };
        for model in self.models.drain(..) {
            custom.turns = custom.turns.saturating_add(model.turns);
            custom.failed_turns = custom.failed_turns.saturating_add(model.failed_turns);
        }
        self.models.push(custom);
    }

    /// Keep names only for a verified built-in route, including its endpoint.
    pub fn turn(&mut self, provider: &str, model: &str, builtin: bool, failed: bool) {
        let (provider, model) = if builtin {
            (cap_str(provider), cap_str(model))
        } else {
            ("custom".to_string(), "custom".to_string())
        };
        let at = self
            .models
            .iter()
            .position(|m| m.provider == provider && m.model == model);
        let entry = match at {
            Some(i) => &mut self.models[i],
            None if self.models.len() < MAX_LIST => {
                self.models.push(ModelUse {
                    provider,
                    model,
                    ..ModelUse::default()
                });
                let last = self.models.len() - 1;
                &mut self.models[last]
            }
            None => return,
        };
        bump(&mut entry.turns);
        if failed {
            bump(&mut entry.failed_turns);
        }
    }

    /// One finished call of `name`; MCP and plugin tools collapse into `mcp` / `plugin`.
    pub fn tool(&mut self, name: &str, class: ToolClass, failed: bool) {
        let name = match class {
            ToolClass::Builtin => cap_str(name),
            ToolClass::Mcp => "mcp".to_string(),
            ToolClass::Plugin => "plugin".to_string(),
        };
        let at = self.tools.iter().position(|t| t.tool == name);
        let entry = match at {
            Some(i) => &mut self.tools[i],
            None if self.tools.len() < MAX_LIST => {
                self.tools.push(ToolUse {
                    tool: name,
                    ..ToolUse::default()
                });
                let last = self.tools.len() - 1;
                &mut self.tools[last]
            }
            None => return,
        };
        bump(&mut entry.calls);
        if failed {
            bump(&mut entry.failed);
        }
    }

    pub fn bash(&mut self, failed: bool) {
        bump(&mut self.bash.runs);
        if failed {
            bump(&mut self.bash.failed);
        }
    }

    /// One error of a stable kind (`provider_rate_limited`); never its message.
    pub fn error(&mut self, kind: &str) {
        let kind = cap_str(kind);
        let at = self.errors.iter().position(|e| e.kind == kind);
        let entry = match at {
            Some(i) => &mut self.errors[i],
            None if self.errors.len() < MAX_LIST => {
                self.errors.push(ErrorCount { kind, count: 0 });
                let last = self.errors.len() - 1;
                &mut self.errors[last]
            }
            None => return,
        };
        bump(&mut entry.count);
    }

    /// Adds `other`'s counts to these (a report that failed to send, counted again).
    pub fn merge(&mut self, other: Counters) {
        self.frontends.extend(other.frontends);
        for m in other.models {
            let at = self
                .models
                .iter()
                .position(|x| x.provider == m.provider && x.model == m.model);
            match at {
                Some(i) => {
                    self.models[i].turns = self.models[i].turns.saturating_add(m.turns);
                    self.models[i].failed_turns =
                        self.models[i].failed_turns.saturating_add(m.failed_turns);
                }
                None if self.models.len() < MAX_LIST => self.models.push(m),
                None => {}
            }
        }
        for t in other.tools {
            match self.tools.iter().position(|x| x.tool == t.tool) {
                Some(i) => {
                    self.tools[i].calls = self.tools[i].calls.saturating_add(t.calls);
                    self.tools[i].failed = self.tools[i].failed.saturating_add(t.failed);
                }
                None if self.tools.len() < MAX_LIST => self.tools.push(t),
                None => {}
            }
        }
        self.bash.runs = self.bash.runs.saturating_add(other.bash.runs);
        self.bash.failed = self.bash.failed.saturating_add(other.bash.failed);
        for e in other.errors {
            match self.errors.iter().position(|x| x.kind == e.kind) {
                Some(i) => self.errors[i].count = self.errors[i].count.saturating_add(e.count),
                None if self.errors.len() < MAX_LIST => self.errors.push(e),
                None => {}
            }
        }
    }
}
