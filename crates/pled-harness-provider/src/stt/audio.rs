//! PCM16 audio helpers shared by STT transports (WAV framing and resampling).

/// Wrap little-endian mono signed 16-bit PCM bytes in a standard 44-byte RIFF/WAVE header.
pub fn encode_wav_pcm16(pcm16: &[u8], sample_rate: u32) -> Vec<u8> {
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * u32::from(block_align);
    let data_len = u32::try_from(pcm16.len()).unwrap_or(u32::MAX);
    let riff_len = 36u32.saturating_add(data_len);

    let mut out = Vec::with_capacity(44 + pcm16.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // AudioFormat = PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm16);
    out
}

/// Linearly upsample mono little-endian PCM16 from 16 kHz to 24 kHz (ratio 3:2).
pub fn resample_pcm16_16k_to_24k(pcm16: &[u8]) -> Vec<u8> {
    let samples: Vec<i16> = pcm16
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect();
    if samples.is_empty() {
        return Vec::new();
    }
    let out_len = (samples.len() * 3).div_ceil(2);
    let mut out = Vec::with_capacity(out_len * 2);
    for i in 0..out_len {
        let src_pos = (i as f64) * (2.0 / 3.0);
        let idx = src_pos as usize;
        let frac = src_pos - idx as f64;
        let s0 = f64::from(samples[idx.min(samples.len() - 1)]);
        let s1 = f64::from(samples[(idx + 1).min(samples.len() - 1)]);
        let val = (s0 + (s1 - s0) * frac)
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        out.extend_from_slice(&val.to_le_bytes());
    }
    out
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod audio_tests;
