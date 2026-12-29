use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Bounds, Context, Pixels, Render, TestAppContext, Window, div, px};

use super::Tooltip;

struct TooltipHost {
    tooltip: gpui::Entity<Tooltip>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Render for TooltipHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let bounds_cell = self.bounds.clone();
        div()
            .w(px(1200.0))
            .h(px(600.0))
            .flex()
            .flex_row()
            .items_start()
            .child(
                div()
                    .on_children_prepainted(move |children, _, _| {
                        bounds_cell.set(children.first().copied());
                    })
                    .child(self.tooltip.clone()),
            )
    }
}

#[gpui::test]
fn long_path_tooltip_clamps_width_and_wraps_height(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::theme::Theme::init(crate::theme::ThemeMode::Dark, cx);
    });
    let long_path = "/home/hadvart/Documents/zed/HeliCloud/server/src/update.rs";
    let bounds = Rc::new(Cell::new(None));
    let bounds_for_window = bounds.clone();
    let window = cx.add_window(|_window, cx| {
        let tooltip = cx.new(|_| Tooltip {
            title: long_path.into(),
            details: Vec::new(),
            shortcut: None,
        });
        TooltipHost {
            tooltip,
            bounds: bounds_for_window,
        }
    });

    cx.update_window(window.into(), |_, window, cx| {
        let _ = window.draw(cx);
    })
    .expect("draw tooltip");

    let measured = bounds.get().expect("tooltip bounds").size;
    assert!(
        measured.width <= px(320.5),
        "expected tooltip width <= 320px, got {:?}",
        measured.width
    );
    assert!(
        measured.height > px(36.0),
        "expected long path tooltip to wrap onto multiple lines, got height {:?}",
        measured.height
    );
}
