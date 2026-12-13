use std::time::Duration;

use super::*;

#[test]
fn a_measured_run_replaces_only_the_gui_report() {
    let dir = tempfile::tempdir().unwrap();
    let tui = dir.path().join("render-metrics.json");
    std::fs::write(&tui, b"terminal reading").unwrap();
    let path = dir.path().join(GUI_RENDER_REPORT);
    let metrics = Metrics::default();
    metrics.record(Duration::from_micros(15), Duration::from_micros(24));
    metrics.record(Duration::from_micros(20), Duration::from_micros(30));
    metrics.write(dir.path()).unwrap();
    let read = || serde_json::from_slice::<GuiRenderStats>(&std::fs::read(&path).unwrap()).unwrap();
    let report = read();
    assert_eq!(report.frame.count, 2);
    assert_eq!(report.frame.total_micros, 54);
    assert_eq!(report.layout.total_micros, 35);
    assert_eq!(report.paint.total_micros, 19);
    assert!(report.sampled_at_ms > 0);
    assert!(std::fs::metadata(&path).unwrap().len() < 4096);
    Metrics::default().write(dir.path()).unwrap();
    assert_eq!(read().frame.count, 0);
    assert_eq!(std::fs::read(tui).unwrap(), b"terminal reading");
}

#[gpui::test]
fn a_draw_records_one_frame_without_requesting_another(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, cx| {
        cx.set_global(Metrics::default());
        let panel = cx.new(|_| gpui::EmptyView);
        MeasuredPanel(panel)
    });
    cx.run_until_parked();
    let before = cx.read(|cx| cx.global::<Metrics>().frame.snapshot().count);
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let metrics = cx.global::<Metrics>();
        assert_eq!(metrics.frame.snapshot().count, before + 1);
        assert_eq!(metrics.paint.snapshot().count, before + 1);
        assert_eq!(metrics.layout.snapshot().count, before + 1);
    });
}
