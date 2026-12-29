//! Google Gemini / Imagen / Veo media generation backend.

use base64::Engine as _;
use pled_harness_types::media::{MediaGenResult, MediaKind};
use serde_json::{Map, Value, json};

use super::{
    BackendCtx, MAX_IMAGE_DOWNLOAD_BYTES, MAX_VIDEO_DOWNLOAD_BYTES, MediaGenRequest,
    download_bounded, effective_count, empty_result, get_json, infer_ext, output_path_for,
    parse_dimensions, post_json, write_bytes_atomic,
};
use crate::ProviderError;

/// Strip `/openai` from Gemini's OpenAI-compatible base URL to obtain the native REST root.
pub fn gemini_api_root(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    trimmed
        .strip_suffix("/openai")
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
        .ok_or_else(|| ProviderError::Auth("gemini media requires an API key".into()))?;
    let root = gemini_api_root(ctx.base_url);
    match req.kind {
        MediaKind::Image if req.model.to_ascii_lowercase().starts_with("imagen") => {
            generate_imagen(ctx, &root, api_key, req).await
        }
        MediaKind::Image => generate_gemini_image(ctx, &root, api_key, req).await,
        MediaKind::Video => generate_veo(ctx, &root, api_key, req).await,
    }
}

async fn generate_imagen(
    ctx: &BackendCtx<'_>,
    root: &str,
    api_key: &str,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let mut params = Map::new();
    params.insert("sampleCount".to_string(), json!(effective_count(req.count)));
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        params.insert("aspectRatio".to_string(), Value::String(aspect.to_string()));
    }
    let payload = json!({
        "instances": [{ "prompt": req.prompt }],
        "parameters": Value::Object(params),
    });
    let url = format!("{root}/models/{}:predict", req.model);
    let body = post_json(
        ctx,
        &url,
        &payload,
        &[("x-goog-api-key", api_key)],
        "gemini imagen predict",
    )
    .await?;
    let preds = body
        .get("predictions")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Malformed("gemini imagen: missing predictions".into()))?;
    let mut paths = Vec::with_capacity(preds.len());
    for (idx, pred) in preds.iter().enumerate() {
        let (bytes, ext) = decode_or_download(
            ctx,
            pred,
            api_key,
            MAX_IMAGE_DOWNLOAD_BYTES,
            MediaKind::Image,
        )
        .await?;
        let path = output_path_for(req, idx, preds.len(), ext);
        write_bytes_atomic(&path, &bytes)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    if paths.is_empty() {
        return Err(ProviderError::Malformed(
            "gemini imagen: no images returned".into(),
        ));
    }
    let (width, height) = parse_dimensions(req.size.as_deref());
    let mut result = empty_result(MediaKind::Image);
    result.paths = paths;
    result.width = width;
    result.height = height;
    Ok(result)
}

async fn generate_gemini_image(
    ctx: &BackendCtx<'_>,
    root: &str,
    api_key: &str,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let mut gen_cfg = Map::new();
    gen_cfg.insert("responseModalities".to_string(), json!(["TEXT", "IMAGE"]));
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        gen_cfg.insert("imageConfig".to_string(), json!({ "aspectRatio": aspect }));
    }
    let payload = json!({
        "contents": [{ "role": "user", "parts": [{ "text": req.prompt }] }],
        "generationConfig": Value::Object(gen_cfg),
    });
    let url = format!("{root}/models/{}:generateContent", req.model);
    let body = post_json(
        ctx,
        &url,
        &payload,
        &[("x-goog-api-key", api_key)],
        "gemini generateContent image",
    )
    .await?;

    let mut images = Vec::new();
    let mut revised_prompt = None;
    if let Some(candidates) = body.get("candidates").and_then(Value::as_array) {
        for cand in candidates {
            if let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) {
                for part in parts {
                    if revised_prompt.is_none()
                        && let Some(text) = part.get("text").and_then(Value::as_str)
                        && !text.trim().is_empty()
                    {
                        revised_prompt = Some(text.trim().to_string());
                    }
                    if let Some(inline) = part.get("inlineData").or_else(|| part.get("inline_data"))
                        && let Some(b64) = inline.get("data").and_then(Value::as_str)
                    {
                        let mime = inline
                            .get("mimeType")
                            .or_else(|| inline.get("mime_type"))
                            .and_then(Value::as_str);
                        images.push((b64.to_string(), mime.map(str::to_string)));
                    }
                }
            }
        }
    }
    if images.is_empty() {
        return Err(ProviderError::Malformed(
            "gemini image: response contained no inlineData image parts".into(),
        ));
    }
    let mut paths = Vec::with_capacity(images.len());
    for (idx, (b64, mime)) in images.iter().enumerate() {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| ProviderError::Malformed(format!("gemini image base64: {e}")))?;
        if bytes.len() > MAX_IMAGE_DOWNLOAD_BYTES {
            return Err(ProviderError::Malformed(
                "gemini image exceeds byte limit".into(),
            ));
        }
        let ext = infer_ext(mime.as_deref(), None, MediaKind::Image);
        let path = output_path_for(req, idx, images.len(), ext);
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

