use gpui::TestAppContext;
use pled_harness_types::ImageRef;

use super::*;
use crate::app::theme_mode_for_config;
use crate::theme::Theme;
use crate::transcript::model::{TimelineEntry, TimelineKey};
use crate::transcript::tools::{ToolCallRow, ToolGroup, ToolRowStatus};

fn image(name: &str) -> ImageRef {
    ImageRef {
        hash: name.repeat(64).chars().take(64).collect(),
        mime: "image/png".to_owned(),
        width: Some(10),
        height: Some(10),
        name: Some(name.to_owned()),
    }
}

fn row_with(id: &str, images: Vec<ImageRef>) -> ToolCallRow {
    let mut row = ToolCallRow::new(id, "read", ToolRowStatus::Ok).summary("report.pdf");
    row.images = images;
    row
}

#[gpui::test]
fn open_is_offered_only_for_files_on_this_computer(cx: &mut TestAppContext) {
    cx.update(|cx| {
        Theme::init(
            theme_mode_for_config(&pled_harness_types::Config::default()),
            cx,
        )
    });
    let view = cx.add_window(|_, cx| TranscriptView::new(cx));
    for remote in [false, true] {
        let offered = view
            .update(cx, |view, _, cx| {
                view.remote = remote;
                view.tool_extras(0, cx).on_open_file.is_some()
            })
            .expect("view");
        assert_eq!(offered, !remote);
    }
}

#[gpui::test]
fn a_call_image_is_found_in_a_row_and_in_a_group(cx: &mut TestAppContext) {
    cx.update(|cx| {
        Theme::init(
            theme_mode_for_config(&pled_harness_types::Config::default()),
            cx,
        )
    });
    let view = cx.add_window(|_, cx| TranscriptView::new(cx));
    view.update(cx, |view, _, _| {
        view.entries = vec![
            TimelineEntry::new(
                TimelineKey::Tool(1),
                0,
                TimelineEntryKind::Tool {
                    cell_id: 1,
                    call_id: None,
                    row: Box::new(row_with("single", vec![image("a"), image("b")])),
                },
            ),
            TimelineEntry::new(
                TimelineKey::ToolGroup(2),
                0,
                TimelineEntryKind::ToolGroup {
                    first_cell_id: 2,
                    group: ToolGroup::from_items(vec![
                        row_with("first", Vec::new()),
                        row_with("second", vec![image("c")]),
                    ]),
                },
            ),
        ];
        assert_eq!(view.tool_image("single", 1), Some(image("b")));
        assert_eq!(view.tool_image("second", 0), Some(image("c")));
        assert_eq!(view.tool_image("second", 1), None);
        assert_eq!(view.tool_image("first", 0), None);
        assert_eq!(view.tool_image("missing", 0), None);
    })
    .expect("view");
}
