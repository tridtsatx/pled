//! Desktop voice input state machine and platform audio capture facade.

pub mod audio;
pub mod dsp;
pub mod vad;

#[cfg(target_os = "linux")]
mod capture_linux;
#[cfg(target_os = "macos")]
mod capture_macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod capture_stub;
#[cfg(windows)]
mod capture_windows;

use std::collections::VecDeque;
use std::time::Instant;

use pled_harness_types::VoiceStreamMode;
use tokio::sync::mpsc;

pub use audio::{AudioDevice, CaptureChunk, CaptureHandle};

/// Maximum waveform bars kept for the composer's live meter.
pub const VOICE_METER_BARS: usize = 20;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    OpenFailed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceTrigger {
    Button,
    KeyTap,
    KeyHold,
}

#[derive(Default)]
pub enum VoiceState {
    #[default]
    Idle,
    Connecting {
        trigger: VoiceTrigger,
    },
    Recording {
        stream_id: String,
        mode: VoiceStreamMode,
        model: String,
        started_at: Instant,
        level: f32,
        last_levels: VecDeque<f32>,
        partial: String,
        total_bytes: usize,
        live_mode: bool,
        silence_progress: f32,
        trigger: VoiceTrigger,
        capture: Option<CaptureHandle>,
        forward_task: Option<tokio::task::JoinHandle<()>>,
    },
    Transcribing {
        stream_id: String,
        model: String,
        auto_send_override: Option<bool>,
        resume_live: bool,
    },
}

impl VoiceState {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn is_connecting(&self) -> bool {
        matches!(self, Self::Connecting { .. })
    }

    pub fn is_recording(&self) -> bool {
        matches!(self, Self::Recording { .. })
    }

    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub fn stream_id(&self) -> Option<&str> {
        match self {
            Self::Recording { stream_id, .. } | Self::Transcribing { stream_id, .. } => {
                Some(stream_id.as_str())
            }
            Self::Idle | Self::Connecting { .. } => None,
        }
    }

    pub fn ui_state(&self, now: Instant) -> VoiceUiState {
        match self {
            Self::Idle => VoiceUiState::Idle,
            Self::Connecting { .. } => VoiceUiState::Connecting,
            Self::Recording {
                mode,
                model,
                started_at,
                last_levels,
                live_mode,
                silence_progress,
                ..
            } => VoiceUiState::Recording {
                elapsed_secs: now.saturating_duration_since(*started_at).as_secs(),
                live: *mode == VoiceStreamMode::Streaming,
                live_mode: *live_mode,
                silence_progress: *silence_progress,
                model: model.clone(),
                levels: last_levels.iter().copied().collect(),
            },
            Self::Transcribing { model, .. } => VoiceUiState::Transcribing {
                model: model.clone(),
            },
        }
    }
}

/// Lightweight snapshot of voice state rendered by the composer footer.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum VoiceUiState {
    #[default]
    Idle,
    Connecting,
    Recording {
        elapsed_secs: u64,
        live: bool,
        live_mode: bool,
        silence_progress: f32,
        model: String,
        levels: Vec<f32>,
    },
    Transcribing {
        model: String,
    },
}

/// List available OS audio input devices (empty when unsupported or unavailable).
pub fn list_input_devices() -> Vec<AudioDevice> {
    #[cfg(target_os = "linux")]
    {
        capture_linux::list_input_devices()
    }
    #[cfg(target_os = "macos")]
    {
        capture_macos::list_input_devices()
    }
    #[cfg(windows)]
    {
        capture_windows::list_input_devices()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        capture_stub::list_input_devices()
    }
}

/// Start capturing mono 16 kHz PCM16 LE chunks into `tx`.
pub fn start_capture(
    device: Option<String>,
    tx: mpsc::Sender<CaptureChunk>,
) -> Result<CaptureHandle, VoiceError> {
    #[cfg(target_os = "linux")]
    {
        capture_linux::start_capture(device, tx)
    }
    #[cfg(target_os = "macos")]
    {
        capture_macos::start_capture(device, tx)
    }
    #[cfg(windows)]
    {
        capture_windows::start_capture(device, tx)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        capture_stub::start_capture(device, tx)
    }
}
