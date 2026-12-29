//! Right-click menu of the sidebar: a session row (Rename, Pin, Archive, Delete, Copy session
//! id, Open folder, "Delete empty sessions"), a selection of rows (Archive N, Delete N) or a
//! project header (Pin project). Rename and the delete confirmation happen inside the same
//! popover, so the menu needs no modal of its own; a delete is always confirmed once.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Pixels, Point, Render, Window, div, px,
};
use pled_harness_i18n::t;
use pled_harness_types::SessionId;

use crate::overlays::context_menu::{MenuAnchor, MenuKeyCommand, MenuNavState, map_menu_key};
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Button, Popover};

use super::session_menu_logic::{
    MenuTarget, SessionMenuAction, SpoilerSummary, delete_empty_prompt, delete_prompt,
    menu_items_with_options,
};

/// Key context of the open menu.
pub const SESSION_MENU_KEY_CONTEXT: &str = "SessionMenu";

/// What the menu asks the shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionMenuEvent {
    Rename {
        id: SessionId,
        name: String,
    },
    Clone(SessionId),
    OpenInNewWindow(SessionId),
    Pin {
        id: SessionId,
        pinned: bool,
    },
    PinProject {
        cwd: PathBuf,
        pinned: bool,
    },
    /// Archive these sessions in one request.
    Archive(Vec<SessionId>),
    /// Spoiler or reveal these sessions.
    Spoiler {
        ids: Vec<SessionId>,
        spoilered: bool,
    },
    /// Spoiler or reveal every session (default for new sessions too).
    SpoilerAll(bool),
    /// Delete these sessions in one request (already confirmed).
    Delete(Vec<SessionId>),
    CopyId(SessionId),
    OpenFolder(PathBuf),
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Menu,
    Rename,
    ConfirmDelete,
}

pub struct SessionMenu {
    target: MenuTarget,
    anchor: Point<Pixels>,
    empty_ids: Vec<SessionId>,
    spoilers: SpoilerSummary,
    open_folder: bool,
    /// What the open confirmation deletes, and what it asks.
    pending_delete: Vec<SessionId>,
    delete_question: String,
    nav: MenuNavState<SessionMenuAction>,
    mode: Mode,
    rename_input: Entity<InlineInput>,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    needs_focus: bool,
}

impl EventEmitter<SessionMenuEvent> for SessionMenu {}

