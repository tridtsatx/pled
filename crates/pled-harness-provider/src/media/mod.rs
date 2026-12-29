//! Image and video generation backends (DashScope, OpenAI-compatible, Gemini).

pub mod dashscope;
pub mod gemini;
pub mod openai;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use pled_harness_net::HttpClient;
use pled_harness_types::ModelRoute;
use pled_harness_types::media::{MediaGenResult, MediaKind};
use serde_json::Value;

use crate::ProviderError;
use crate::error_body::read_error_body;
use crate::post::classify_http_error;

#[cfg(test)]
#[path = "media_tests.rs"]
mod media_tests;

pub const MAX_IMAGE_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_VIDEO_DOWNLOAD_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_REF_IMAGE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_MEDIA_COUNT: u8 = 4;
pub const MAX_REF_IMAGES: usize = 4;
pub const MAX_MEDIA_POLL_ATTEMPTS: usize = 120;
pub const MEDIA_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
pub const MEDIA_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
pub const MEDIA_POLL_INTERVAL_DEFAULT: Duration = Duration::from_secs(3);

/// Request parameters for provider-level image or video generation.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaGenRequest {
    pub kind: MediaKind,
    pub model: String,
    pub prompt: String,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub duration_secs: Option<u32>,
    pub count: Option<u8>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
    /// Output directory used when `output_path` is unset.
    pub output_dir: PathBuf,
}

/// Wire protocol family used to fulfill a [`MediaGenRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaBackend {
    DashScope,
    OpenAi,
    Gemini,
}

/// Select the media backend for a provider id and base URL.
pub fn media_backend_for(provider_id: &str, base_url: &str) -> Option<MediaBackend> {
    let host = crate::compat::host_of(base_url).to_ascii_lowercase();
    if matches!(
        provider_id,
        "alibaba-token-plan" | "alibaba-token-plan-cn" | "alibaba" | "alibaba-cn"
    ) || host.contains("dashscope")
        || host.contains("qwencloudapi.com")
        || host.contains("qianwenaiapi.com")
        || host.contains(".maas.aliyuncs.com")
    {
        return Some(MediaBackend::DashScope);
    }
    if provider_id == "gemini" || host == "generativelanguage.googleapis.com" {
        return Some(MediaBackend::Gemini);
    }
    if matches!(provider_id, "openai-api" | "xai") || host == "api.openai.com" || host == "api.x.ai"
    {
        return Some(MediaBackend::OpenAi);
    }
    None
}

/// Context passed into each backend adapter.
pub(crate) struct BackendCtx<'a> {
    pub provider_id: &'a str,
    pub provider_label: &'a str,
    pub base_url: &'a str,
    pub api_key: Option<&'a str>,
    pub headers: &'a [(String, String)],
    pub client: &'a HttpClient,
    pub poll_interval: Duration,
    pub max_polls: usize,
}

/// Execute `req` against `backend`, filling `duration_ms` and `route`.
pub(crate) async fn generate_with_backend(
    backend: MediaBackend,
    ctx: &BackendCtx<'_>,
    req: &MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    validate_request(req)?;
    let start = Instant::now();
    let mut result = match backend {
        MediaBackend::DashScope => dashscope::generate(ctx, req).await?,
        MediaBackend::OpenAi => openai::generate(ctx, req).await?,
        MediaBackend::Gemini => gemini::generate(ctx, req).await?,
    };
    result.route = ModelRoute::new(ctx.provider_id, &req.model);
    result.kind = req.kind;
    result.duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(result)
}

fn validate_request(req: &MediaGenRequest) -> Result<(), ProviderError> {
    if req.prompt.trim().is_empty() {
        return Err(ProviderError::Config(
            "media prompt must not be empty".into(),
        ));
    }
    if req.model.trim().is_empty() {
        return Err(ProviderError::Config(
            "media model must not be empty".into(),
        ));
    }
    if req.reference_images.len() > MAX_REF_IMAGES {
        return Err(ProviderError::Config(format!(
            "at most {MAX_REF_IMAGES} reference images are supported"
        )));
    }
    Ok(())
}

