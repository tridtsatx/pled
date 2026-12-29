//! Image and video generation preferences (`[media]`).

use serde::{Deserialize, Serialize};

/// Default video duration in seconds when neither the caller nor the model pins one.
pub const DEFAULT_VIDEO_DURATION_SECS: u32 = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    /// Default `provider/model` route for image generation; empty picks automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_model: Option<String>,
    /// Default `provider/model` route for video generation; empty picks automatically.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_model: Option<String>,
    /// Optional output directory for generated media files; empty uses the session's media folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    /// Optional default image size (e.g. `"1024x1024"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_image_size: Option<String>,
    /// Default video duration in seconds.
    pub default_video_duration_secs: u32,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            image_model: None,
            video_model: None,
            output_dir: None,
            default_image_size: None,
            default_video_duration_secs: DEFAULT_VIDEO_DURATION_SECS,
        }
    }
}
