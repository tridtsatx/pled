//! Adaptive energy + speech-band (300–3400 Hz) Voice Activity Detector for Live mode.

use std::f32::consts::PI;

const SAMPLE_RATE: f32 = 16_000.0;
const MIN_FLOOR_RMS: f32 = 0.004;
const SPEECH_SNR_MULT: f32 = 3.0;
const ABSOLUTE_SPEECH_RMS: f32 = 0.018;
const SPEECH_START_MS: u32 = 140;
const MIN_SILENCE_MS: u32 = 500;
const MAX_SILENCE_MS: u32 = 5_000;

/// Current state emitted by [`VoiceActivityDetector::push_pcm16`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VadState {
    WaitingForSpeech,
    Speaking,
    TrailingSilence { progress: f32 },
    EndOfUtterance,
}

/// Output of one VAD frame update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VadOutput {
    pub state: VadState,
    pub speech_detected: bool,
    /// `0.0..=1.0` fill while in trailing silence before auto-send fires.
    pub silence_progress: f32,
}

/// Simple second-order bandpass resonator approximating 300–3400 Hz speech band via
/// cascaded HPF (~300 Hz) and LPF (~3400 Hz) one-pole filters.
#[derive(Clone, Debug)]
struct SpeechBandFilter {
    hp_alpha: f32,
    hp_prev_in: f32,
    hp_prev_out: f32,
    lp_alpha: f32,
    lp_prev_out: f32,
}

impl SpeechBandFilter {
    fn new(sample_rate: f32) -> Self {
        let dt = 1.0 / sample_rate;
        let rc_hp = 1.0 / (2.0 * PI * 300.0);
        let rc_lp = 1.0 / (2.0 * PI * 3400.0);
        Self {
            hp_alpha: rc_hp / (rc_hp + dt),
            hp_prev_in: 0.0,
            hp_prev_out: 0.0,
            lp_alpha: dt / (rc_lp + dt),
            lp_prev_out: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let hp = self.hp_alpha * (self.hp_prev_out + x - self.hp_prev_in);
        self.hp_prev_in = x;
        self.hp_prev_out = hp;
        let lp = self.lp_prev_out + self.lp_alpha * (hp - self.lp_prev_out);
        self.lp_prev_out = lp;
        lp
    }
}

/// Adaptive speech-activity tracker that detects utterance end after `silence_timeout_ms`.
pub struct VoiceActivityDetector {
    filter: SpeechBandFilter,
    noise_floor: f32,
    speech_ms: u32,
    silence_ms: u32,
    silence_timeout_ms: u32,
    in_speech: bool,
}

impl VoiceActivityDetector {
    pub fn new(silence_timeout_ms: u32) -> Self {
        Self {
            filter: SpeechBandFilter::new(SAMPLE_RATE),
            noise_floor: MIN_FLOOR_RMS,
            speech_ms: 0,
            silence_ms: 0,
            silence_timeout_ms: silence_timeout_ms.clamp(MIN_SILENCE_MS, MAX_SILENCE_MS),
            in_speech: false,
        }
    }

    pub fn set_silence_timeout_ms(&mut self, ms: u32) {
        self.silence_timeout_ms = ms.clamp(MIN_SILENCE_MS, MAX_SILENCE_MS);
    }

    pub fn reset(&mut self) {
        self.speech_ms = 0;
        self.silence_ms = 0;
        self.in_speech = false;
    }

    /// Feeds a chunk of mono 16 kHz signed 16-bit LE PCM and updates utterance state.
    pub fn push_pcm16(&mut self, pcm16: &[u8]) -> VadOutput {
        let samples = pcm16.len() / 2;
        if samples == 0 {
            return VadOutput {
                state: if self.in_speech {
                    VadState::Speaking
                } else {
                    VadState::WaitingForSpeech
                },
                speech_detected: false,
                silence_progress: 0.0,
            };
        }
        let mut band_sq = 0.0f64;
        for &pair in pcm16.as_chunks::<2>().0 {
            let x = f32::from(i16::from_le_bytes(pair)) / 32768.0;
            let b = self.filter.process(x);
            band_sq += f64::from(b) * f64::from(b);
        }
        let band_rms = (band_sq / samples as f64).sqrt() as f32;
        let chunk_ms = ((samples as f32 / SAMPLE_RATE) * 1000.0).round() as u32;

        let threshold = (self.noise_floor * SPEECH_SNR_MULT).max(ABSOLUTE_SPEECH_RMS);
        let is_speech = band_rms >= threshold;

        if !self.in_speech {
            if is_speech {
                self.speech_ms = self.speech_ms.saturating_add(chunk_ms);
                if self.speech_ms >= SPEECH_START_MS {
                    self.in_speech = true;
                    self.silence_ms = 0;
                    return VadOutput {
                        state: VadState::Speaking,
                        speech_detected: true,
                        silence_progress: 0.0,
                    };
                }
            } else {
                self.speech_ms = 0;
                // Track quiet ambient floor smoothly while waiting for speech.
                self.noise_floor =
                    (0.92 * self.noise_floor + 0.08 * band_rms).clamp(MIN_FLOOR_RMS, 0.08);
            }
            return VadOutput {
                state: VadState::WaitingForSpeech,
                speech_detected: is_speech,
                silence_progress: 0.0,
            };
        }

        if is_speech {
            self.silence_ms = 0;
            return VadOutput {
                state: VadState::Speaking,
                speech_detected: true,
                silence_progress: 0.0,
            };
        }

        self.silence_ms = self.silence_ms.saturating_add(chunk_ms);
        let progress = (self.silence_ms as f32 / self.silence_timeout_ms as f32).clamp(0.0, 1.0);
        if self.silence_ms >= self.silence_timeout_ms {
            self.reset();
            VadOutput {
                state: VadState::EndOfUtterance,
                speech_detected: false,
                silence_progress: 1.0,
            }
        } else {
            VadOutput {
                state: VadState::TrailingSilence { progress },
                speech_detected: false,
                silence_progress: progress,
            }
        }
    }
}

#[cfg(test)]
#[path = "vad_tests.rs"]
mod vad_tests;
