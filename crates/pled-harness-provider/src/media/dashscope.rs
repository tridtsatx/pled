//! Alibaba DashScope / Qwen Token Plan media backend (async task submit + poll).

use pled_harness_types::media::{MediaGenResult, MediaKind};
use serde_json::{Map, Value, json};

use super::{
    BackendCtx, MAX_IMAGE_DOWNLOAD_BYTES, MAX_VIDEO_DOWNLOAD_BYTES, MediaGenRequest,
    download_bounded, effective_count, empty_result, get_json, infer_ext, load_reference_image_uri,
    output_path_for, parse_dimensions, post_json, write_bytes_atomic,
};
use crate::ProviderError;

const IMAGE_PATH: &str = "/api/v1/services/aigc/image-generation/generation";
const TEXT2IMAGE_PATH: &str = "/api/v1/services/aigc/text2image/image-synthesis";
const VIDEO_PATH: &str = "/api/v1/services/aigc/video-generation/video-synthesis";

fn uses_legacy_text2image(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("wanx")
        || lower.contains("-t2i")
        || lower.starts_with("flux-")
        || lower.starts_with("stable-diffusion-")
}

/// Strip OpenAI-compatible suffixes so DashScope native `/api/v1/...` paths resolve cleanly.
pub fn dashscope_api_root(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    trimmed
        .strip_suffix("/compatible-mode/v1")
        .or_else(|| trimmed.strip_suffix("/v1"))
        .unwrap_or(trimmed)
        .trim_end_matches('/')
        .to_string()
}

pub(super) async fn generate(
    ctx: &BackendCtx<'_>,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let api_key = ctx
        .api_key
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| ProviderError::Auth("dashscope media requires an API key".into()))?;
    let bearer = format!("Bearer {api_key}");
    let root = dashscope_api_root(ctx.base_url);
    let (url, payload, max_bytes) = match req.kind {
        MediaKind::Image => {
            let path = if uses_legacy_text2image(&req.model) {
                TEXT2IMAGE_PATH
            } else {
                IMAGE_PATH
            };
            (
                format!("{root}{path}"),
                build_image_payload(req)?,
                MAX_IMAGE_DOWNLOAD_BYTES,
            )
        }
        MediaKind::Video => (
            format!("{root}{VIDEO_PATH}"),
            build_video_payload(req)?,
            MAX_VIDEO_DOWNLOAD_BYTES,
        ),
    };
    let submit = post_json(
        ctx,
        &url,
        &payload,
        &[("authorization", &bearer), ("x-dashscope-async", "enable")],
        "dashscope media submit",
    )
    .await?;

    let final_output =
        if let Some(task_id) = submit.pointer("/output/task_id").and_then(Value::as_str) {
            poll_task(ctx, &root, &bearer, task_id).await?
        } else {
            submit
                .get("output")
                .cloned()
                .ok_or_else(|| ProviderError::Malformed("dashscope media: missing output".into()))?
        };

    let urls = extract_asset_urls(&final_output, req.kind);
    if urls.is_empty() {
        return Err(ProviderError::Malformed(
            "dashscope media: succeeded without any output asset URL".into(),
        ));
    }

    let mut paths = Vec::with_capacity(urls.len());
    for (idx, asset_url) in urls.iter().enumerate() {
        let (bytes, content_type) = download_bounded(
            ctx.client,
            asset_url,
            &[],
            max_bytes,
            "dashscope media download",
            ctx.provider_label,
        )
        .await?;
        let ext = infer_ext(content_type.as_deref(), Some(asset_url), req.kind);
        let path = output_path_for(req, idx, urls.len(), ext);
        write_bytes_atomic(&path, &bytes)?;
        paths.push(path.to_string_lossy().into_owned());
    }

    let (width, height) = if req.kind == MediaKind::Image {
        parse_dimensions(req.size.as_deref())
    } else {
        (None, None)
    };
    let mut result = empty_result(req.kind);
    result.paths = paths;
    result.width = width;
    result.height = height;
    result.video_duration_secs = (req.kind == MediaKind::Video)
        .then_some(req.duration_secs)
        .flatten();
    Ok(result)
}

