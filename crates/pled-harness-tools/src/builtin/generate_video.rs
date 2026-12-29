//! `generate_video`: generate videos via `ToolHost::generate_media`.

use async_trait::async_trait;
use pled_harness_types::MediaKind;
use serde::Deserialize;
use serde_json::{Value, json};

use super::generate_image::{format_media_result, media_preview};
use super::helpers::parse_input;
use crate::host::ToolMediaRequest;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "generate_video";

#[derive(Deserialize, Default)]
#[serde(default)]
struct GenerateVideoInput {
    prompt: String,
    model: Option<String>,
    size: Option<String>,
    aspect_ratio: Option<String>,
    duration_secs: Option<u32>,
    reference_images: Vec<String>,
    output_path: Option<String>,
}

#[derive(Default)]
pub struct GenerateVideoTool {
    definition: DefinitionCache,
}

#[async_trait]
impl Tool for GenerateVideoTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/generate_video.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["prompt"],
            "properties": {
                "prompt": {"type": "string", "description": "Text prompt describing the video."},
                "model": {"type": "string", "description": "Optional provider/model route override."},
                "size": {"type": "string", "description": "Optional video dimensions (e.g. 1280x720)."},
                "aspect_ratio": {"type": "string", "description": "Optional aspect ratio (e.g. 16:9)."},
                "duration_secs": {"type": "integer", "minimum": 1, "description": "Optional video duration in seconds."},
                "reference_images": {"type": "array", "items": {"type": "string"}, "description": "Optional reference image paths or URLs."},
                "output_path": {"type": "string", "description": "Optional destination path or directory."}
            }
        })
    }

    fn definition_cache(&self) -> Option<&DefinitionCache> {
        Some(&self.definition)
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Network
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<GenerateVideoInput>(input)?;
        let prompt = args.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(ToolError::invalid("prompt is required"));
        }
        if args.duration_secs == Some(0) {
            return Err(ToolError::invalid("duration_secs must be at least 1"));
        }
        let res = ctx
            .host
            .generate_media(ToolMediaRequest {
                kind: MediaKind::Video,
                prompt,
                model: args.model,
                size: args.size,
                aspect_ratio: args.aspect_ratio,
                duration_secs: args.duration_secs,
                count: None,
                reference_images: args.reference_images,
                output_path: args.output_path,
            })
            .await
            .map_err(ToolError::failed)?;
        let text = format_media_result(&res);
        Ok(ToolOutput::text(text)
            .with_title("generate_video")
            .with_preview(media_preview(&res)))
    }
}
