//! Collapsible bordered card container matching `.card` in `base.css`.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, FontWeight, IntoElement, Pixels, RenderOnce, SharedString, Window,
    div, px,
};

use crate::icons::chevron_icon;
use crate::theme::ActiveTheme as _;

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

struct CardOpenState(bool);

/// Bordered surface card with an optional collapsible header and right slot.
#[derive(IntoElement)]
pub struct Card {
    id: ElementId,
    title: SharedString,
    count: Option<SharedString>,
    header_right: Option<AnyElement>,
    collapsible: bool,
    open: Option<bool>,
    default_open: bool,
    body_padding: Option<Pixels>,
    children: Vec<AnyElement>,
    on_toggle: Option<ToggleHandler>,
}

impl Card {
    /// Creates a collapsible card titled `title`, open by default.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            count: None,
            header_right: None,
            collapsible: true,
            open: None,
            default_open: true,
            body_padding: None,
            children: Vec::new(),
            on_toggle: None,
        }
    }

    /// Sets the mono metadata count or subtitle beside the title.
    pub fn count(mut self, count: impl Into<SharedString>) -> Self {
        self.count = Some(count.into());
        self
    }

    /// Places a custom element on the right edge of the header.
    pub fn header_right(mut self, element: impl IntoElement) -> Self {
        self.header_right = Some(element.into_any_element());
        self
    }

    /// Enables or disables header collapsing behavior.
    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// Controls the open state externally.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Sets the initial open state when uncontrolled.
    pub fn default_open(mut self, default_open: bool) -> Self {
        self.default_open = default_open;
        self
    }

    /// Overrides the inner body padding (defaults to 12 px, or 0 px if `px(0.)`).
    pub fn body_padding(mut self, padding: Pixels) -> Self {
        self.body_padding = Some(padding);
        self
    }

    /// Removes body padding so embedded tables or code blocks can span edge to edge.
    pub fn no_body_padding(self) -> Self {
        self.body_padding(px(0.0))
    }

    /// Registers a callback fired when the user toggles the header.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "open"), cx, |_, _| {
            CardOpenState(self.default_open)
        });

        let is_open = if !self.collapsible {
            true
        } else {
            self.open.unwrap_or_else(|| state.read(cx).0)
        };

        let theme = cx.theme();
        let style = &theme.components.card;
        let focus_shadow = theme.focus_ring_shadow();
        let pad = self.body_padding.unwrap_or(theme.spacing.s12);
        let on_toggle = self.on_toggle;
        let controlled = self.open.is_some();

        let toggle_trigger = div()
            .id((self.id.clone(), "header-toggle"))
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .gap(theme.spacing.s8)
            .py(style.pad_y)
            .pl(style.pad_x)
            .pr(if self.header_right.is_some() {
                theme.spacing.s8
            } else {
                style.pad_x
            })
            .when(self.collapsible, |this| {
                this.focusable()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover))
                    .focus_visible(|s| s.shadow(vec![focus_shadow]))
                    .on_click(move |_event, window, cx| {
                        let next = !is_open;
                        if !controlled {
                            state.update(cx, |s, cx| {
                                s.0 = next;
                                cx.notify();
                            });
                        }
                        if let Some(handler) = &on_toggle {
                            handler(next, window, cx);
                        }
                    })
                    .child(chevron_icon(is_open, theme.fg_dim, px(12.0)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .child(self.title),
            )
            .when_some(self.count, |this, count| {
                this.child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(count),
                )
            });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .bg(style.bg)
            .border(style.border_width)
            .border_color(style.border_color)
            .rounded(style.radius)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .when(is_open, |this| {
                        this.border_b(style.border_width)
                            .border_color(style.border_color)
                    })
                    .child(toggle_trigger)
                    .when_some(self.header_right, |this, right| {
                        this.child(div().flex_shrink_0().pr(style.pad_x).child(right))
                    }),
            )
            .when(is_open, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .when(pad > px(0.0), |b| b.p(pad))
                        .children(self.children),
                )
            })
    }
}