impl Focusable for SessionMenu {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SessionMenu {
    /// `open_folder`: offer "Open folder" (off in a remote window).
    pub fn new(
        target: MenuTarget,
        empty_ids: Vec<SessionId>,
        spoilers: SpoilerSummary,
        open_folder: bool,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak_submit = cx.weak_entity();
        let weak_cancel = weak_submit.clone();
        let rename_input = cx.new(|cx| {
            InlineInput::localized(pled_harness_i18n::key!("shell-menu-rename-placeholder"), cx)
                .max_chars(pled_harness_types::state::NAME_MAX_CHARS)
                .on_submit(move |text, window, cx| {
                    if let Some(menu) = weak_submit.upgrade() {
                        menu.update(cx, |this, cx| this.commit_rename(text, window, cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(menu) = weak_cancel.upgrade() {
                        menu.update(cx, |this, cx| this.close(window, cx));
                    }
                })
        });
        Self {
            nav: MenuNavState::new(menu_items_with_options(
                &target,
                empty_ids.len(),
                spoilers,
                open_folder,
                true,
            )),
            target,
            anchor,
            empty_ids,
            spoilers,
            open_folder,
            pending_delete: Vec::new(),
            delete_question: String::new(),
            mode: Mode::Menu,
            rename_input,
            focus_handle: cx.focus_handle(),
            previous_focus: window.focused(cx),
            needs_focus: true,
        }
    }

    /// Controls whether "Open in new window" is shown (off inside embedded hosts).
    pub fn allow_new_window(mut self, allow: bool) -> Self {
        self.nav = MenuNavState::new(menu_items_with_options(
            &self.target,
            self.empty_ids.len(),
            self.spoilers,
            self.open_folder,
            allow,
        ));
        self
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(prev) = self.previous_focus.take() {
            window.focus(&prev, cx);
        }
        cx.emit(SessionMenuEvent::Closed);
    }

    fn finish(&mut self, event: SessionMenuEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(event);
        self.close(window, cx);
    }

    fn commit_rename(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = text.trim().to_owned();
        let MenuTarget::Session { id, .. } = &self.target else {
            self.close(window, cx);
            return;
        };
        if name.is_empty() {
            self.close(window, cx);
            return;
        }
        let id = id.clone();
        self.finish(SessionMenuEvent::Rename { id, name }, window, cx);
    }

    /// Opens the delete confirmation for `ids` (also how the Delete key reaches it).
    pub fn ask_delete(&mut self, ids: Vec<SessionId>, question: String, cx: &mut Context<Self>) {
        self.pending_delete = ids;
        self.delete_question = question;
        self.mode = Mode::ConfirmDelete;
        self.needs_focus = true;
        cx.notify();
    }

    /// The sessions Archive and Delete act on for the current target.
    fn target_ids(&self) -> Vec<SessionId> {
        match &self.target {
            MenuTarget::Session { id, .. } => vec![id.clone()],
            MenuTarget::Selection { ids, .. } => ids.clone(),
            MenuTarget::Project { .. } => Vec::new(),
        }
    }

    /// All sessions targeted for client-side actions such as Spoiler/Reveal (including busy).
    fn all_target_ids(&self) -> Vec<SessionId> {
        match &self.target {
            MenuTarget::Session { id, .. } => vec![id.clone()],
            MenuTarget::Selection { all_ids, .. } => all_ids.clone(),
            MenuTarget::Project { .. } => Vec::new(),
        }
    }

    fn activate(&mut self, action: SessionMenuAction, window: &mut Window, cx: &mut Context<Self>) {
        match (action, self.target.clone()) {
            (SessionMenuAction::Rename, MenuTarget::Session { title, .. }) => {
                self.mode = Mode::Rename;
                self.rename_input
                    .update(cx, |input, cx| input.set_text(title, window, cx));
                self.rename_input.focus_handle(cx).focus(window, cx);
                cx.notify();
            }
            (SessionMenuAction::Clone, MenuTarget::Session { id, .. }) => {
                self.finish(SessionMenuEvent::Clone(id), window, cx);
            }
            (SessionMenuAction::OpenInNewWindow, MenuTarget::Session { id, .. }) => {
                self.finish(SessionMenuEvent::OpenInNewWindow(id), window, cx);
            }
            (SessionMenuAction::Pin | SessionMenuAction::Unpin, MenuTarget::Session { id, .. }) => {
                let pinned = action == SessionMenuAction::Pin;
                self.finish(SessionMenuEvent::Pin { id, pinned }, window, cx);
            }
            (
                SessionMenuAction::PinProject | SessionMenuAction::UnpinProject,
                MenuTarget::Project { cwd, .. },
            ) => {
                let pinned = action == SessionMenuAction::PinProject;
                self.finish(SessionMenuEvent::PinProject { cwd, pinned }, window, cx);
            }
            (SessionMenuAction::Archive, _) => {
                let ids = self.target_ids();
                self.finish(SessionMenuEvent::Archive(ids), window, cx);
            }
            (SessionMenuAction::Spoiler | SessionMenuAction::Reveal, _) => {
                let ids = self.all_target_ids();
                let spoilered = action == SessionMenuAction::Spoiler;
                self.finish(SessionMenuEvent::Spoiler { ids, spoilered }, window, cx);
            }
            (SessionMenuAction::SpoilerAll | SessionMenuAction::RevealAll, _) => {
                let spoilered = action == SessionMenuAction::SpoilerAll;
                self.finish(SessionMenuEvent::SpoilerAll(spoilered), window, cx);
            }
            (SessionMenuAction::CopyId, MenuTarget::Session { id, .. }) => {
                self.finish(SessionMenuEvent::CopyId(id), window, cx);
            }
            (
                SessionMenuAction::OpenFolder,
                MenuTarget::Session { cwd, .. } | MenuTarget::Project { cwd, .. },
            ) => self.finish(SessionMenuEvent::OpenFolder(cwd), window, cx),
            (SessionMenuAction::Delete, target) => {
                if let Some((ids, question)) = delete_prompt(&target) {
                    self.ask_delete(ids, question, cx);
                }
            }
            (SessionMenuAction::DeleteEmpty, _) => {
                let question = delete_empty_prompt(&self.empty_ids);
                self.ask_delete(self.empty_ids.clone(), question, cx);
            }
            // The item list never offers an action the target cannot do.
            (
                SessionMenuAction::Rename
                | SessionMenuAction::Clone
                | SessionMenuAction::OpenInNewWindow
                | SessionMenuAction::Pin
                | SessionMenuAction::Unpin
                | SessionMenuAction::CopyId
                | SessionMenuAction::OpenFolder
                | SessionMenuAction::PinProject
                | SessionMenuAction::UnpinProject,
                _,
            ) => {}
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::ConfirmDelete {
            return;
        }
        let ids = std::mem::take(&mut self.pending_delete);
        self.finish(SessionMenuEvent::Delete(ids), window, cx);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == Mode::Rename {
            // The input owns Enter and Esc.
            return;
        }
        let is_mac = cx.platform_info().is_mac();
        match map_menu_key(&event.keystroke, is_mac) {
            MenuKeyCommand::MovePrev if self.mode == Mode::Menu => {
                self.nav.move_prev();
            }
            MenuKeyCommand::MoveNext if self.mode == Mode::Menu => {
                self.nav.move_next();
            }
            MenuKeyCommand::MoveFirst if self.mode == Mode::Menu => {
                self.nav.move_first();
            }
            MenuKeyCommand::MoveLast if self.mode == Mode::Menu => {
                self.nav.move_last();
            }
            MenuKeyCommand::Activate => match self.mode {
                Mode::Menu => {
                    if let Some(action) = self.nav.active_action() {
                        self.activate(action, window, cx);
                    }
                }
                Mode::ConfirmDelete => self.confirm(window, cx),
                Mode::Rename => {}
            },
            MenuKeyCommand::Close => self.close(window, cx),
            MenuKeyCommand::MovePrev
            | MenuKeyCommand::MoveNext
            | MenuKeyCommand::MoveFirst
            | MenuKeyCommand::MoveLast
            | MenuKeyCommand::Copy
            | MenuKeyCommand::CopyMarkdown
            | MenuKeyCommand::None => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_items(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::with_capacity(self.nav.items.len() * 2);
        for (ix, item) in self.nav.items.iter().enumerate() {
            if item.separator_before {
                rows.push(
                    div()
                        .h(theme.borders.thin)
                        .my(theme.spacing.s4)
                        .mx(theme.spacing.s6)
                        .bg(theme.line)
                        .into_any_element(),
                );
            }
            let active = self.nav.active_index == Some(ix) && item.enabled;
            let danger = matches!(
                item.action,
                SessionMenuAction::Delete | SessionMenuAction::DeleteEmpty
            );
            let label = item.label.clone();
            let color = if !item.enabled {
                theme.fg_faint
            } else if danger {
                theme.red
            } else if active {
                theme.fg_strong
            } else {
                theme.fg
            };
            let action = item.action;
            let enabled = item.enabled;
            rows.push(
                div()
                    .id(("session-menu-item", ix))
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(theme.components.menu.height)
                    .px(theme.components.menu.pad_x)
                    .rounded(theme.components.menu.radius)
                    .text_size(theme.components.menu.font_size)
                    .text_color(color)
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .when(active, |el| el.bg(theme.sel))
                            .when(!active, |el| el.hover(|s| s.bg(theme.hover)))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.nav.set_active(ix) {
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate(action, window, cx);
                            }))
                    })
                    .when(!enabled, |this| this.opacity(0.45).cursor_default())
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .into_any_element(),
            );
        }
        rows
    }

    fn render_confirm(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let question = self.delete_question.clone();
        vec![
            div()
                .p(theme.spacing.s8)
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(question)
                .into_any_element(),
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(theme.spacing.s6)
                .px(theme.spacing.s8)
                .pb(theme.spacing.s8)
                .child(
                    Button::new(
                        ("session-menu-cancel", cx.entity_id()),
                        t!("shell-menu-cancel"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                )
                .child(
                    Button::new(
                        ("session-menu-confirm", cx.entity_id()),
                        t!("shell-menu-delete-confirm"),
                    )
                    .danger()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                )
                .into_any_element(),
        ]
    }
}

impl Render for SessionMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        if self.needs_focus && self.mode != Mode::Rename {
            self.needs_focus = false;
            let handle = self.focus_handle.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let children = match self.mode {
            Mode::Menu => self.render_items(&theme, cx),
            Mode::Rename => vec![
                div()
                    .p(theme.spacing.s4)
                    .child(self.rename_input.clone())
                    .into_any_element(),
            ],
            Mode::ConfirmDelete => self.render_confirm(&theme, cx),
        };
        let body = div()
            .id(("session-menu-body", cx.entity_id()))
            .key_context(SESSION_MENU_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(px(240.0))
            .children(children)
            .into_any_element();

        let (anchor_bounds, offset) = MenuAnchor::Point(self.anchor).to_bounds_and_offset();
        let weak = cx.weak_entity();
        Popover::new(
            ("session-menu", cx.entity_id()),
            anchor_bounds,
            move |_, _| body,
        )
        .open(true)
        .offset(offset)
        .padding(theme.spacing.s4)
        .focus_on_open(false)
        .priority(20)
        .on_close(move |window, cx| {
            if let Some(menu) = weak.upgrade() {
                menu.update(cx, |this, cx| {
                    // Outside click / Esc already restored focus.
                    this.previous_focus = None;
                    this.close(window, cx);
                });
            }
        })
    }
}
