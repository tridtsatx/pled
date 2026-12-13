//! Anchored text-selection context menu (`Right-click`, `Menu` key, `Shift+F10`).

#[path = "context_menu/logic.rs"]
mod logic;

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Hsla, KeyDownEvent,
    MouseButton, Pixels, Render, Window, div, px,
};

use crate::icons::{bulb_icon, copy_icon, markdown_icon, question_icon, quote_icon, search_icon};
use crate::markdown::SelectionContextMenuEvent;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::Popover;
use crate::widgets::key_label::host_label;

pub use logic::{
    MenuAnchor, MenuItemSpec, MenuKeyCommand, MenuNavState, SelectionAction, SelectionContext,
    build_selection_menu_items, is_context_menu_trigger, map_menu_key,
};

/// Keybinding context pushed on the menu container of [`SelectionMenu`].
pub const SELECTION_MENU_KEY_CONTEXT: &str = "SelectionMenu";

type ActionCallback = Rc<dyn Fn(SelectionAction, &mut Window, &mut App)>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`SelectionMenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectionMenuEvent {
    Selected(SelectionAction),
    Closed,
}

/// Anchored text-selection context menu built over [`Popover`].
pub struct SelectionMenu {
    open: bool,
    needs_focus: bool,
    anchor: MenuAnchor,
    context: SelectionContext,
    nav: MenuNavState,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    on_action: Option<ActionCallback>,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<SelectionMenuEvent> for SelectionMenu {}

impl Focusable for SelectionMenu {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SelectionMenu {
    /// Creates an open selection context menu anchored at `anchor`.
    pub fn new(
        anchor: impl Into<MenuAnchor>,
        context: SelectionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let items = build_selection_menu_items(&context);
        Self {
            open: true,
            needs_focus: true,
            anchor: anchor.into(),
            context,
            nav: MenuNavState::new(items),
            focus_handle: cx.focus_handle(),
            previous_focus: window.focused(cx),
            on_action: None,
            on_close: None,
        }
    }

    /// Creates an open menu anchored at the pointer position of a right-click [`SelectionContextMenuEvent`].
    pub fn from_markdown_event(
        event: &SelectionContextMenuEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(
            MenuAnchor::Point(event.position),
            SelectionContext::from(event),
            window,
            cx,
        )
    }

    /// Creates an open menu anchored beneath `bounds` for `Menu` / `Shift+F10` keyboard invocation.
    pub fn for_keyboard_selection(
        bounds: Bounds<Pixels>,
        context: SelectionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(MenuAnchor::Bounds(bounds), context, window, cx)
    }

    /// Registers an optional callback invoked when an action is selected.
    pub fn on_action(
        mut self,
        handler: impl Fn(SelectionAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(handler));
        self
    }

    /// Registers an optional callback invoked when the menu closes without selection.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Opens or re-anchors a persistent [`SelectionMenu`] entity at `anchor` for `context`.
    pub fn open_at(
        &mut self,
        anchor: impl Into<MenuAnchor>,
        context: SelectionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.anchor = anchor.into();
        self.nav = MenuNavState::new(build_selection_menu_items(&context));
        self.context = context;
        if !self.open {
            self.previous_focus = window.focused(cx);
        }
        self.open = true;
        self.needs_focus = true;
        cx.notify();
    }

    /// Dismisses the menu and restores previous focus.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.needs_focus = false;
        self.restore_focus(window, cx);
        cx.emit(SelectionMenuEvent::Closed);
        if let Some(cb) = self.on_close.clone() {
            cb(window, cx);
        }
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn context(&self) -> &SelectionContext {
        &self.context
    }

    pub fn anchor(&self) -> MenuAnchor {
        self.anchor
    }

    pub fn active_action(&self) -> Option<SelectionAction> {
        self.nav.active_action()
    }

    fn trigger_action(
        &mut self,
        action: SelectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = self
            .nav
            .items
            .iter()
            .find(|item| item.action == action)
            .is_some_and(|item| item.enabled);
        if !enabled {
            return;
        }
        self.open = false;
        self.needs_focus = false;
        self.restore_focus(window, cx);
        cx.emit(SelectionMenuEvent::Selected(action));
        if let Some(cb) = self.on_action.clone() {
            cb(action, window, cx);
        }
        cx.notify();
    }

    fn handle_popover_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.needs_focus = false;
        // Popover already restored its captured previous focus.
        self.previous_focus = None;
        cx.emit(SelectionMenuEvent::Closed);
        if let Some(cb) = self.on_close.clone() {
            cb(window, cx);
        }
        cx.notify();
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(prev) = self.previous_focus.take()
            && self.focus_handle.contains_focused(window, cx)
        {
            window.focus(&prev, cx);
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open {
            return;
        }
        let is_mac = cx.platform_info().is_mac();
        match map_menu_key(&event.keystroke, is_mac) {
            MenuKeyCommand::MovePrev => {
                if self.nav.move_prev() {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            MenuKeyCommand::MoveNext => {
                if self.nav.move_next() {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            MenuKeyCommand::MoveFirst => {
                if self.nav.move_first() {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            MenuKeyCommand::MoveLast => {
                if self.nav.move_last() {
                    cx.notify();
                }
                cx.stop_propagation();
            }
            MenuKeyCommand::Activate => {
                if let Some(action) = self.nav.active_action() {
                    self.trigger_action(action, window, cx);
                }
                cx.stop_propagation();
            }
            MenuKeyCommand::Copy => {
                self.trigger_action(SelectionAction::Copy, window, cx);
                cx.stop_propagation();
            }
            MenuKeyCommand::CopyMarkdown => {
                self.trigger_action(SelectionAction::CopyMarkdown, window, cx);
                cx.stop_propagation();
            }
            MenuKeyCommand::Close => {
                self.close(window, cx);
                cx.stop_propagation();
            }
            MenuKeyCommand::None => {}
        }
    }

    fn render_menu_body(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut children: Vec<AnyElement> = Vec::with_capacity(self.nav.items.len() + 2);

        for (ix, item) in self.nav.items.iter().enumerate() {
            if item.separator_before {
                children.push(
                    div()
                        .h(theme.borders.thin)
                        .my(theme.spacing.s4)
                        .mx(theme.spacing.s6)
                        .bg(theme.line)
                        .into_any_element(),
                );
            }

            let active = self.nav.active_index == Some(ix) && item.enabled;
            let icon_color = if !item.enabled {
                theme.fg_faint
            } else if active {
                theme.fg_strong
            } else {
                theme.fg_dim
            };
            let label_color = if !item.enabled {
                theme.fg_faint
            } else if active {
                theme.fg_strong
            } else {
                theme.fg
            };
            let action = item.action;
            let enabled = item.enabled;

            children.push(
                div()
                    .id(("ctxmenu-item", ix))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .w_full()
                    .h(theme.components.menu.height)
                    .px(theme.components.menu.pad_x)
                    .rounded(theme.components.menu.radius)
                    .text_size(theme.components.menu.font_size)
                    .text_color(label_color)
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .when(active, |el| el.bg(theme.sel))
                            .when(!active, |el| el.hover(|s| s.bg(theme.hover)))
                            .on_mouse_move(cx.listener(move |this, _, _window, cx| {
                                if this.nav.set_active(ix) {
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.trigger_action(action, window, cx);
                            }))
                    })
                    .when(!enabled, |this| this.opacity(0.45).cursor_default())
                    .child(action_icon(action, icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(item.label.clone()),
                    )
                    .when_some(item.shortcut, |this, shortcut| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(host_label(shortcut).into_owned()),
                        )
                    })
                    .into_any_element(),
            );
        }

        div()
            .id(("ctxmenu-body", cx.entity_id()))
            .key_context(SELECTION_MENU_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(px(252.0))
            .children(children)
            .into_any_element()
    }
}

fn action_icon(action: SelectionAction, color: Hsla) -> AnyElement {
    let size = px(15.0);
    match action {
        SelectionAction::Copy => copy_icon(color, size).into_any_element(),
        SelectionAction::CopyMarkdown => markdown_icon(color, size).into_any_element(),
        SelectionAction::Quote => quote_icon(color, size).into_any_element(),
        SelectionAction::Ask => question_icon(color, size).into_any_element(),
        SelectionAction::Explain => bulb_icon(color, size).into_any_element(),
        SelectionAction::SearchProject => search_icon(color, size).into_any_element(),
    }
}

impl Render for SelectionMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (anchor_bounds, offset) = self.anchor.to_bounds_and_offset();

        let body = if self.open {
            if self.needs_focus {
                self.needs_focus = false;
                let handle = self.focus_handle.clone();
                window.on_next_frame(move |window, cx| {
                    window.focus(&handle, cx);
                });
            }
            self.render_menu_body(&theme, cx)
        } else {
            div().into_any_element()
        };

        let weak = cx.weak_entity();
        Popover::new(
            ("selection-menu", cx.entity_id()),
            anchor_bounds,
            move |_, _| body,
        )
        .open(self.open)
        .offset(offset)
        .padding(theme.spacing.s4)
        .focus_on_open(false)
        .priority(20)
        .on_close(move |window, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |this, cx| {
                    this.handle_popover_close(window, cx);
                });
            }
        })
    }
}

#[cfg(test)]
#[path = "context_menu_tests.rs"]
mod context_menu_tests;
