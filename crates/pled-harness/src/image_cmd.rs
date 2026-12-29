//! `pled image` (and shared runner for `pled video`): media generation via the daemon.

use std::path::PathBuf;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientOptions, GenerateMediaParams};
use pled_harness_config::Paths;
use pled_harness_types::{MediaGenResult, MediaKind};

pub struct ImageArgs {
    pub prompt: String,
    pub model: Option<String>,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
    pub count: Option<u8>,
    pub reference_images: Vec<String>,
    pub output_path: Option<String>,
    pub json: bool,
}

pub(crate) struct MediaCliRequest {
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

pub fn run(args: ImageArgs, socket: Option<PathBuf>, paths: Paths) -> anyhow::Result<()> {
    let prompt = args.prompt.trim().to_string();
    if prompt.is_empty() {
        bail!("prompt must not be empty");
    }
    if args.count == Some(0) {
        bail!("--count must be at least 1");
    }
    run_media(
        MediaCliRequest {
            kind: MediaKind::Image,
            prompt,
            model: args.model,
            size: args.size,
            aspect_ratio: args.aspect_ratio,
            duration_secs: None,
            count: args.count,
            reference_images: args.reference_images,
            output_path: args.output_path,
        },
        socket,
        paths,
        args.json,
    )
}

pub(crate) fn run_media(
    req: MediaCliRequest,
    socket: Option<PathBuf>,
    paths: Paths,
    json: bool,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;

    let result = rt.block_on(async move {
        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, _events_rx) = Client::connect(client_opts)
            .await
            .context("failed to connect to daemon")?;

        client
            .generate_media(GenerateMediaParams {
                kind: req.kind,
                prompt: req.prompt,
                model: req.model,
                size: req.size,
                aspect_ratio: req.aspect_ratio,
                duration_secs: req.duration_secs,
                count: req.count,
                reference_images: req.reference_images,
                output_path: req.output_path,
            })
            .await
            .map_err(|err| match err {
                pled_harness_client::ClientError::Daemon(message) => {
                    anyhow::anyhow!("media generation failed: {message}")
                }
                other => anyhow::Error::new(other).context("media generation request failed"),
            })
    })?;

    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_media_result(&result);
    }
    Ok(())
}

fn print_media_result(res: &MediaGenResult) {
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
    println!(
        "Generated {} {noun} via {} ({})",
        res.paths.len(),
        res.route,
        details.join(", ")
    );
    for path in &res.paths {
        println!("  {path}");
    }
    if let Some(revised) = res
        .revised_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        println!("Revised prompt: {revised}");
    }
}
