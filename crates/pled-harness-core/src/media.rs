//! Image and video generation orchestration on [`Core`].

use std::path::{Path, PathBuf};

use pled_harness_provider::media::MediaGenRequest;
use pled_harness_types::config::MediaConfig;
use pled_harness_types::media::{MediaGenResult, MediaKind};

use crate::CoreError;
use crate::core::Core;

/// Default subfolder created under a session `cwd` when `[media].output_dir` is unset.
pub(crate) const DEFAULT_MEDIA_SUBDIR: &str = ".pled/media";

/// Parameters shared by `Request::GenerateMedia` and tool-host media generation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MediaParams {
    pub kind: MediaKind,
    pub prompt: String,
    pub model: Option<String>,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub duration_secs: Option<u32>,
    pub count: Option<u8>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
}

/// Resolve the output directory for generated assets using `[media].output_dir` or
/// `<cwd>/.pled/media`.
pub(crate) fn resolve_output_dir(cwd: &Path, media_cfg: &MediaConfig) -> PathBuf {
    match media_cfg.output_dir.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => crate::path_read::resolve(cwd, raw),
        _ => cwd.join(DEFAULT_MEDIA_SUBDIR),
    }
}

/// Resolve relative filesystem reference image paths against `cwd`, preserving URLs and data URIs.
pub(crate) fn resolve_reference_images(cwd: &Path, refs: Vec<String>) -> Vec<String> {
    refs.into_iter()
        .map(|raw| {
            let trimmed = raw.trim();
            if trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("data:")
            {
                trimmed.to_string()
            } else {
                crate::path_read::resolve(cwd, trimmed)
                    .to_string_lossy()
                    .into_owned()
            }
        })
        .collect()
}

/// Resolve an optional explicit output path against `cwd`.
pub(crate) fn resolve_output_path(cwd: &Path, output_path: Option<String>) -> Option<String> {
    output_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| {
            crate::path_read::resolve(cwd, &s)
                .to_string_lossy()
                .into_owned()
        })
}

/// Build the provider-level [`MediaGenRequest`] with `[media]` defaults applied.
pub(crate) fn build_request(
    cwd: &Path,
    media_cfg: &MediaConfig,
    params: MediaParams,
) -> MediaGenRequest {
    let size = match params.kind {
        MediaKind::Image => params
            .size
            .filter(|s| !s.trim().is_empty())
            .or_else(|| media_cfg.default_image_size.clone()),
        MediaKind::Video => params.size.filter(|s| !s.trim().is_empty()),
    };
    let duration_secs = match params.kind {
        MediaKind::Video => params
            .duration_secs
            .or(Some(media_cfg.default_video_duration_secs)),
        MediaKind::Image => params.duration_secs,
    };
    MediaGenRequest {
        kind: params.kind,
        model: String::new(),
        prompt: params.prompt,
        size,
        aspect_ratio: params.aspect_ratio.filter(|s| !s.trim().is_empty()),
        duration_secs,
        count: params.count,
        reference_images: resolve_reference_images(cwd, params.reference_images),
        output_path: resolve_output_path(cwd, params.output_path),
        output_dir: resolve_output_dir(cwd, media_cfg),
    }
}

/// Resolve the configured media route and invoke the provider backend.
pub(crate) async fn generate(
    core: &Core,
    cwd: &Path,
    params: MediaParams,
) -> Result<MediaGenResult, CoreError> {
    if !core.network.online() {
        return Err(CoreError::Invalid(
            std::io::ErrorKind::NetworkUnreachable.to_string(),
        ));
    }
    if params.prompt.trim().is_empty() {
        return Err(CoreError::Invalid(
            "media prompt cannot be empty".to_string(),
        ));
    }

    let cfg = core.config();
    let configured = match params.kind {
        MediaKind::Image => cfg.media.image_model.as_deref(),
        MediaKind::Video => cfg.media.video_model.as_deref(),
    };
    let target = core
        .providers()
        .resolve_media_route(params.kind, params.model.as_deref(), configured)
        .await?;

    let mut gen_req = build_request(cwd, &cfg.media, params);
    gen_req.model = target.route.model.clone();
    let result = target.provider.generate_media(gen_req).await?;
    Ok(result)
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod media_tests;
