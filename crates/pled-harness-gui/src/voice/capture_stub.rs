//! Fallback audio capture stub for unsupported desktop targets.

use tokio::sync::mpsc;

use super::VoiceError;
use super::audio::{AudioDevice, CaptureChunk, CaptureHandle};

pub(super) fn list_input_devices() -> Vec<AudioDevice> {
    Vec::new()
}

pub(super) fn start_capture(
    _device: Option<String>,
    _tx: mpsc::Sender<CaptureChunk>,
) -> Result<CaptureHandle, VoiceError> {
    Err(VoiceError::Unavailable(
        "voice capture is not supported on this platform".to_string(),
    ))
}
