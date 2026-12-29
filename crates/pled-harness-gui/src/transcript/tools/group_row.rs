//! Collapsible `GroupRow` element folding consecutive search/read/list calls into one row.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, IntoElement, RenderOnce, Window, div, px};
use pled_harness_i18n::t;

use crate::icons::{check_icon, chevron_icon, list_search_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::activity::spinner_if;

use super::model::ToolGroup;
use super::model::ToolRowStatus;
use super::tool_row::{ToolRow, header_line};
use super::tool_row_extras::ToolExtras;

/// Maximum nested tool rows rendered inside a single expanded group.
pub const MAX_GROUP_DISPLAY_ITEMS: usize = 64;

type BoolHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type IdHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

struct GroupOpenState(bool);

/// Collapsible row grouping consecutive search, read, and list calls with summary counts.
#[derive(IntoElement)]
pub struct GroupRow {
    id: ElementId,
    group: ToolGroup,
    open: Option<bool>,
    default_open: bool,
    live: bool,
    on_toggle: Option<BoolHandler>,
    on_show_all: Option<IdHandler>,
    extras: Option<ToolExtras>,
}

impl GroupRow {
    /// Creates a collapsible group row for `group`.
    pub fn new(id: impl Into<ElementId>, group: ToolGroup) -> Self {
        Self {
            id: id.into(),
            group,
            open: None,
            default_open: false,
            live: false,
            on_toggle: None,
            on_show_all: None,
            extras: None,
        }
    }

    /// Controls expanded state externally.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Sets initial expanded state when uncontrolled (defaults to `false`).
    pub fn default_open(mut self, default_open: bool) -> Self {
        self.default_open = default_open;
        self
    }

    /// Whether the turn or agent owning the group is still running: a running member
    /// animates only then (defaults to `false`, i.e. drawn still).
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    /// Called when the user clicks the 28 px header to expand or collapse the group.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    /// Forwarded to each nested [`ToolRow`] for `"Show full output"`.
    pub fn on_show_all(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_show_all = Some(Rc::new(handler));
        self
    }

    /// Forwarded to each nested [`ToolRow`]; an expanded member asks for its details.
    pub fn extras(mut self, extras: ToolExtras) -> Self {
        self.extras = Some(extras);
        self
    }
}

impl RenderOnce for GroupRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let default_open = self.default_open;
        let state = window.use_keyed_state((self.id.clone(), "group-open"), cx, |_, _| {
            GroupOpenState(default_open)
        });
        let is_open = self.open.unwrap_or_else(|| state.read(cx).0);

        let theme = cx.theme();
        let focus_shadow = theme.focus_ring_shadow();
        let live = self.group.is_live();
        let controlled = self.open.is_some();
        let on_toggle = self.on_toggle;

        let status_el: AnyElement = if live {
            let animated = self.group.animates(self.live);
            let color = if animated {
                theme.accent
            } else {
                theme.fg_faint
            };
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.0))
                .child(spinner_if(
                    (self.id.clone(), "spinner"),
                    animated,
                    color,
                    px(13.0),
                ))
                .into_any_element()
        } else {
            check_icon(theme.green, px(14.0)).into_any_element()
        };

        let header = div()
            .id((self.id.clone(), "group-header"))
            .focusable()
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(theme.components.tool_card.header_height)
            .overflow_hidden()
            .pl(theme.spacing.s4)
            .pr(theme.spacing.s8)
            .gap(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .when(is_open, |this| this.bg(theme.hover))
            .hover(|s| s.bg(theme.hover))
            .focus_visible(|s| s.shadow(vec![focus_shadow]))
            .on_click(move |_ev, window, cx| {
                let next = !is_open;
                if !controlled {
                    state.update(cx, |st, cx| {
                        st.0 = next;
                        cx.notify();
                    });
                }
                if let Some(handler) = &on_toggle {
                    handler(next, window, cx);
                }
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.spacing.s8)
                    .child(chevron_icon(is_open, theme.fg_faint, px(12.0)))
                    .child(list_search_icon(theme.fg_dim, px(15.0)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.font_sizes.fs_13)
                            .text_color(if live { theme.fg_strong } else { theme.fg })
                            .whitespace_nowrap()
                            .child(header_line(&self.group.title)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink_1()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .truncate()
                            .child(header_line(&self.group.summary)),
                    ),
            )
            .child(status_el);

        let body = is_open.then(|| {
            let total = self.group.items.len();
            let shown = total.min(MAX_GROUP_DISPLAY_ITEMS);
            let omitted = total.saturating_sub(shown);
            let row_live = self.live;
            let on_show_all = self.on_show_all;
            let extras = self.extras;
            let parent_id = self.id.clone();

            let nested_rows =
                self.group
                    .items
                    .into_iter()
                    .take(shown)
                    .enumerate()
                    .map(|(ix, item)| {
                        let item_id = item.id.clone();
                        let running = item.status == ToolRowStatus::Running;
                        let mut row_el =
                            ToolRow::new((parent_id.clone(), format!("item-{ix}")), item)
                                .nested(true)
                                .live(row_live);
                        if let Some(cb) = &on_show_all {
                            let cb = cb.clone();
                            row_el = row_el.on_show_all(move |id, win, cx| cb(id, win, cx));
                        }
                        if let Some(extras) = &extras {
                            // A grouped call has no row of its own to fetch its details.
                            let id = item_id.clone();
                            let on_expand = extras.on_expand.clone();
                            row_el =
                                row_el
                                    .extras(extras.clone())
                                    .on_toggle(move |open, win, cx| {
                                        if open && !running {
                                            on_expand(&id, win, cx);
                                        }
                                    });
                        }
                        row_el
                    });

            div()
                .w_full()
                .min_w_0()
                .mt(theme.spacing.s2)
                .mb(theme.spacing.s8)
                .pl(theme.spacing.s12)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_w_0()
                        .gap(theme.spacing.s2)
                        .pl(theme.spacing.s4)
                        .border_l(theme.borders.thin)
                        .border_color(theme.line)
                        .children(nested_rows)
                        .when(omitted > 0, |this| {
                            this.child(
                                div()
                                    .pl(theme.spacing.s20)
                                    .py(theme.spacing.s4)
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(t!("transcript-group-omitted", count = omitted)),
                            )
                        }),
                )
        });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(header)
            .children(body)
    }
}
