//! Shared PCM16 capture types, resampling, and RMS meter helpers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use pled_harness_types::VOICE_SAMPLE_RATE;

/// An OS audio capture device exposed in the settings picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// One captured chunk of mono 16 kHz signed 16-bit little-endian PCM plus its RMS level.
#[derive(Clone, Debug)]
pub struct CaptureChunk {
    pub pcm16: Vec<u8>,
    pub level: f32,
}

/// Running capture thread guard. Stopping or dropping sets the stop flag and joins.
pub struct CaptureHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CaptureHandle {
    pub(crate) fn new(stop: Arc<AtomicBool>, thread: JoinHandle<()>) -> Self {
        Self {
            stop,
            thread: Some(thread),
        }
    }

    pub fn signal_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.signal_stop();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Normalized RMS energy in `0.0..=1.0` for mono signed 16-bit little-endian PCM.
pub fn pcm16_rms_level(pcm16: &[u8]) -> f32 {
    let mut sum_sq = 0.0f64;
    let mut count = 0usize;
    for &pair in pcm16.as_chunks::<2>().0 {
        let s = f64::from(i16::from_le_bytes(pair)) / 32768.0;
        sum_sq += s * s;
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    let rms = (sum_sq / count as f64).sqrt() as f32;
    // Scale speech energy (~0.02..0.25 RMS) smoothly into a lively bar height.
    (rms * 4.5).clamp(0.0, 1.0)
}

/// Mix interleaved `f32` samples to mono and linearly resample to 16 kHz PCM16 LE.
pub fn downsample_to_16k_mono_s16le(samples: &[f32], src_rate: u32, channels: u16) -> Vec<u8> {
    let ch = usize::from(channels.max(1));
    let frames = samples.len() / ch;
    if frames == 0 || src_rate == 0 {
        return Vec::new();
    }
    let mut mono = Vec::with_capacity(frames);
    for frame in samples.chunks_exact(ch) {
        let sum: f32 = frame.iter().copied().sum();
        mono.push((sum / ch as f32).clamp(-1.0, 1.0));
    }
    resample_mono_f32_to_16k_s16le(&mono, src_rate)
}

/// Mix interleaved `i16` samples to mono and linearly resample to 16 kHz PCM16 LE.
pub fn downsample_i16_to_16k_mono_s16le(samples: &[i16], src_rate: u32, channels: u16) -> Vec<u8> {
    let ch = usize::from(channels.max(1));
    let frames = samples.len() / ch;
    if frames == 0 || src_rate == 0 {
        return Vec::new();
    }
    if ch == 1 && src_rate == VOICE_SAMPLE_RATE {
        let mut out = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        return out;
    }
    let mut mono = Vec::with_capacity(frames);
    for frame in samples.chunks_exact(ch) {
        let sum: f32 = frame.iter().map(|&s| f32::from(s) / 32768.0).sum();
        mono.push((sum / ch as f32).clamp(-1.0, 1.0));
    }
    resample_mono_f32_to_16k_s16le(&mono, src_rate)
}

fn resample_mono_f32_to_16k_s16le(mono: &[f32], src_rate: u32) -> Vec<u8> {
    if mono.is_empty() || src_rate == 0 {
        return Vec::new();
    }
    if src_rate == VOICE_SAMPLE_RATE {
        let mut out = Vec::with_capacity(mono.len() * 2);
        for &s in mono {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        return out;
    }
    let ratio = f64::from(src_rate) / f64::from(VOICE_SAMPLE_RATE);
    let out_frames = ((mono.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames {
        let src_pos = (i as f64) * ratio;
        let idx = src_pos as usize;
        let frac = (src_pos - idx as f64) as f32;
        let s0 = mono[idx.min(mono.len() - 1)];
        let s1 = mono[(idx + 1).min(mono.len() - 1)];
        let s = (s0 + (s1 - s0) * frac).clamp(-1.0, 1.0);
        let v = (s * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod audio_tests;
