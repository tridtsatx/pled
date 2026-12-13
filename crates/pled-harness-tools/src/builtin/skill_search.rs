use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_skills::{SEARCH_MAX_LIMIT, SkillRegistry};
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::parse_input;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "skill_search";

const DESCRIPTION: &str = "Find skills by task when no listed skill fits. Returns the best matches \
    with their descriptions and why they matched.";

/// Hits returned when the call names no limit.
const DEFAULT_LIMIT: usize = 5;
/// Characters of one hit's description.
const DESCRIPTION_MAX_CHARS: usize = 160;
/// Characters of the query echoed back.
const QUERY_ECHO_CHARS: usize = 80;

pub struct SkillSearchTool {
    registry: Arc<SkillRegistry>,
    definition: DefinitionCache,
}

impl SkillSearchTool {
    pub fn new(registry: Arc<SkillRegistry>) -> Self {
        Self {
            registry,
            definition: DefinitionCache::new(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SearchInput {
    query: String,
    limit: Option<usize>,
}

#[async_trait]
impl Tool for SkillSearchTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION
    }

    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "query": {
                    "type": "string",
                    "description": "What you need a skill for, in a few words."
                },
                "limit": {
                    "type": "integer",
                    "description": format!("Most matches to return (default {DEFAULT_LIMIT}, at most {SEARCH_MAX_LIMIT}).")
                }
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<SearchInput>(input)?;
        let query = args.query.trim();
        if query.is_empty() {
            return Err(ToolError::invalid("query cannot be empty"));
        }
        let registry = ctx.host.skills().unwrap_or_else(|| self.registry.clone());
        let hits = registry.search(query, args.limit.unwrap_or(DEFAULT_LIMIT));
        let shown: String = query.chars().take(QUERY_ECHO_CHARS).collect();
        let text = if registry.skills().is_empty() {
            "No skills are available in this session.".to_owned()
        } else if hits.is_empty() {
            format!(
                "No skill matches \"{shown}\" ({} skills searched). Try other words.",
                registry.skills().len()
            )
        } else {
            let mut out = format!("{} skills match \"{shown}\":\n", hits.len());
            for hit in &hits {
                let flat = hit.description.replace(['\r', '\n'], " ");
                let desc: String = flat.trim().chars().take(DESCRIPTION_MAX_CHARS).collect();
                out.push_str(&format!("- {}: {desc} [{}]\n", hit.name, hit.why));
            }
            out
        };
        Ok(ToolOutput::text(text.clone())
            .with_title(format!("Skill search {shown}"))
            .with_preview(text))
    }
}

#[cfg(test)]
#[path = "skill_search_tests.rs"]
mod skill_search_tests;
