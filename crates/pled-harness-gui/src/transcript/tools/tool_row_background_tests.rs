use pled_harness_types::{TaskOutcome, TaskStatus};

use super::*;

fn chip_for(outcome: Option<TaskOutcome>) -> (ChipTone, String) {
    let mut task = BackgroundTaskMeta::new("tsk_a84200000014");
    task.outcome = outcome;
    background_chip(&task)
}

fn ended(status: TaskStatus, exit_code: Option<i32>) -> Option<TaskOutcome> {
    Some(TaskOutcome {
        status,
        exit_code,
        timed_out: false,
    })
}

#[test]
fn the_chip_follows_the_task_not_the_recorded_status() {
    assert_eq!(
        chip_for(None),
        (ChipTone::Cyan, "task a84200000014 · running".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Completed, Some(0))),
        (ChipTone::Green, "task a84200000014 · exit 0".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Failed, Some(1))),
        (ChipTone::Red, "task a84200000014 · exit 1".to_owned())
    );
    assert_eq!(
        chip_for(ended(TaskStatus::Killed, None)),
        (ChipTone::Yellow, "task a84200000014 · killed".to_owned())
    );
}

fn tail(text: &str, cut: bool) -> Option<TaskTailState> {
    Some(TaskTailState::Loaded(TaskTail {
        text: text.to_owned(),
        cut,
    }))
}

fn meta(outcome: Option<TaskOutcome>, tail: Option<TaskTailState>) -> BackgroundTaskMeta {
    let mut task = BackgroundTaskMeta::new("tsk_a84200000014");
    task.outcome = outcome;
    task.tail = tail;
    task
}

#[test]
fn a_running_task_keeps_the_live_body_whatever_tail_it_has() {
    assert_eq!(background_body(&meta(None, None)), BackgroundBody::Live);
    assert_eq!(
        background_body(&meta(None, tail("half", false))),
        BackgroundBody::Live
    );
    let still = TaskOutcome {
        status: TaskStatus::Running,
        exit_code: None,
        timed_out: false,
    };
    assert_eq!(
        background_body(&meta(Some(still), None)),
        BackgroundBody::Live
    );
}

#[test]
fn an_ended_task_shows_its_outcome_and_waits_for_its_output() {
    assert_eq!(
        background_body(&meta(ended(TaskStatus::Completed, Some(0)), None)),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Loading,
        }
    );
}

#[test]
fn an_ended_task_shows_the_tail_it_printed() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Failed, Some(2)),
            tail("error: boom", true)
        )),
        BackgroundBody::Ended {
            outcome: "exit 2".to_owned(),
            output: EndedOutput::Text {
                text: "error: boom",
                cut: true
            },
        }
    );
}

#[test]
fn an_ended_task_that_printed_nothing_says_so() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Completed, Some(0)),
            tail(" \n", false)
        )),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Empty,
        }
    );
}

#[test]
fn an_unavailable_tail_does_not_spin_on_loading() {
    assert_eq!(
        background_body(&meta(
            ended(TaskStatus::Completed, Some(0)),
            Some(TaskTailState::Unavailable(Some(
                "task not found".to_owned()
            )))
        )),
        BackgroundBody::Ended {
            outcome: "exit 0".to_owned(),
            output: EndedOutput::Unavailable,
        }
    );
}

struct NestedBgOutputHarness {
    list_state: gpui::ListState,
    bg_scroll: ScrollHandle,
    task: BackgroundTaskMeta,
}

impl gpui::Render for NestedBgOutputHarness {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let task = self.task.clone();
        let bg_scroll = self.bg_scroll.clone();
        let _ = cx;
        div().size_full().child(
            gpui::list(self.list_state.clone(), move |ix, _window, cx| {
                if ix == 0 {
                    render_background_body(
                        &ElementId::from("test-bg"),
                        &task,
                        None,
                        bg_scroll.clone(),
                        cx,
                    )
                } else {
                    div().w_full().h(px(160.0)).into_any_element()
                }
            })
            .size_full(),
        )
    }
}

#[gpui::test]
fn scrolling_background_output_does_not_scroll_outer_list(cx: &mut gpui::TestAppContext) {
    use crate::theme::{Theme, ThemeMode};
    use gpui::{ListAlignment, ListState, ScrollDelta, ScrollEvent, point};

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));

    let long_output = (0..60)
        .map(|i| format!("line {i}: output from background task"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut task = BackgroundTaskMeta::new("tsk_scroll01");
    task.outcome = ended(TaskStatus::Completed, Some(0));
    task.tail = tail(&long_output, true);

    let list_state = ListState::new(6, ListAlignment::Top, px(200.0));
    let bg_scroll = ScrollHandle::new();

    let window = cx.add_window({
        let list_state = list_state.clone();
        let bg_scroll = bg_scroll.clone();
        move |_, _| NestedBgOutputHarness {
            list_state,
            bg_scroll,
            task,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();

    let inner_bounds = bg_scroll.bounds();
    assert!(
        bg_scroll.max_offset().y > px(0.0),
        "background output must overflow vertically (got {:?})",
        bg_scroll.max_offset().y
    );

    let pos = point(inner_bounds.center().x, inner_bounds.center().y);
    let mut cx_win = gpui::VisualTestContext::from_window(window.into(), cx);
    cx_win.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
        ..ScrollEvent::default()
    });
    cx_win.run_until_parked();

    assert!(
        bg_scroll.offset().y < px(0.0),
        "inner background output should scroll down (got {:?})",
        bg_scroll.offset().y
    );
    let top = list_state.logical_scroll_top();
    assert_eq!(top.item_ix, 0, "outer list item_ix must stay at 0");
    assert_eq!(
        top.offset_in_item,
        px(0.0),
        "outer list offset_in_item must stay at 0"
    );
}
