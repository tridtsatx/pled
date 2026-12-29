//! `pled video`: video generation via the daemon.

use std::path::PathBuf;

use anyhow::bail;
use pled_harness_config::Paths;
use pled_harness_types::MediaKind;

use crate::cli::image_cmd::{MediaCliRequest, run_media};

pub struct VideoArgs {
    pub prompt: String,
    pub model: Option<String>,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub duration_secs: Option<u32>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
    pub json: bool,
}

pub fn run(args: VideoArgs, socket: Option<PathBuf>, paths: Paths) -> anyhow::Result<()> {
    let prompt = args.prompt.trim().to_string();
    if prompt.is_empty() {
        bail!("prompt must not be empty");
    }
    if args.duration_secs == Some(0) {
        bail!("--duration must be at least 1");
    }
    run_media(
        MediaCliRequest {
            kind: MediaKind::Video,
            prompt,
            model: args.model,
            size: args.size,
            aspect_ratio: args.aspect_ratio,
            duration_secs: args.duration_secs,
            count: None,
            reference_images: args.reference_images,
            output_path: args.output_path,
        },
        socket,
        paths,
        args.json,
    )
}
