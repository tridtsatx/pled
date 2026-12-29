//! `generate_image`: generate images via `ToolHost::generate_media`.

use std::fmt::Write as _;

use async_trait::async_trait;
use pled_harness_types::{MediaGenResult, MediaKind};
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::parse_input;
use crate::host::ToolMediaRequest;
use crate::{DefinitionCache, Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "generate_image";

#[derive(Deserialize, Default)]
#[serde(default)]
struct GenerateImageInput {
    prompt: String,
    model: Option<String>,
    size: Option<String>,
    aspect_ratio: Option<String>,
    count: Option<u32>,
    reference_images: Vec<String>,
    output_path: Option<String>,
}

/// Formats a [`MediaGenResult`] concisely for both image and video tools.
pub(super) fn format_media_result(res: &MediaGenResult) -> String {
    let noun = match (res.kind, res.paths.len()) {
        (MediaKind::Image, 1) => "image",
        (MediaKind::Image, _) => "images",
        (MediaKind::Video, 1) => "video",
        (MediaKind::Video, _) => "videos",
    };
    let mut details = Vec::new();
    if let (Some(w), Some(h)) = (res.width, res.height) {
        details.push(format!("{w}x{h}"));
    }
    if let Some(secs) = res.video_duration_secs {
        details.push(format!("{secs}s"));
    }
    details.push(format!("{}ms", res.duration_ms));
    if let Some(cost) = res.cost_usd {
        details.push(format!("${cost:.4}"));
    }
    let mut out = format!(
        "Generated {} {noun} via {} ({})",
        res.paths.len(),
        res.route,
        details.join(", ")
    );
    if !res.paths.is_empty() {
        out.push_str("\nSaved:");
        for path in &res.paths {
            let _ = write!(out, "\n- {path}");
        }
    }
    if let Some(revised) = res
        .revised_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = write!(out, "\nRevised prompt: {revised}");
    }
    out
}

pub(super) fn media_preview(res: &MediaGenResult) -> String {
    let label = res.kind.as_str();
    match (res.paths.len(), res.width, res.height) {
        (n, Some(w), Some(h)) => format!("{n} {label} ({w}x{h})"),
        (n, _, _) => format!("{n} {label}"),
    }
}

#[derive(Default)]
pub struct GenerateImageTool {
    definition: DefinitionCache,
}

#[async_trait]
impl Tool for GenerateImageTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/generate_image.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["prompt"],
            "properties": {
                "prompt": {"type": "string", "description": "Text prompt describing the image."},
                "model": {"type": "string", "description": "Optional provider/model route override."},
                "size": {"type": "string", "description": "Optional image dimensions (e.g. 1024x1024)."},
                "aspect_ratio": {"type": "string", "description": "Optional aspect ratio (e.g. 16:9)."},
                "count": {"type": "integer", "minimum": 1, "description": "Number of images to generate."},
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
        let args = parse_input::<GenerateImageInput>(input)?;
        let prompt = args.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(ToolError::invalid("prompt is required"));
        }
        if args.count == Some(0) {
            return Err(ToolError::invalid("count must be at least 1"));
        }
        let res = ctx
            .host
            .generate_media(ToolMediaRequest {
                kind: MediaKind::Image,
                prompt,
                model: args.model,
                size: args.size,
                aspect_ratio: args.aspect_ratio,
                duration_secs: None,
                count: args.count,
                reference_images: args.reference_images,
                output_path: args.output_path,
            })
            .await
            .map_err(ToolError::failed)?;
        let text = format_media_result(&res);
        Ok(ToolOutput::text(text)
            .with_title("generate_image")
            .with_preview(media_preview(&res)))
    }
}
