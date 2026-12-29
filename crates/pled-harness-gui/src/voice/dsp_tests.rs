use std::f32::consts::PI;

use super::NoiseSuppressor;

fn rms_pcm16(pcm: &[u8]) -> f32 {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for &pair in pcm.as_chunks::<2>().0 {
        let v = f64::from(i16::from_le_bytes(pair)) / 32768.0;
        sum += v * v;
        n += 1;
    }
    if n == 0 {
        0.0
    } else {
        (sum / n as f64).sqrt() as f32
    }
}

fn encode_samples(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

fn pseudo_noise(len: usize, amp: f32) -> Vec<f32> {
    let mut state = 0x1234_5678_9abc_def0u64;
    (0..len)
        .map(|_| {
            // Simple deterministic xorshift64*.
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let r = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 / (1u64 << 24) as f32;
            (r * 2.0 - 1.0) * amp
        })
        .collect()
}

#[test]
fn attenuates_stationary_broadband_noise_and_preserves_speech_tone() {
    let mut ns = NoiseSuppressor::new();
    let sample_rate = 16_000.0;
    let chunk_len = 1600;

    // Warm up noise floor with 0.6s of stationary broadband noise.
    let mut last_noise_rms_in = 0.0f32;
    let mut last_noise_rms_out = 0.0f32;
    let noise = pseudo_noise(chunk_len * 8, 0.05);
    for c in noise.chunks_exact(chunk_len) {
        let mut bytes = encode_samples(c);
        last_noise_rms_in = rms_pcm16(&bytes);
        ns.process_pcm16_in_place(&mut bytes);
        last_noise_rms_out = rms_pcm16(&bytes);
    }
    let noise_atten_db = 20.0 * (last_noise_rms_in / last_noise_rms_out.max(1e-6)).log10();
    assert!(
        noise_atten_db >= 10.0,
        "expected >= 10 dB noise attenuation, got {noise_atten_db:.1} dB"
    );

    // Feed 1 kHz speech-band tone over the same low noise floor.
    let mut tone_out_rms = 0.0f32;
    for blk in 0..4 {
        let samples: Vec<f32> = (0..chunk_len)
            .map(|i| {
                let t = (blk * chunk_len + i) as f32 / sample_rate;
                0.25 * (2.0 * PI * 1000.0 * t).sin() + noise[i] * 0.2
            })
            .collect();
        let mut bytes = encode_samples(&samples);
        ns.process_pcm16_in_place(&mut bytes);
        tone_out_rms = rms_pcm16(&bytes);
    }
    assert!(
        tone_out_rms > 0.12,
        "expected 1 kHz tone to be preserved, got rms {tone_out_rms:.3}"
    );
}

#[test]
fn attenuates_dc_and_low_frequency_hum() {
    let mut ns = NoiseSuppressor::new();
    let sample_rate = 16_000.0;
    let chunk_len = 1600;
    let mut last_out = 0.0f32;
    for blk in 0..6 {
        let samples: Vec<f32> = (0..chunk_len)
            .map(|i| {
                let t = (blk * chunk_len + i) as f32 / sample_rate;
                0.15 + 0.20 * (2.0 * PI * 50.0 * t).sin()
            })
            .collect();
        let mut bytes = encode_samples(&samples);
        ns.process_pcm16_in_place(&mut bytes);
        last_out = rms_pcm16(&bytes);
    }
    assert!(
        last_out < 0.05,
        "expected DC + 50 Hz hum to be strongly attenuated, got rms {last_out:.3}"
    );
}
