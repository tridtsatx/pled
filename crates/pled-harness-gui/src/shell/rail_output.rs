//! The full-output viewer of a tool call in the Activity rail: one bounded page of what the
//! call printed, with the way to the pages around it and a copy of the page on screen.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClipboardItem, div};
use pled_harness_i18n::{key, t};

use crate::app::{OutputViewer, PageNav, Pager};
use crate::theme::ActiveTheme as _;
use crate::widgets::Button;
use crate::widgets::log_view::{log_elements_with_find, split_json_blocks};

use super::UiArgCallback;
use super::rail::rail_scroll_view;
use super::rail_detail::{RailDetailActions, RailDetailModel};

const NAVIGATION: [(PageNav, &str); 4] = [
    (PageNav::First, key!("shell-rail-output-nav-first")),
    (PageNav::Prev, key!("shell-rail-output-nav-prev")),
    (PageNav::Next, key!("shell-rail-output-nav-next")),
    (PageNav::Last, key!("shell-rail-output-nav-last")),
];

/// First / Prev / Next / Last over `pager`; `prefix` keeps two viewers' button ids apart.
pub(super) fn nav_buttons(
    prefix: &'static str,
    pager: &Pager,
    on_nav: &UiArgCallback<PageNav>,
) -> impl Iterator<Item = Button> {
    NAVIGATION
        .map(|(nav, label)| {
            let on_nav = on_nav.clone();
            Button::new((prefix, nav as usize), pled_harness_i18n::tr(label))
                .small()
                .ghost()
                .disabled(!pager.can(nav))
                .on_click(move |_, window, cx| on_nav(nav, window, cx))
        })
        .into_iter()
}

pub(super) fn render_output_detail(
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let Some(viewer) = model.output else {
        return div().flex_1().into_any_element();
    };
    let lines: &[String] = viewer.page().map_or(&[], |loaded| loaded.lines.as_slice());
    let segments = split_json_blocks(lines);
    let find_hl = model.find.as_ref().and_then(|f| f.state.to_highlight());
    let copy_text = viewer.page().map(|loaded| loaded.page.text.clone());
    let status = status_text(viewer);

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .p(theme.spacing.s12)
                .border_b(theme.borders.thin)
                .border_color(theme.line)
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(status),
                )
                .when_some(viewer.error().map(str::to_owned), |this, error| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.red)
                            .child(error),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .children(nav_buttons(
                            "rail-output-nav",
                            viewer.pager(),
                            &actions.on_output_nav,
                        ))
                        .child(
                            Button::new("rail-output-copy", t!("shell-rail-output-copy-page"))
                                .small()
                                .disabled(copy_text.is_none())
                                .on_click(move |_, _, cx| {
                                    if let Some(text) = &copy_text {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                    }
                                }),
                        ),
                ),
        )
        .child(rail_scroll_view(
            "rail-output-scroll",
            "rail-output-vbar",
            &model.scroll_handle,
            div()
                .p(theme.spacing.s8)
                .flex()
                .flex_col()
                .gap(theme.spacing.s2)
                .when(lines.is_empty() && !viewer.is_loading(), |this| {
                    this.child(
                        div()
                            .p(theme.spacing.s6)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_faint)
                            .child(t!("shell-rail-output-empty")),
                    )
                })
                .children(log_elements_with_find(
                    &gpui::ElementId::Name(
                        format!(
                            "rail-output-{}-{}",
                            viewer.call_id,
                            viewer.page().map_or(0, |p| p.page.offset)
                        )
                        .into(),
                    ),
                    lines,
                    segments,
                    find_hl.as_ref(),
                    cx,
                )),
        ))
        .into_any_element()
}

/// The line over the page: where it sits in the output, or what is happening instead.
fn status_text(viewer: &OutputViewer) -> String {
    match (viewer.range_label(), viewer.is_loading()) {
        (Some(range), true) => t!("shell-rail-output-range-loading", range = range),
        (Some(range), false) => range,
        (None, true) => t!("shell-rail-output-loading"),
        (None, false) => t!("shell-rail-output-no-page"),
    }
}
