use super::*;

#[test]
fn test_encode_sixel_dcs_framing() {
    // 2x1 pixels: red, green.
    let rgba = [255u8, 0, 0, 255, 0, 255, 0, 255];
    let esc = encode_sixel_rgba(&rgba, 2, 1).expect("encode failed");
    assert!(esc.starts_with("\x1bP"), "missing DCS header: {esc:?}");
    assert!(esc.contains('q'), "missing sixel introducer 'q': {esc:?}");
    assert!(esc.ends_with("\x1b\\"), "missing ST trailer: {esc:?}");
    // Non-empty payload between header and trailer.
    assert!(esc.len() > "\x1bPq\x1b\\".len());
}

#[test]
fn test_encode_sixel_rejects_bad_input() {
    // Zero dimensions are rejected.
    assert!(encode_sixel_rgba(&[], 0, 0).is_err());
    // Buffer smaller than width*height*4 is rejected.
    let rgba = [0u8; 4];
    assert!(encode_sixel_rgba(&rgba, 2, 1).is_err());
}
