//! `delegate`: the Fusion lead's channel to its one persistent sidekick.
//! Registered only while a session runs in Fusion mode; the core decides whether
//! the call starts the sidekick, continues it or answers its question.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::parse_input;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "delegate";

/// Model-facing description; see `prompts/delegate.md`.
const DESCRIPTION: &str = include_str!("../prompts/delegate.md");

#[derive(Default)]
pub struct DelegateTool {
    definition: DefinitionCache,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DelegateInput {
    task: String,
}

#[async_trait]
impl Tool for DelegateTool {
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
            "required": ["task"],
            "properties": {
                "task": {"type": "string", "description": "The subtask, or your answer to its question. Max 4000 chars."}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Control
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<DelegateInput>(input)?;
        let content = ctx.host.delegate(args.task).await?;
        Ok(ToolOutput::text(content)
            .with_title("Delegate to sidekick")
            .with_preview("delegated"))
    }
}

#[cfg(test)]
#[path = "delegate_tests.rs"]
mod delegate_tests;
