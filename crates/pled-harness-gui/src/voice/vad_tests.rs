use std::f32::consts::PI;

use super::{VadState, VoiceActivityDetector};

fn tone_chunk(freq_hz: f32, amp: f32, frames: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / 16_000.0;
        let q = ((amp * (2.0 * PI * freq_hz * t).sin()).clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

fn silence_chunk(amp: f32, frames: usize) -> Vec<u8> {
    tone_chunk(1000.0, amp, frames)
}

#[test]
fn speech_then_silence_fires_end_of_utterance() {
    let mut vad = VoiceActivityDetector::new(1000);
    let speech = tone_chunk(900.0, 0.15, 1600); // 100ms
    let quiet = silence_chunk(0.001, 1600); // 100ms

    // 200ms of speech activates Speaking.
    let _ = vad.push_pcm16(&speech);
    let out = vad.push_pcm16(&speech);
    assert_eq!(out.state, VadState::Speaking);

    // 900ms of silence should still be TrailingSilence.
    for _ in 0..9 {
        let out = vad.push_pcm16(&quiet);
        assert!(matches!(out.state, VadState::TrailingSilence { .. }));
        assert!(out.silence_progress > 0.0 && out.silence_progress < 1.0);
    }

    // 1000ms triggers EndOfUtterance.
    let out = vad.push_pcm16(&quiet);
    assert_eq!(out.state, VadState::EndOfUtterance);
    assert_eq!(out.silence_progress, 1.0);
}

#[test]
fn brief_pause_resumes_speaking_without_ending() {
    let mut vad = VoiceActivityDetector::new(1000);
    let speech = tone_chunk(900.0, 0.15, 1600);
    let quiet = silence_chunk(0.001, 1600);

    vad.push_pcm16(&speech);
    assert_eq!(vad.push_pcm16(&speech).state, VadState::Speaking);

    for _ in 0..4 {
        assert!(matches!(
            vad.push_pcm16(&quiet).state,
            VadState::TrailingSilence { .. }
        ));
    }
    let resumed = vad.push_pcm16(&speech);
    assert_eq!(resumed.state, VadState::Speaking);
    assert_eq!(resumed.silence_progress, 0.0);
}

#[test]
fn steady_background_noise_does_not_trigger_speech() {
    let mut vad = VoiceActivityDetector::new(800);
    let hum = tone_chunk(1000.0, 0.01, 1600);
    for _ in 0..20 {
        assert_eq!(vad.push_pcm16(&hum).state, VadState::WaitingForSpeech);
    }
}
