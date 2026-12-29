//! `[voice]` rows of the settings registry: STT route, language hint, input trigger,
//! transport preference, auto-send, max duration and audio input device.

use pled_harness_types::{
    Config, DEFAULT_SILENCE_TIMEOUT_MS, DEFAULT_VOICE_DURATION_SECS, MAX_SILENCE_TIMEOUT_MS,
    MAX_VOICE_DURATION_SECS, MIN_SILENCE_TIMEOUT_MS, MIN_VOICE_DURATION_SECS, VoiceInputMode,
    VoiceTransportMode,
};

use super::{ApplyMode, SettingEntry, SettingKind};

const INPUT_MODE_OPTIONS: &[&str] = &["both", "toggle", "hold"];
const TRANSPORT_OPTIONS: &[&str] = &["auto", "streaming", "batch"];
const DEFAULT_MAX_DURATION_STR: &str = "120";
const DEFAULT_SILENCE_TIMEOUT_STR: &str = "1500";

/// Every voice row, in registry order.
pub(super) const ENTRIES: [SettingEntry; 10] = [
    SettingEntry {
        dotted_key: "voice.model",
        label: "Voice Model",
        description: "Provider/model route used for speech-to-text; empty chooses automatically",
        section: "voice",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.language",
        label: "Voice Language",
        description: "Optional ISO-639-1 language hint for transcription (e.g. en, ru); empty auto-detects",
        section: "voice",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.input_mode",
        label: "Voice Input Mode",
        description: "How the voice button and hotkey behave: both (tap toggles, hold pushes to talk), toggle, or hold",
        section: "voice",
        default_value: "both",
        kind: SettingKind::Enum {
            options: INPUT_MODE_OPTIONS,
        },
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.transport",
        label: "Voice Transport",
        description: "Preferred STT transport: auto (stream when supported, else batch), streaming (WebSocket), or batch (REST)",
        section: "voice",
        default_value: "auto",
        kind: SettingKind::Enum {
            options: TRANSPORT_OPTIONS,
        },
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.auto_send",
        label: "Auto-Send Transcript",
        description: "Send the finalized transcript immediately as a user message instead of leaving it in the composer",
        section: "voice",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.max_duration_secs",
        label: "Max Recording Seconds",
        description: "Maximum length of a single voice recording in seconds before finishing automatically",
        section: "voice",
        default_value: DEFAULT_MAX_DURATION_STR,
        kind: SettingKind::Integer {
            min: MIN_VOICE_DURATION_SECS as i64,
            max: MAX_VOICE_DURATION_SECS as i64,
        },
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.device",
        label: "Microphone Device",
        description: "Audio input device id or name; empty uses the system default microphone",
        section: "voice",
        default_value: "",
        kind: SettingKind::String,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.noise_suppression",
        label: "Noise Suppression",
        description: "Filter background hum and stationary noise from microphone audio before transcription",
        section: "voice",
        default_value: "true",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.live_mode",
        label: "Live Voice Mode",
        description: "Continuous hands-free mode: automatically sends when you stop speaking and keeps listening",
        section: "voice",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::Immediate,
    },
    SettingEntry {
        dotted_key: "voice.silence_timeout_ms",
        label: "Live Silence Timeout (ms)",
        description: "Pause length in milliseconds before Live mode finishes and sends the utterance",
        section: "voice",
        default_value: DEFAULT_SILENCE_TIMEOUT_STR,
        kind: SettingKind::Integer {
            min: MIN_SILENCE_TIMEOUT_MS as i64,
            max: MAX_SILENCE_TIMEOUT_MS as i64,
        },
        apply: ApplyMode::Immediate,
    },
];

/// The current value of a voice row, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    match dotted_key {
        "voice.model" => Some(config.voice.model.clone().unwrap_or_default()),
        "voice.language" => Some(config.voice.language.clone().unwrap_or_default()),
        "voice.input_mode" => Some(config.voice.input_mode.as_str().to_string()),
        "voice.transport" => Some(config.voice.transport.as_str().to_string()),
        "voice.auto_send" => Some(config.voice.auto_send.to_string()),
        "voice.max_duration_secs" => Some(config.voice.max_duration_secs.to_string()),
        "voice.device" => Some(config.voice.device.clone().unwrap_or_default()),
        "voice.noise_suppression" => Some(config.voice.noise_suppression.to_string()),
        "voice.live_mode" => Some(config.voice.live_mode.to_string()),
        "voice.silence_timeout_ms" => Some(config.voice.silence_timeout_ms.to_string()),
        _ => None,
    }
}

/// Apply `value` when `dotted_key` is a voice row; `false` for any other key.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    match (dotted_key, value) {
        ("voice.model", toml::Value::String(s)) => {
            let trimmed = s.trim();
            config.voice.model = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        ("voice.language", toml::Value::String(s)) => {
            let trimmed = s.trim();
            config.voice.language = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        ("voice.input_mode", toml::Value::String(s)) => {
            if let Some(mode) = VoiceInputMode::parse(s) {
                config.voice.input_mode = mode;
            }
        }
        ("voice.transport", toml::Value::String(s)) => {
            if let Some(transport) = VoiceTransportMode::parse(s) {
                config.voice.transport = transport;
            }
        }
        ("voice.auto_send", toml::Value::Boolean(b)) => {
            config.voice.auto_send = *b;
        }
        ("voice.max_duration_secs", toml::Value::Integer(n)) => {
            config.voice.max_duration_secs = (*n).clamp(
                MIN_VOICE_DURATION_SECS as i64,
                MAX_VOICE_DURATION_SECS as i64,
            ) as u32;
        }
        ("voice.device", toml::Value::String(s)) => {
            let trimmed = s.trim();
            config.voice.device = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        ("voice.noise_suppression", toml::Value::Boolean(b)) => {
            config.voice.noise_suppression = *b;
        }
        ("voice.live_mode", toml::Value::Boolean(b)) => {
            config.voice.live_mode = *b;
        }
        ("voice.silence_timeout_ms", toml::Value::Integer(n)) => {
            config.voice.silence_timeout_ms =
                (*n).clamp(MIN_SILENCE_TIMEOUT_MS as i64, MAX_SILENCE_TIMEOUT_MS as i64) as u32;
        }
        (key, _) => return ENTRIES.iter().any(|e| e.dotted_key == key),
    }
    let _ = (DEFAULT_VOICE_DURATION_SECS, DEFAULT_SILENCE_TIMEOUT_MS);
    true
}

#[cfg(test)]
#[path = "registry_voice_tests.rs"]
mod registry_voice_tests;
