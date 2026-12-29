//! OpenAI-compatible image & video generation backend (`openai-api`, `xai`).

use base64::Engine as _;
use pled_harness_types::media::{MediaGenResult, MediaKind};
use serde_json::{Map, Value, json};

use super::{
    BackendCtx, MAX_IMAGE_DOWNLOAD_BYTES, MAX_VIDEO_DOWNLOAD_BYTES, MediaGenRequest,
    download_bounded, effective_count, empty_result, get_json, infer_ext, load_reference_image_uri,
    output_path_for, parse_dimensions, post_json, write_bytes_atomic,
};
use crate::ProviderError;

pub(super) async fn generate(
    ctx: &BackendCtx<'_>,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let api_key = ctx
        .api_key
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| ProviderError::Auth("media generation requires an API key".into()))?;
    let bearer = format!("Bearer {api_key}");
    let base = ctx.base_url.trim_end_matches('/');
    match req.kind {
        MediaKind::Image => generate_image(ctx, base, &bearer, req).await,
        MediaKind::Video => generate_video(ctx, base, &bearer, req).await,
    }
}

async fn generate_image(
    ctx: &BackendCtx<'_>,
    base: &str,
    bearer: &str,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let mut payload = Map::new();
    payload.insert("model".to_string(), Value::String(req.model.clone()));
    payload.insert("prompt".to_string(), Value::String(req.prompt.clone()));
    payload.insert("n".to_string(), json!(effective_count(req.count)));
    if let Some(size) = req.size.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        payload.insert("size".to_string(), Value::String(size.to_string()));
    }
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload.insert(
            "aspect_ratio".to_string(),
            Value::String(aspect.to_string()),
        );
    }

    let url = format!("{base}/images/generations");
    let body = post_json(
        ctx,
        &url,
        &Value::Object(payload),
        &[("authorization", bearer)],
        "openai image generation",
    )
    .await?;
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Malformed("openai image: missing data array".into()))?;
    if data.is_empty() {
        return Err(ProviderError::Malformed(
            "openai image: empty data array".into(),
        ));
    }

    let mut paths = Vec::with_capacity(data.len());
    let mut revised_prompt = None;
    for (idx, item) in data.iter().enumerate() {
        if revised_prompt.is_none() {
            revised_prompt = item
                .get("revised_prompt")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        let (bytes, ext) = read_media_item(
            ctx,
            item,
            bearer,
            MAX_IMAGE_DOWNLOAD_BYTES,
            MediaKind::Image,
        )
        .await?;
        let path = output_path_for(req, idx, data.len(), ext);
        write_bytes_atomic(&path, &bytes)?;
        paths.push(path.to_string_lossy().into_owned());
    }

    let (width, height) = parse_dimensions(req.size.as_deref());
    let mut result = empty_result(MediaKind::Image);
    result.paths = paths;
    result.revised_prompt = revised_prompt;
    result.width = width;
    result.height = height;
    Ok(result)
}

