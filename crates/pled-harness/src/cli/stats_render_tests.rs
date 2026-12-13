use super::*;

#[test]
fn missing_or_corrupt_desktop_samples_are_not_zeroes() {
    let dir = tempfile::tempdir().unwrap();
    let gui = dir.path().join(GUI_RENDER_REPORT);
    let read = || read_frames(dir.path());
    assert_eq!(read(), None);
    let mut desktop = GuiRenderStats::default();
    desktop.frame.count = 42;
    std::fs::write(&gui, serde_json::to_vec(&desktop).unwrap()).unwrap();
    assert_eq!(read(), Some(desktop));
    std::fs::write(&gui, b"{").unwrap();
    assert_eq!(read(), None);
}
