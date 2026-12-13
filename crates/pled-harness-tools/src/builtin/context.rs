//! `context`: the model's hints to the harness's context economy (spec
//! `2026-12-11-context-economy-design.md` §3). The host decides what to do with them.

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::parse_input;
use crate::host::ContextHint;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "context";

/// Model-facing description; see `prompts/context.md`.
const DESCRIPTION: &str = include_str!("../prompts/context.md");

/// Handles one `mark` may name; a longer list is a sign of marking one by one.
const MAX_HANDLES: usize = 64;

#[derive(Default)]
pub struct ContextTool {
    definition: DefinitionCache,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ContextInput {
    action: String,
    handles: Vec<String>,
    calls: Option<u32>,
}

fn hint(args: ContextInput) -> Result<ContextHint, ToolError> {
    match args.action.as_str() {
        "mark" => {
            if args.handles.is_empty() {
                return Err(ToolError::invalid(
                    "mark needs handles, e.g. [\"c12\", \"c20-c24\"]",
                ));
            }
            if args.handles.len() > MAX_HANDLES {
                return Err(ToolError::invalid(format!(
                    "at most {MAX_HANDLES} handles per mark; use ranges (c20-c40)"
                )));
            }
            Ok(ContextHint::Mark(args.handles))
        }
        "remaining" => args
            .calls
            .map(ContextHint::Remaining)
            .ok_or_else(|| ToolError::invalid("remaining needs calls")),
        "compact" => Ok(ContextHint::Compact),
        "boundary" => Ok(ContextHint::Boundary),
        other => Err(ToolError::invalid(format!("unknown action: {other}"))),
    }
}

#[async_trait]
impl Tool for ContextTool {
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
            "required": ["action"],
            "properties": {
                "action": {"type": "string", "enum": ["mark", "remaining", "boundary", "compact"]},
                "handles": {"type": "array", "items": {"type": "string"}},
                "calls": {"type": "integer", "minimum": 0}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Control
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let hint = hint(parse_input::<ContextInput>(input)?)?;
        let reply = ctx.host.context_hint(hint)?;
        Ok(ToolOutput::text(reply.clone())
            .with_title("Context")
            .with_preview(reply))
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod context_tests;
