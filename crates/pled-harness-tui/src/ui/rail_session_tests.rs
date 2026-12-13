use std::path::PathBuf;

use pled_harness_render::Glyphs;
use pled_harness_types::state::{ProgressSource, TaskProgress, TaskStatus};
use pled_harness_types::{AgentId, SessionId, TaskId, TaskInfo};

use super::running_tail;

fn task(progress: Option<TaskProgress>) -> TaskInfo {
    TaskInfo {
        id: TaskId::new("t1"),
        session: SessionId::new("ses_1"),
        owner: AgentId::main(),
        label: "scp model".into(),
        command: "scp model host:".into(),
        cwd: PathBuf::from("/repo"),
        status: TaskStatus::Running,
        backgrounded: true,
        exit_code: None,
        started_at_ms: 0,
        ended_at_ms: None,
        progress,
        warnings: 0,
        errors: 0,
        output_path: PathBuf::from("/tmp/t1.log"),
        output_bytes: 0,
        acked: false,
        timed_out: false,
    }
}

fn progress(percent: Option<f32>, message: Option<&str>, source: ProgressSource) -> TaskProgress {
    TaskProgress {
        current: None,
        total: None,
        percent,
        message: message.map(str::to_owned),
        source,
        updated_at_ms: 0,
    }
}

#[test]
fn a_known_percent_gets_a_block_bar_when_there_is_room() {
    let glyphs = Glyphs::new(false);
    let task = task(Some(progress(Some(45.0), None, ProgressSource::Parsed)));
    assert_eq!(running_tail(&task, "3m".into(), 40, &glyphs), "▰▰▰▱▱ 45%");
    let ascii = Glyphs::new(true);
    assert_eq!(running_tail(&task, "3m".into(), 40, &ascii), "###-- 45%");
}

#[test]
fn a_narrow_rail_keeps_the_bare_percent() {
    let task = task(Some(progress(Some(60.0), None, ProgressSource::Parsed)));
    assert_eq!(
        running_tail(&task, "3m".into(), 20, &Glyphs::new(false)),
        "60%"
    );
}

#[test]
fn a_measured_rate_is_text_at_any_width() {
    let task = task(Some(progress(
        None,
        Some("≈ 42 MB/s"),
        ProgressSource::Measured,
    )));
    for width in [20, 60] {
        assert_eq!(
            running_tail(&task, "3m".into(), width, &Glyphs::new(false)),
            "≈ 42 MB/s"
        );
    }
}

#[test]
fn no_progress_shows_the_duration() {
    assert_eq!(
        running_tail(&task(None), "3m".into(), 40, &Glyphs::new(false)),
        "3m"
    );
}
