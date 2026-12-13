use super::*;

#[test]
fn frame_reports_do_not_mask_each_other_or_turn_missing_samples_into_zeroes() {
    let dir = tempfile::tempdir().unwrap();
    let gui = dir.path().join(GUI_RENDER_REPORT);
    let tui = dir.path().join("render-metrics.json");
    let read = || read_frames(dir.path());
    assert_eq!(read(), (None, None));
    let mut desktop = GuiRenderStats::default();
    desktop.frame.count = 42;
    std::fs::write(&gui, serde_json::to_vec(&desktop).unwrap()).unwrap();
    assert_eq!(read(), (None, Some(desktop)));
    let terminal = RenderStats {
        draws: 7,
        ..Default::default()
    };
    std::fs::write(tui, serde_json::to_vec(&terminal).unwrap()).unwrap();
    assert_eq!(read(), (Some(terminal.clone()), Some(desktop)));
    std::fs::write(&gui, b"{").unwrap();
    assert_eq!(read(), (Some(terminal), None));
}
