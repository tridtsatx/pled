//! Shell side of the sidebar: row clicks (open, Ctrl/Shift multi-select), the context menus
//! (session, selection, project header), the Delete key on a selection, and carrying out what
//! a menu asks for.

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, ClipboardItem, Context, Pixels, Point, Window};
use pled_harness_i18n::t;
use pled_harness_types::{SessionId, ToastLevel};

use crate::app::gui_prefs::with_project_pin;

use super::layout::ActiveView;
use super::overlays::build_session_entries;
use super::root::Shell;
use super::session_menu::{SessionMenu, SessionMenuEvent};
use super::session_menu_logic::{MenuTarget, delete_prompt, empty_session_ids};
use super::session_nav::sidebar_order;
use super::sidebar_rows::RowClick;

impl Shell {
    /// A left click on a sidebar row. Ctrl/Cmd toggles it in the selection, Shift selects the
    /// range from the last-clicked row; a plain click opens the session and drops the selection.
    pub(super) fn on_sidebar_row_click(
        &mut self,
        click: RowClick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_click_at = click.position;
        let mods = click.modifiers;
        if mods.secondary(cx) || mods.shift {
            let app = self.app.read(cx);
            let order = sidebar_order(&build_session_entries(app), &self.pinned_projects);
            if mods.shift {
                let open = app.core.session.meta.as_ref().map(|m| m.id.clone());
                self.sidebar_selection
                    .select_range(&order, &click.id, open.as_ref());
            } else {
                self.sidebar_selection.toggle(&click.id);
            }
            // Keys (Delete, Esc) must reach the shell, not the composer's text.
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return;
        }
        self.sidebar_selection.clear();
        self.drawer = None;
        self.active_view = ActiveView::Chat;
        self.app
            .update(cx, |app, cx| app.switch_session(click.id, cx));
        cx.notify();
    }

    /// Right-click on a session row: the menu of the whole selection when the row belongs to a
    /// selection of several, else of that one session (and the selection is dropped).
    pub(super) fn open_session_menu(
        &mut self,
        id: SessionId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_click_at = position;
        let entries = build_session_entries(self.app.read(cx));
        let order = sidebar_order(&entries, &self.pinned_projects);
        let selected = self.sidebar_selection.ids(&order);
        let target = if selected.len() > 1 && selected.contains(&id) {
            let picked: Vec<_> = entries
                .iter()
                .filter(|entry| selected.contains(&entry.meta.id))
                .collect();
            MenuTarget::selection(&picked)
        } else {
            self.sidebar_selection.clear();
            let Some(entry) = entries.iter().find(|entry| entry.meta.id == id) else {
                return;
            };
            MenuTarget::session(entry)
        };
        let empty = empty_session_ids(&entries);
        self.show_menu(target, empty, position, window, cx);
    }

    /// Right-click on a project header.
    pub(super) fn open_project_menu(
        &mut self,
        cwd: PathBuf,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pinned = self.pinned_projects.contains(&cwd);
        self.show_menu(
            MenuTarget::Project { cwd, pinned },
            Vec::new(),
            position,
            window,
            cx,
        );
    }

    /// The Delete key with sessions selected: the delete confirmation, once, for all of them.
    pub(super) fn delete_selected_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = build_session_entries(self.app.read(cx));
        let order = sidebar_order(&entries, &self.pinned_projects);
        let selected = self.sidebar_selection.ids(&order);
        let picked: Vec<_> = entries
            .iter()
            .filter(|entry| selected.contains(&entry.meta.id))
            .collect();
        let target = MenuTarget::selection(&picked);
        let Some((ids, question)) = delete_prompt(&target) else {
            self.app.update(cx, |app, cx| {
                app.show_toast(
                    ToastLevel::Info,
                    &t!("shell-toast-cannot-delete-busy-session"),
                    cx,
                );
            });
            return;
        };
        let position = self.sidebar_click_at;
        let menu = self.show_menu(target, Vec::new(), position, window, cx);
        menu.update(cx, |menu, cx| menu.ask_delete(ids, question, cx));
    }

    fn show_menu(
        &mut self,
        target: MenuTarget,
        empty: Vec<SessionId>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<SessionMenu> {
        let open_folder = self.app.read(cx).remote().is_none();
        let menu = cx.new(|cx| SessionMenu::new(target, empty, open_folder, position, window, cx));
        let sub = cx.subscribe_in(
            &menu,
            window,
            |this, _, ev: &SessionMenuEvent, _window, cx| this.on_session_menu_event(ev, cx),
        );
        self.session_menu = Some(menu.clone());
        self.session_menu_sub = Some(sub);
        cx.notify();
        menu
    }

    /// Pins or unpins a project folder and remembers it.
    fn set_project_pin(&mut self, cwd: &Path, pinned: bool, cx: &mut Context<Self>) {
        let Some(next) = with_project_pin(&self.pinned_projects, cwd, pinned) else {
            if pinned {
                self.app.update(cx, |app, cx| {
                    app.show_toast(
                        ToastLevel::Info,
                        &t!("shell-toast-too-many-pinned-projects"),
                        cx,
                    );
                });
            }
            return;
        };
        self.pinned_projects = next.clone();
        self.app.read(cx).persist_pinned_projects(next);
    }

    fn on_session_menu_event(&mut self, event: &SessionMenuEvent, cx: &mut Context<Self>) {
        match event {
            SessionMenuEvent::Closed => {
                self.session_menu = None;
                self.session_menu_sub = None;
            }
            SessionMenuEvent::Rename { id, name } => {
                self.app.update(cx, |app, cx| {
                    app.rename_session(id.clone(), name.clone(), cx)
                });
            }
            SessionMenuEvent::Clone(id) => {
                self.app.update(cx, |app, cx| {
                    app.clone_session(id.clone(), None, false, None, None, cx)
                });
            }
            SessionMenuEvent::Pin { id, pinned } => {
                self.app
                    .update(cx, |app, cx| app.pin_session(id.clone(), *pinned, cx));
            }
            SessionMenuEvent::PinProject { cwd, pinned } => self.set_project_pin(cwd, *pinned, cx),
            SessionMenuEvent::Archive(ids) => {
                self.sidebar_selection.clear();
                self.app
                    .update(cx, |app, cx| app.archive_sessions(ids.clone(), cx));
            }
            SessionMenuEvent::Delete(ids) => {
                self.sidebar_selection.clear();
                self.app
                    .update(cx, |app, cx| app.delete_sessions(ids.clone(), cx));
            }
            SessionMenuEvent::CopyId(id) => {
                cx.write_to_clipboard(ClipboardItem::new_string(id.to_string()));
            }
            SessionMenuEvent::OpenFolder(path) => cx.open_with_system(path),
        }
        cx.notify();
    }
}
