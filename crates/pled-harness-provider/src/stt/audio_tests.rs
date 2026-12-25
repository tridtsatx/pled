use super::*;

#[test]
fn wav_header_matches_pcm16_mono_contract() {
    let pcm = vec![0u8, 1u8, 255u8, 127u8];
    let wav = encode_wav_pcm16(&pcm, 16_000);
    assert_eq!(wav.len(), 48);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]), 40);
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1); // PCM
    assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1); // mono
    assert_eq!(
        u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
        16_000
    );
    assert_eq!(
        u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]),
        32_000
    );
    assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
    assert_eq!(&wav[36..40], b"data");
    assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 4);
    assert_eq!(&wav[44..], &pcm[..]);
}

#[test]
fn resample_16k_to_24k_scales_length_and_preserves_constant_signal() {
    let mut input = Vec::new();
    for _ in 0..100 {
        input.extend_from_slice(&1234i16.to_le_bytes());
    }
    let out = resample_pcm16_16k_to_24k(&input);
    assert_eq!(out.len(), 300); // 150 samples * 2 bytes
    for &chunk in out.as_chunks::<2>().0 {
        assert_eq!(i16::from_le_bytes(chunk), 1234);
    }
    assert!(resample_pcm16_16k_to_24k(&[]).is_empty());
}
