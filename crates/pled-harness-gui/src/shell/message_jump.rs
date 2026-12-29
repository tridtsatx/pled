//! `Ctrl+G`: a filterable list of your own messages; `Enter` scrolls the transcript to one.

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    Render, ScrollHandle, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::icons::search_icon;
use crate::overlays::common::{highlighted_text, modal_dimensions};
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;

use super::message_jump_logic::{JumpRow, filter_rows};

pub const MESSAGE_JUMP_KEY_CONTEXT: &str = "MessageJump";
const ROW_HEIGHT: f32 = 32.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageJumpEvent {
    /// Scroll to this timeline entry.
    Jump(usize),
    Closed,
}

pub struct MessageJump {
    messages: Vec<(usize, usize, String)>,
    rows: Vec<JumpRow>,
    selected: usize,
    input: gpui::Entity<InlineInput>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

impl EventEmitter<MessageJumpEvent> for MessageJump {}

impl Focusable for MessageJump {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MessageJump {
    pub fn new(
        messages: Vec<(usize, usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let w_change = cx.weak_entity();
        let w_submit = w_change.clone();
        let w_cancel = w_change.clone();
        let input = cx.new(|cx| {
            InlineInput::localized(pled_harness_i18n::key!("shell-jump-placeholder"), cx)
                .on_change(move |text, _window, cx| {
                    if let Some(this) = w_change.upgrade() {
                        this.update(cx, |this, cx| this.set_query(text, cx));
                    }
                })
                .on_submit(move |_, window, cx| {
                    if let Some(this) = w_submit.upgrade() {
                        this.update(cx, |this, cx| this.activate(window, cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(this) = w_cancel.upgrade() {
                        this.update(cx, |this, cx| this.close(window, cx));
                    }
                })
        });
        let previous_focus = window.focused(cx);
        input.focus_handle(cx).focus(window, cx);
        Self {
            rows: filter_rows(&messages, ""),
            messages,
            selected: 0,
            input,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            previous_focus,
        }
    }

    fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.rows = filter_rows(&self.messages, query);
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let len = self.rows.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(self.selected) {
            cx.emit(MessageJumpEvent::Jump(row.entry_ix));
        }
        self.close(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(prev) = self.previous_focus.take() {
            window.focus(&prev, cx);
        }
        cx.emit(MessageJumpEvent::Closed);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "up" => self.step(-1, cx),
            "down" => self.step(1, cx),
            "escape" if !event.keystroke.modifiers.modified() => self.close(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for MessageJump {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (modal_w, modal_max_h, top_pad) =
            modal_dimensions(crate::frame::size(window, cx), false);
        let list_h = (self.rows.len() as f32 * ROW_HEIGHT).clamp(ROW_HEIGHT, 320.0);

        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let active = ix == self.selected;
                div()
                    .id(("message-jump-row", ix))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .h(px(ROW_HEIGHT))
                    .px(theme.spacing.s12)
                    .rounded(theme.radii.sm)
                    .cursor_pointer()
                    .when(active, |el| el.bg(theme.sel))
                    .when(!active, |el| el.hover(|s| s.bg(theme.hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = ix;
                        this.activate(window, cx);
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(34.0))
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(format!("#{}", row.turn)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_13)
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { theme.fg_strong } else { theme.fg })
                            .child(highlighted_text(row.label.clone(), &row.highlights, &theme)),
                    )
                    .into_any_element()
            })
            .collect();

        let body = if rows.is_empty() {
            div()
                .p(theme.spacing.s16)
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(t!("shell-jump-no-matches"))
                .into_any_element()
        } else {
            div()
                .id(("message-jump-list", cx.entity_id()))
                .h(px(list_h))
                .p(theme.spacing.s4)
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(rows)
                .into_any_element()
        };

        let modal = div()
            .id(("message-jump-modal", cx.entity_id()))
            .key_context(MESSAGE_JUMP_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(modal_w)
            .max_h(modal_max_h)
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .h(px(46.0))
                    .px(theme.spacing.s12)
                    .border_b(theme.borders.thin)
                    .border_color(theme.line)
                    .child(search_icon(theme.fg_faint, px(16.0)))
                    .child(div().flex_1().min_w_0().child(self.input.clone())),
            )
            .child(body);

        deferred(
            div()
                .id(("message-jump-scrim", cx.entity_id()))
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .pt(top_pad)
                .bg(theme.scrim)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close(window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(modal),
        )
        .with_priority(10)
    }
}