pub(crate) fn effective_count(count: Option<u8>) -> u8 {
    count.unwrap_or(1).clamp(1, MAX_MEDIA_COUNT)
}

pub(crate) fn parse_dimensions(size: Option<&str>) -> (Option<u32>, Option<u32>) {
    let Some(raw) = size.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    let Some((w, h)) = raw.split_once(['x', 'X', '*']) else {
        return (None, None);
    };
    match (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => (Some(w), Some(h)),
        _ => (None, None),
    }
}

pub(crate) fn infer_ext(mime: Option<&str>, url: Option<&str>, kind: MediaKind) -> &'static str {
    if let Some(m) = mime.map(|s| s.to_ascii_lowercase()) {
        if m.contains("jpeg") || m.contains("jpg") {
            return "jpg";
        } else if m.contains("webp") {
            return "webp";
        } else if m.contains("png") {
            return "png";
        } else if m.contains("webm") {
            return "webm";
        } else if m.contains("mp4") {
            return "mp4";
        }
    }
    if let Some(u) = url {
        let path = u.split(['?', '#']).next().unwrap_or(u).to_ascii_lowercase();
        for (suffix, ext) in [
            (".jpeg", "jpg"),
            (".jpg", "jpg"),
            (".webp", "webp"),
            (".png", "png"),
            (".webm", "webm"),
            (".mp4", "mp4"),
        ] {
            if path.ends_with(suffix) {
                return ext;
            }
        }
    }
    match kind {
        MediaKind::Image => "png",
        MediaKind::Video => "mp4",
    }
}

pub(crate) fn output_path_for(
    req: &MediaGenRequest,
    index: usize,
    total: usize,
    ext: &str,
) -> PathBuf {
    if let Some(explicit) = req
        .output_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let base = PathBuf::from(explicit);
        if total <= 1 {
            return absolutize(base);
        }
        let stem = base
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output");
        let file_ext = base.extension().and_then(|s| s.to_str()).unwrap_or(ext);
        let name = format!("{stem}_{}.{file_ext}", index + 1);
        let joined = match base.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
            Some(_) | None => PathBuf::from(name),
        };
        return absolutize(joined);
    }
    let stamp = pled_harness_types::now_ms();
    let tag: u32 = rand::random();
    let name = format!(
        "{}-{stamp}-{}-{tag:08x}.{ext}",
        req.kind.as_str(),
        index + 1
    );
    absolutize(req.output_dir.join(name))
}

fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path
    }
}

