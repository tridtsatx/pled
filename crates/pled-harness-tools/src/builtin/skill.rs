use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_skills::{LoadLimits, SkillRegistry};
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::{parse_input, preview_body};
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "skill";

/// Model-facing description; see `prompts/skill.md` for the convention.
const DESCRIPTION: &str = include_str!("../prompts/skill.md");

pub struct SkillTool {
    registry: Arc<SkillRegistry>,
    limits: LoadLimits,
    definition: DefinitionCache,
}

/// Bodies up to this size load whole unless the daemon says otherwise.
pub const DEFAULT_INLINE_BYTES: usize = 4096;

impl SkillTool {
    pub fn new(registry: Arc<SkillRegistry>, max_body_bytes: usize) -> Self {
        Self {
            registry,
            limits: LoadLimits {
                max_bytes: max_body_bytes,
                inline_bytes: DEFAULT_INLINE_BYTES.min(max_body_bytes),
            },
            definition: DefinitionCache::new(),
        }
    }

    /// Bodies up to `inline_bytes` load whole; larger ones load as an outline.
    pub fn with_inline_bytes(mut self, inline_bytes: usize) -> Self {
        self.limits.inline_bytes = inline_bytes;
        self
    }
}

impl Default for SkillTool {
    fn default() -> Self {
        Self::new(Arc::new(SkillRegistry::default()), 16384)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SkillInput {
    name: String,
    section: Option<String>,
}

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION.trim()
    }
    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["name"],
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The name of the skill to load."
                },
                "section": {
                    "type": "string",
                    "description": "A heading from the skill's outline: load only that section."
                }
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<SkillInput>(input)?;
        let name = args.name.trim();
        if name.is_empty() {
            return Err(ToolError::invalid("name cannot be empty"));
        }

        // The session's view (project skills over global ones) when the host
        // has one; the daemon-wide registry otherwise.
        let registry = ctx.host.skills().unwrap_or_else(|| self.registry.clone());
        let body = registry
            .open(name, args.section.as_deref(), self.limits)
            .map_err(|e| ToolError::failed(e.to_string()))?;
        registry.record_use(name);

        let content = body;
        let title = match args
            .section
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(section) => format!("Skill {name} / {section}"),
            None => format!("Skill {name}"),
        };
        let preview = preview_body(&content);

        Ok(ToolOutput::text(content)
            .with_title(title)
            .with_preview(preview))
    }
}

#[cfg(test)]
#[path = "skill_tests.rs"]
mod skill_tests;
