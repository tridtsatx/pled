//! Voice input configuration (`[voice]` in `config.toml`).

use serde::{Deserialize, Serialize};

pub const DEFAULT_VOICE_DURATION_SECS: u32 = 120;
pub const MIN_VOICE_DURATION_SECS: u32 = 5;
pub const MAX_VOICE_DURATION_SECS: u32 = 300;
pub const DEFAULT_SILENCE_TIMEOUT_MS: u32 = 1500;
pub const MIN_SILENCE_TIMEOUT_MS: u32 = 500;
pub const MAX_SILENCE_TIMEOUT_MS: u32 = 5000;

fn default_true() -> bool {
    true
}

fn default_silence_timeout_ms() -> u32 {
    DEFAULT_SILENCE_TIMEOUT_MS
}

/// How the voice hotkey/button triggers recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceInputMode {
    /// Short tap toggles recording; holding past threshold acts as push-to-talk.
    #[default]
    Both,
    /// Press to start, press again to stop and transcribe.
    Toggle,
    /// Hold to record, release to stop and transcribe.
    Hold,
}

impl VoiceInputMode {
    pub const ALL: [VoiceInputMode; 3] = [Self::Both, Self::Toggle, Self::Hold];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Toggle => "toggle",
            Self::Hold => "hold",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "both" => Some(Self::Both),
            "toggle" => Some(Self::Toggle),
            "hold" => Some(Self::Hold),
            _ => None,
        }
    }
}

/// Preferred transport for speech-to-text requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceTransportMode {
    /// Prefer WebSocket streaming when the selected provider/model supports it,
    /// otherwise fall back to batch REST transcription.
    #[default]
    Auto,
    /// Require real-time WebSocket streaming.
    Streaming,
    /// Always upload recorded audio as a batch REST request.
    Batch,
}

impl VoiceTransportMode {
    pub const ALL: [VoiceTransportMode; 3] = [Self::Auto, Self::Streaming, Self::Batch];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Streaming => "streaming",
            Self::Batch => "batch",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "streaming" => Some(Self::Streaming),
            "batch" => Some(Self::Batch),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// Explicit `provider/model` route for STT; `None` selects automatically.
    pub model: Option<String>,
    /// Optional ISO-639-1 language hint (e.g. `"en"`, `"ru"`).
    pub language: Option<String>,
    pub input_mode: VoiceInputMode,
    pub transport: VoiceTransportMode,
    /// Send the transcribed text immediately as a user message when finished.
    pub auto_send: bool,
    /// Maximum single-recording length in seconds (`5..=300`).
    pub max_duration_secs: u32,
    /// Optional OS input device identifier; `None` uses the system default.
    pub device: Option<String>,
    /// Enable real-time high-pass + spectral noise suppression on captured PCM audio.
    #[serde(default = "default_true")]
    pub noise_suppression: bool,
    /// Continuous hands-free mode: auto-sends after trailing silence and resumes listening.
    #[serde(default)]
    pub live_mode: bool,
    /// Trailing silence duration in ms before Live mode finalizes and sends (`500..=5000`).
    #[serde(default = "default_silence_timeout_ms")]
    pub silence_timeout_ms: u32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            model: None,
            language: None,
            input_mode: VoiceInputMode::default(),
            transport: VoiceTransportMode::default(),
            auto_send: false,
            max_duration_secs: DEFAULT_VOICE_DURATION_SECS,
            device: None,
            noise_suppression: true,
            live_mode: false,
            silence_timeout_ms: DEFAULT_SILENCE_TIMEOUT_MS,
        }
    }
}