/// Write `bytes` to `path` via a sibling temp file, fsync, and atomic rename.
pub(crate) fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), ProviderError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        ProviderError::Config(format!(
            "failed to create media directory {}: {e}",
            parent.display()
        ))
    })?;
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("media");
    let nonce: u64 = rand::random();
    let tmp = parent.join(format!(".{file_name}.{nonce:016x}.tmp"));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(ProviderError::Config(format!(
            "failed to write media file {}: {err}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn load_reference_image_uri(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return Ok(trimmed.to_string());
    }
    let meta = std::fs::metadata(trimmed).map_err(|e| {
        ProviderError::Config(format!("failed to read reference image '{trimmed}': {e}"))
    })?;
    if meta.len() > MAX_REF_IMAGE_BYTES as u64 {
        return Err(ProviderError::Config(format!(
            "reference image '{trimmed}' exceeds {MAX_REF_IMAGE_BYTES} byte limit"
        )));
    }
    let bytes = std::fs::read(trimmed).map_err(|e| {
        ProviderError::Config(format!("failed to read reference image '{trimmed}': {e}"))
    })?;
    let lower = trimmed.to_ascii_lowercase();
    let mime = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/png"
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

pub(crate) async fn post_json(
    ctx: &BackendCtx<'_>,
    url: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
    label: &str,
) -> Result<Value, ProviderError> {
    let body = serde_json::to_vec(payload)
        .map_err(|e| ProviderError::Config(format!("{label}: encode payload: {e}")))?;
    let mut req = ctx
        .client
        .post(url)
        .timeout(MEDIA_REQUEST_TIMEOUT)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .body(body);
    for (k, v) in ctx.headers {
        req = req.header(k, v);
    }
    for (k, v) in extra_headers {
        req = req.header(*k, *v);
    }
    send_and_parse_json(req, label, ctx.provider_label).await
}

pub(crate) async fn get_json(
    ctx: &BackendCtx<'_>,
    url: &str,
    extra_headers: &[(&str, &str)],
    label: &str,
) -> Result<Value, ProviderError> {
    let mut req = ctx
        .client
        .get(url)
        .timeout(MEDIA_REQUEST_TIMEOUT)
        .header("accept", "application/json");
    for (k, v) in ctx.headers {
        req = req.header(k, v);
    }
    for (k, v) in extra_headers {
        req = req.header(*k, *v);
    }
    send_and_parse_json(req, label, ctx.provider_label).await
}

async fn send_and_parse_json(
    req: reqwest::RequestBuilder,
    label: &str,
    provider_label: &str,
) -> Result<Value, ProviderError> {
    let mut resp = req.send().await.map_err(|e| {
        ProviderError::Transport(format!("{label}: {}", crate::redact(&e.to_string())))
    })?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let text = read_error_body(&mut resp).await;
        return Err(classify_http_error(status, &text).named(provider_label));
    }
    let bytes =
        pled_harness_net::read_body_capped(&mut resp, pled_harness_net::MAX_CATALOG_BODY_BYTES)
            .await
            .map_err(|e| ProviderError::Malformed(format!("{label} body: {e}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| ProviderError::Malformed(format!("{label} JSON: {e}")))
}

/// Download a media asset with a strict byte ceiling and timeout.
pub(crate) async fn download_bounded(
    client: &HttpClient,
    url: &str,
    extra_headers: &[(&str, &str)],
    max_bytes: usize,
    label: &str,
    provider_label: &str,
) -> Result<(Vec<u8>, Option<String>), ProviderError> {
    let mut req = client.get(url).timeout(MEDIA_DOWNLOAD_TIMEOUT);
    for (k, v) in extra_headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send().await.map_err(|e| {
        ProviderError::Transport(format!("{label}: {}", crate::redact(&e.to_string())))
    })?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let text = read_error_body(&mut resp).await;
        return Err(classify_http_error(status, &text).named(provider_label));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(ProviderError::Malformed(format!(
            "{label}: content length {len} exceeds {max_bytes} byte limit"
        )));
    }
    let bytes = pled_harness_net::read_body_capped_with_timeout(
        &mut resp,
        max_bytes,
        MEDIA_DOWNLOAD_TIMEOUT,
    )
    .await
    .map_err(|e| ProviderError::Malformed(format!("{label}: {e}")))?;
    Ok((bytes, content_type))
}

/// Convenience helper for `OpenAiCompat::generate_media`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn generate_for_provider(
    provider_id: &str,
    base_url: &str,
    api_key: Option<&str>,
    headers: &[(String, String)],
    client: &HttpClient,
    req: MediaGenRequest,
) -> Result<MediaGenResult, ProviderError> {
    let Some(backend) = media_backend_for(provider_id, base_url) else {
        return Err(ProviderError::Config(format!(
            "provider '{provider_id}' does not support {} generation",
            req.kind.as_str()
        )));
    };
    let label = crate::provider_label(provider_id);
    let ctx = BackendCtx {
        provider_id,
        provider_label: &label,
        base_url,
        api_key,
        headers,
        client,
        poll_interval: MEDIA_POLL_INTERVAL_DEFAULT,
        max_polls: MAX_MEDIA_POLL_ATTEMPTS,
    };
    generate_with_backend(backend, &ctx, &req).await
}

pub(crate) fn empty_result(kind: MediaKind) -> MediaGenResult {
    MediaGenResult {
        kind,
        route: ModelRoute::default(),
        paths: Vec::new(),
        revised_prompt: None,
        duration_ms: 0,
        width: None,
        height: None,
        video_duration_secs: None,
        cost_usd: None,
    }
}
