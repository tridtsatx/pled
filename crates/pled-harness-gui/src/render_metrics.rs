//! Opt-in desktop CPU timings. A last, absolutely positioned sibling marks the end of
//! the panel's prepaint and paint passes. No animation requests or GPU estimates.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, Global, Window, canvas, div, prelude::*};
use pled_harness_types::{GUI_RENDER_REPORT, GuiRenderStats, LatencyHist, now_ms};

#[derive(Default)]
pub(super) struct Metrics {
    frame: LatencyHist,
    layout: LatencyHist,
    paint: LatencyHist,
}

impl Global for Metrics {}

pub(super) fn install(state_dir: &Path, cx: &mut App) {
    if !matches!(
        std::env::var("PLED_FRAME_METRICS").as_deref(),
        Ok("1" | "true")
    ) {
        return;
    }
    let dir = state_dir.to_owned();
    cx.set_global(Metrics::default());
    cx.on_app_quit(move |cx| {
        if let Err(error) = cx.global::<Metrics>().write(&dir) {
            log::debug!("GUI frame metrics: report not written: {error}");
        }
        std::future::ready(())
    })
    .detach();
}

impl Metrics {
    fn record(&self, layout: Duration, frame: Duration) {
        self.frame.record_duration(frame);
        self.layout.record_duration(layout);
        self.paint.record_duration(frame - layout);
    }

    fn write(&self, dir: &Path) -> io::Result<()> {
        let stats = GuiRenderStats {
            sampled_at_ms: now_ms(),
            frame: self.frame.snapshot(),
            layout: self.layout.snapshot(),
            paint: self.paint.snapshot(),
        };
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        std::io::Write::write_all(&mut file, &serde_json::to_vec(&stats)?)?;
        file.persist(dir.join(GUI_RENDER_REPORT))?;
        Ok(())
    }
}

pub(super) struct MeasuredPanel<V: Render + 'static>(pub(super) Entity<V>);

impl<V: Render + 'static> Render for MeasuredPanel<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        div().size_full().child(self.0.clone()).child(
            canvas(
                move |_, _, _| start.elapsed(),
                move |_, layout, _, cx| cx.global::<Metrics>().record(layout, start.elapsed()),
            )
            .absolute()
            .size_full(),
        )
    }
}

#[cfg(test)]
#[path = "render_metrics_tests.rs"]
mod tests;
