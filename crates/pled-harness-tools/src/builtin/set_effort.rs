//! `set_effort`: let the active model adjust its own reasoning effort mid-conversation
//! on cache-safe providers (`AutoEffortMode::SelfTool`).

use async_trait::async_trait;
use pled_harness_types::Effort;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::builtin::helpers::parse_input;
use crate::host::ToolCtx;
use crate::output::{ToolError, ToolOutput};
use crate::{DefinitionCache, Tool, ToolKind};

pub const NAME: &str = "set_effort";

/// Model-facing description; see `prompts/set_effort.md` for the convention.
const DESCRIPTION: &str = include_str!("../prompts/set_effort.md");

#[derive(Default)]
pub struct SetEffortTool {
    def: DefinitionCache,
}

#[derive(Deserialize)]
struct SetEffortInput {
    effort: String,
    #[serde(default)]
    reason: Option<String>,
}

#[async_trait]
impl Tool for SetEffortTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        DESCRIPTION.trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "effort": {
                    "type": "string",
                    "enum": ["low", "medium", "high", "xhigh", "max"],
                    "description": "Target reasoning effort level."
                },
                "reason": {
                    "type": "string",
                    "description": "Brief rationale for the effort change."
                }
            },
            "required": ["effort"]
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Control
    }

    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.def)
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let parsed: SetEffortInput = parse_input(input)?;
        let effort = Effort::parse(&parsed.effort).ok_or_else(|| {
            ToolError::invalid(format!(
                "invalid effort '{}'; expected low, medium, high, xhigh, or max",
                parsed.effort
            ))
        })?;
        let reason = parsed
            .reason
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let reply = ctx.host.set_effort(effort, reason).await?;
        Ok(ToolOutput::text(reply))
    }
}

#[cfg(test)]
#[path = "set_effort_tests.rs"]
mod set_effort_tests;
