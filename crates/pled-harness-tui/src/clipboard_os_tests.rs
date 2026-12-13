use super::*;

#[test]
fn the_raw_pixel_cap_admits_an_8k_screenshot() {
    // 7680 x 4320 x 4 bytes.
    const { assert!(7680 * 4320 * 4 <= MAX_RGBA_BYTES) };
}

/// Windows reads the real clipboard, so only the off-Windows contract is
/// checkable here: no helper, no text, no image.
#[cfg(not(windows))]
#[test]
fn off_windows_the_os_clipboard_reports_empty() {
    assert_eq!(read_text(), None);
    assert_eq!(read_png(), None);
}