async fn generate_veo(
    ctx: &BackendCtx<'_>,
    root: &str,
    api_key: &str,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let mut params = Map::new();
    params.insert("sampleCount".to_string(), json!(effective_count(req.count)));
    if let Some(aspect) = req
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        params.insert("aspectRatio".to_string(), Value::String(aspect.to_string()));
    }
    if let Some(duration) = req.duration_secs.filter(|&d| d > 0) {
        params.insert("durationSeconds".to_string(), json!(duration));
    }
    let payload = json!({
        "instances": [{ "prompt": req.prompt }],
        "parameters": Value::Object(params),
    });
    let url = format!("{root}/models/{}:predictLongRunning", req.model);
    let op = post_json(
        ctx,
        &url,
        &payload,
        &[("x-goog-api-key", api_key)],
        "gemini veo submit",
    )
    .await?;

    let done = if op.get("done").and_then(Value::as_bool) == Some(true) {
        op
    } else {
        let name = op
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| ProviderError::Malformed("gemini veo: missing operation name".into()))?;
        poll_operation(ctx, root, api_key, name).await?
    };

    if let Some(err) = done.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("operation failed");
        return Err(ProviderError::Rejected(format!("gemini veo failed: {msg}")));
    }

    let videos = collect_veo_videos(&done);
    if videos.is_empty() {
        return Err(ProviderError::Malformed(
            "gemini veo: completed operation contained no videos".into(),
        ));
    }
    let mut paths = Vec::with_capacity(videos.len());
    for (idx, video) in videos.iter().enumerate() {
        let (bytes, ext) = decode_or_download(
            ctx,
            video,
            api_key,
            MAX_VIDEO_DOWNLOAD_BYTES,
            MediaKind::Video,
        )
        .await?;
        let path = output_path_for(req, idx, videos.len(), ext);
        write_bytes_atomic(&path, &bytes)?;
        paths.push(path.to_string_lossy().into_owned());
    }
    let mut result = empty_result(MediaKind::Video);
    result.paths = paths;
    result.video_duration_secs = req.duration_secs;
    Ok(result)
}

async fn poll_operation(
    ctx: &BackendCtx<'_>,
    root: &str,
    api_key: &str,
    name: &str,
) -> Result<Value, ProviderError> {
    let poll_url = format!("{root}/{}", name.trim_start_matches('/'));
    for attempt in 0..ctx.max_polls {
        if attempt > 0 {
            tokio::time::sleep(ctx.poll_interval).await;
        }
        let body = get_json(
            ctx,
            &poll_url,
            &[("x-goog-api-key", api_key)],
            "gemini veo poll",
        )
        .await?;
        if body.get("done").and_then(Value::as_bool) == Some(true) {
            return Ok(body);
        }
    }
    Err(ProviderError::IdleTimeout(
        ctx.poll_interval
            .as_secs()
            .saturating_mul(ctx.max_polls as u64),
    ))
}

fn collect_veo_videos(body: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(preds) = body
        .pointer("/response/predictions")
        .and_then(Value::as_array)
    {
        for pred in preds {
            if let Some(v) = pred.get("video") {
                out.push(v.clone());
            } else {
                out.push(pred.clone());
            }
        }
    }
    if out.is_empty()
        && let Some(samples) = body
            .pointer("/response/generateVideoResponse/generatedSamples")
            .and_then(Value::as_array)
    {
        for sample in samples {
            if let Some(v) = sample.get("video") {
                out.push(v.clone());
            }
        }
    }
    out
}

async fn decode_or_download(
    ctx: &BackendCtx<'_>,
    obj: &Value,
    api_key: &str,
    max_bytes: usize,
    kind: MediaKind,
) -> Result<(Vec<u8>, &'static str), ProviderError> {
    let mime = obj.get("mimeType").and_then(Value::as_str);
    if let Some(b64) = obj.get("bytesBase64Encoded").and_then(Value::as_str) {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| ProviderError::Malformed(format!("gemini base64 media: {e}")))?;
        if bytes.len() > max_bytes {
            return Err(ProviderError::Malformed(
                "gemini media exceeds byte limit".into(),
            ));
        }
        return Ok((bytes, infer_ext(mime, None, kind)));
    }
    let uri = obj
        .get("uri")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ProviderError::Malformed("gemini media missing bytes and uri".into()))?;
    let headers = if crate::compat::host_of(uri) == crate::compat::host_of(ctx.base_url) {
        vec![("x-goog-api-key", api_key)]
    } else {
        Vec::new()
    };
    let (bytes, content_type) = download_bounded(
        ctx.client,
        uri,
        &headers,
        max_bytes,
        "gemini media download",
        ctx.provider_label,
    )
    .await?;
    Ok((
        bytes,
        infer_ext(mime.or(content_type.as_deref()), Some(uri), kind),
    ))
}