async fn generate_video(
    ctx: &BackendCtx<'_>,
    base: &str,
    bearer: &str,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let mut payload = Map::new();
    payload.insert("model".to_string(), Value::String(req.model.clone()));
    payload.insert("prompt".to_string(), Value::String(req.prompt.clone()));
    if let Some(duration) = req.duration_secs.filter(|&d| d > 0) {
        payload.insert("duration".to_string(), json!(duration));
    }
    if let Some(size) = req.size.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        payload.insert("size".to_string(), Value::String(size.to_string()));
    }
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload.insert(
            "aspect_ratio".to_string(),
            Value::String(aspect.to_string()),
        );
    }
    if let Some(first) = req.reference_images.first() {
        payload.insert(
            "image".to_string(),
            Value::String(load_reference_image_uri(first)?),
        );
    }

    let url = format!("{base}/videos/generations");
    let submit = post_json(
        ctx,
        &url,
        &Value::Object(payload),
        &[("authorization", bearer)],
        "openai video generation",
    )
    .await?;

    let final_body = if let Some(data) = submit.get("data").and_then(Value::as_array)
        && !data.is_empty()
    {
        submit
    } else if let Some(id) = submit.get("id").and_then(Value::as_str)
        && submit.get("url").is_none()
        && submit.get("video_url").is_none()
    {
        poll_video(ctx, &format!("{url}/{id}"), bearer).await?
    } else {
        submit
    };

    let items = collect_video_items(&final_body);
    if items.is_empty() {
        return Err(ProviderError::Malformed(
            "openai video: response contained no video output".into(),
        ));
    }

    let mut paths = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let (bytes, ext) = read_media_item(
            ctx,
            item,
            bearer,
            MAX_VIDEO_DOWNLOAD_BYTES,
            MediaKind::Video,
        )
        .await?;
        let path = output_path_for(req, idx, items.len(), ext);
        write_bytes_atomic(&path, &bytes)?;
        paths.push(path.to_string_lossy().into_owned());
    }

    let mut result = empty_result(MediaKind::Video);
    result.paths = paths;
    result.video_duration_secs = req.duration_secs;
    Ok(result)
}

async fn poll_video(
    ctx: &BackendCtx<'_>,
    poll_url: &str,
    bearer: &str,
) -> Result<Value, ProviderError> {
    for attempt in 0..ctx.max_polls {
        if attempt > 0 {
            tokio::time::sleep(ctx.poll_interval).await;
        }
        let body = get_json(
            ctx,
            poll_url,
            &[("authorization", bearer)],
            "openai video poll",
        )
        .await?;
        let status = body
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        match status.as_str() {
            "completed" | "succeeded" | "done" => return Ok(body),
            "failed" | "cancelled" | "canceled" => {
                let msg = body
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("video job failed");
                return Err(ProviderError::Rejected(format!(
                    "openai video {status}: {msg}"
                )));
            }
            "queued" | "pending" | "in_progress" | "running" | "" => {}
            other => {
                return Err(ProviderError::Malformed(format!(
                    "openai video: unexpected status '{other}'"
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

fn collect_video_items(body: &Value) -> Vec<Value> {
    if let Some(arr) = body.get("data").and_then(Value::as_array)
        && !arr.is_empty()
    {
        return arr.clone();
    }
    if let Some(outputs) = body.get("output").and_then(Value::as_array) {
        let items: Vec<Value> = outputs
            .iter()
            .filter_map(|o| o.get("result").cloned())
            .collect();
        if !items.is_empty() {
            return items;
        }
    }
    if body.get("url").is_some()
        || body.get("video_url").is_some()
        || body.get("b64_json").is_some()
    {
        return vec![body.clone()];
    }
    Vec::new()
}

async fn read_media_item(
    ctx: &BackendCtx<'_>,
    item: &Value,
    bearer: &str,
    max_bytes: usize,
    kind: MediaKind,
) -> Result<(Vec<u8>, &'static str), ProviderError> {
    if let Some(b64) = item.get("b64_json").and_then(Value::as_str) {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| ProviderError::Malformed(format!("invalid base64 media: {e}")))?;
        if bytes.len() > max_bytes {
            return Err(ProviderError::Malformed(format!(
                "base64 media exceeds {max_bytes} byte limit"
            )));
        }
        return Ok((bytes, infer_ext(None, None, kind)));
    }
    let url = item
        .get("url")
        .or_else(|| item.get("video_url"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ProviderError::Malformed("media item missing url and b64_json".into()))?;
    let auth_headers = if crate::compat::host_of(url) == crate::compat::host_of(ctx.base_url) {
        vec![("authorization", bearer)]
    } else {
        Vec::new()
    };
    let (bytes, content_type) = download_bounded(
        ctx.client,
        url,
        &auth_headers,
        max_bytes,
        "openai media download",
        ctx.provider_label,
    )
    .await?;
    Ok((bytes, infer_ext(content_type.as_deref(), Some(url), kind)))
}
