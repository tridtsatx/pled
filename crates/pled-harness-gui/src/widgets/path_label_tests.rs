use std::cell::Cell;
use std::rc::Rc;

use gpui::{Context, IntoElement, Pixels, Render, TestAppContext, Window, canvas, div, px};

use super::*;
use crate::theme::{Theme, ThemeMode};

#[test]
fn a_path_splits_after_its_last_separator() {
    assert_eq!(
        split_path("crates/core/src/turn/external.rs"),
        ("crates/core/src/turn/", "external.rs")
    );
    assert_eq!(split_path("main.rs"), ("", "main.rs"));
    assert_eq!(split_path("src/"), ("", "src/"), "a folder is all name");
    assert_eq!(split_path("/a.rs"), ("/", "a.rs"));
    assert_eq!(split_path(r"C:\proj\a.rs"), (r"C:\proj\", "a.rs"));
    assert_eq!(split_path(""), ("", ""));
}

const COLUMN: f32 = 200.0;

/// A path much wider than its column, with a one-pixel probe right after it: where the
/// probe lands is where the row ended.
struct Narrow {
    probe_x: Rc<Cell<Pixels>>,
}

impl Render for Narrow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let probe_x = self.probe_x.clone();
        let color = gpui::black();
        div()
            .w(px(COLUMN))
            .flex()
            .flex_row()
            .font_family("monospace")
            .text_size(px(12.0))
            .child(path_label(
                "crates/pled-harness-core/src/turn/external_usage_accounting.rs",
                color,
                color,
            ))
            .child(
                canvas(
                    move |bounds, _, _| probe_x.set(bounds.origin.x),
                    |_, _, _, _| {},
                )
                .w(px(1.0))
                .h(px(1.0))
                .flex_shrink_0(),
            )
    }
}

/// The row gives way to its column instead of pushing past it: the directory is what is
/// cut, so nothing sticks out of the column.
#[gpui::test]
fn a_path_wider_than_its_column_is_cut_inside_it(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let probe_x = Rc::new(Cell::new(px(-1.0)));
    let window = cx.add_window({
        let probe_x = probe_x.clone();
        move |_, _| Narrow { probe_x }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    assert!(
        probe_x.get() >= px(0.0) && probe_x.get() <= px(COLUMN),
        "the row ends inside the {COLUMN} px column, the probe after it sits at {:?}",
        probe_x.get()
    );
}
