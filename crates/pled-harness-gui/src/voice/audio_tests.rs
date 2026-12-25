use super::*;

#[test]
fn rms_level_is_zero_for_silence_and_bounded_for_loud_signal() {
    assert_eq!(pcm16_rms_level(&[]), 0.0);
    assert_eq!(pcm16_rms_level(&vec![0u8; 320]), 0.0);

    let mut loud = Vec::new();
    for _ in 0..160 {
        loud.extend_from_slice(&i16::MAX.to_le_bytes());
    }
    assert_eq!(pcm16_rms_level(&loud), 1.0);
}

#[test]
fn downsample_48k_stereo_to_16k_mono_produces_expected_byte_len() {
    // 480 stereo frames at 48 kHz = 10 ms -> 160 mono frames at 16 kHz = 320 bytes.
    let stereo: Vec<f32> = vec![0.5; 480 * 2];
    let pcm = downsample_to_16k_mono_s16le(&stereo, 48_000, 2);
    assert_eq!(pcm.len(), 320);
    let first = i16::from_le_bytes([pcm[0], pcm[1]]);
    assert!((first - 16_384).abs() <= 2, "got {first}");
}

#[test]
fn downsample_i16_passthrough_at_16k_mono() {
    let input = vec![100i16, -200i16, 300i16];
    let out = downsample_i16_to_16k_mono_s16le(&input, 16_000, 1);
    assert_eq!(out.len(), 6);
    assert_eq!(i16::from_le_bytes([out[0], out[1]]), 100);
    assert_eq!(i16::from_le_bytes([out[2], out[3]]), -200);
    assert_eq!(i16::from_le_bytes([out[4], out[5]]), 300);
}