fn build_image_payload(req: &MediaGenRequest) -> Result<Value, ProviderError> {
    let mut input = Map::new();
    if uses_legacy_text2image(&req.model) {
        input.insert("prompt".to_string(), Value::String(req.prompt.clone()));
        if !req.reference_images.is_empty() {
            let mut refs = Vec::with_capacity(req.reference_images.len());
            for img in &req.reference_images {
                refs.push(Value::String(load_reference_image_uri(img)?));
            }
            input.insert("images".to_string(), Value::Array(refs));
        }
    } else {
        let mut content = Vec::with_capacity(req.reference_images.len() + 1);
        for img in &req.reference_images {
            content.push(json!({ "image": load_reference_image_uri(img)? }));
        }
        content.push(json!({ "text": req.prompt }));
        input.insert(
            "messages".to_string(),
            json!([{ "role": "user", "content": content }]),
        );
    }
    let mut params = Map::new();
    params.insert("n".to_string(), json!(effective_count(req.count)));
    if let Some(size) = req.size.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.insert(
            "size".to_string(),
            Value::String(size.replace(['x', 'X'], "*")),
        );
    }
    Ok(json!({
        "model": req.model,
        "input": Value::Object(input),
        "parameters": Value::Object(params),
    }))
}

fn build_video_payload(req: &MediaGenRequest) -> Result<Value, ProviderError> {
    let mut input = Map::new();
    input.insert("prompt".to_string(), Value::String(req.prompt.clone()));
    if let Some(first) = req.reference_images.first() {
        input.insert(
            "img_url".to_string(),
            Value::String(load_reference_image_uri(first)?),
        );
    }
    if req.reference_images.len() > 1 {
        let mut refs = Vec::with_capacity(req.reference_images.len());
        for img in &req.reference_images {
            refs.push(Value::String(load_reference_image_uri(img)?));
        }
        input.insert("reference_images".to_string(), Value::Array(refs));
    }
    let mut params = Map::new();
    if let Some(duration) = req.duration_secs.filter(|&d| d > 0) {
        params.insert("duration".to_string(), json!(duration));
    }
    if let Some(size) = req.size.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.insert(
            "size".to_string(),
            Value::String(size.replace(['x', 'X'], "*")),
        );
    }
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        params.insert(
            "aspect_ratio".to_string(),
            Value::String(aspect.to_string()),
        );
    }
    Ok(json!({
        "model": req.model,
        "input": Value::Object(input),
        "parameters": Value::Object(params),
    }))
}

async fn poll_task(
    ctx: &BackendCtx<'_>,
    root: &str,
    bearer: &str,
    task_id: &str,
) -> Result<Value, ProviderError> {
    let poll_url = format!("{root}/api/v1/tasks/{task_id}");
    for attempt in 0..ctx.max_polls {
        if attempt > 0 {
            tokio::time::sleep(ctx.poll_interval).await;
        }
        let body = get_json(
            ctx,
            &poll_url,
            &[("authorization", bearer)],
            "dashscope media poll",
        )
        .await?;
        let Some(output) = body.get("output") else {
            return Err(ProviderError::Malformed(
                "dashscope media poll: missing output".into(),
            ));
        };
        let status = output
            .get("task_status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_uppercase();
        match status.as_str() {
            "SUCCEEDED" => return Ok(output.clone()),
            "FAILED" | "CANCELED" | "CANCELLED" => {
                let msg = output
                    .get("message")
                    .and_then(Value::as_str)
                    .or_else(|| body.get("message").and_then(Value::as_str))
                    .unwrap_or("task failed");
                return Err(ProviderError::Rejected(format!(
                    "dashscope media task {status}: {msg}"
                )));
            }
            "PENDING" | "RUNNING" | "QUEUED" | "" => {}
            other => {
                return Err(ProviderError::Malformed(format!(
                    "dashscope media: unexpected task status '{other}'"
                )));
            }
        }
    }
    Err(ProviderError::IdleTimeout(
        ctx.poll_interval
            .as_secs()
            .saturating_mul(ctx.max_polls as u64),
    ))
}

fn extract_asset_urls(output: &Value, kind: MediaKind) -> Vec<String> {
    let mut urls = Vec::new();
    if kind == MediaKind::Video
        && let Some(u) = output.get("video_url").and_then(Value::as_str)
        && !u.trim().is_empty()
    {
        urls.push(u.trim().to_string());
    }
    if let Some(results) = output.get("results").and_then(Value::as_array) {
        for item in results {
            if let Some(u) = item
                .get("url")
                .or_else(|| item.get("video_url"))
                .or_else(|| item.get("image_url"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                urls.push(u.trim().to_string());
            }
        }
    }
    if let Some(choices) = output.get("choices").and_then(Value::as_array) {
        for choice in choices {
            if let Some(parts) = choice.pointer("/message/content").and_then(Value::as_array) {
                for part in parts {
                    if let Some(u) = part
                        .get("image")
                        .or_else(|| part.get("video"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                    {
                        urls.push(u.trim().to_string());
                    }
                }
            }
        }
    }
    urls
}
