//! Built-in folder picker modal (`Ctrl+O`, `ui.folder_picker = "builtin"`): a path input
//! prefilled with the session folder and a live listing of the typed directory below it.
//!
//! For a remote host ([`FolderSource::Host`]) nothing is read from this computer's disk: the
//! rows are the folders of the host's recent sessions, and a typed absolute path opens as it
//! is (the daemon has no directory listing to browse the host's disk with).

#[path = "folder_picker/logic.rs"]
mod logic;
#[path = "folder_picker/render.rs"]
mod render;

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, Render,
    ScrollStrategy, Task, UniformListScrollHandle, Window, deferred, div,
};
use pled_harness_i18n::t;

use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;

use super::common::modal_dimensions;

use logic::{
    Activation, DirListing, MAX_DIR_ENTRIES, Match, activation, default_selection, filter_entries,
    host_activation, host_folders, host_path, initial_text, read_dir_capped, resolve_dir,
    split_typed, tab_completion,
};

/// Key context assigned to [`FolderPicker`] for keymap scoping.
pub const FOLDER_PICKER_KEY_CONTEXT: &str = "FolderPicker";

pub(super) const ROW_HEIGHT: f32 = 32.0;

/// Where the picker's folders are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderSource {
    /// This computer's disk: the typed directory is listed as it changes.
    Disk,
    /// The remote host `name`: its sessions' folders (`recent`, newest first) are offered.
    Host { name: String, recent: Vec<PathBuf> },
}

/// Events emitted by [`FolderPicker`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderPickerEvent {
    /// The user chose this directory.
    Open(PathBuf),
    /// Esc or a click outside.
    Closed,
}

/// What is known about the typed directory.
#[derive(Debug)]
enum Listing {
    /// The read is still running.
    Loading,
    Ready(DirListing),
    /// The directory does not exist or cannot be read.
    Missing,
}

/// Modal path picker over the filesystem.
pub struct FolderPicker {
    /// Where a relative typed path starts (the session folder).
    base: PathBuf,
    home: Option<PathBuf>,
    text: String,
    /// The directory `listing` describes (or is being read for).
    dir: PathBuf,
    listing: Listing,
    matches: Vec<Match>,
    /// 0 is "open this directory"; `n` is `matches[n - 1]`.
    selected: usize,
    input: gpui::Entity<InlineInput>,
    scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
    /// The running directory read; dropping it cancels the read's result.
    read_task: Option<Task<()>>,
    /// The remote host whose folders these are; `None` for this computer's disk.
    host: Option<String>,
}

impl EventEmitter<FolderPickerEvent> for FolderPicker {}

impl Focusable for FolderPicker {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FolderPicker {
    /// Opens on `start` (the session folder), listing it and focusing the input. On a remote
    /// host it opens on its recent folders with `start` typed in.
    pub fn new(
        start: PathBuf,
        source: FolderSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak = cx.weak_entity();
        let (weak_submit, weak_cancel) = (weak.clone(), weak.clone());
        let (host, listing) = match source {
            FolderSource::Disk => (None, Listing::Loading),
            FolderSource::Host { name, recent } => (
                Some(name),
                Listing::Ready(DirListing {
                    entries: host_folders(recent),
                    truncated: false,
                }),
            ),
        };
        let text = match &host {
            None => initial_text(&start),
            // Nothing typed: every recent folder shows. A relative `start`, or the root a remote
            // window stands in before it has a session, is no folder to offer.
            Some(_)
                if host_path(&start.to_string_lossy()).is_none_or(|dir| dir.parent().is_none()) =>
            {
                String::new()
            }
            Some(_) => initial_text(&start),
        };
        let placeholder = match &host {
            None => t!("overlay-folder-picker-placeholder-local"),
            Some(name) => t!("overlay-folder-picker-placeholder-remote", host = name),
        };
        let initial = text.clone();
        let input = cx.new(|cx| {
            let mut input = InlineInput::new(placeholder, cx)
                .on_change(move |text, window, cx| {
                    if let Some(entity) = weak.upgrade() {
                        entity.update(cx, |this, cx| this.set_text(text, window, cx));
                    }
                })
                .on_submit(move |_, window, cx| {
                    if let Some(entity) = weak_submit.upgrade() {
                        entity.update(cx, |this, cx| this.activate(window, cx));
                    }
                })
                .on_cancel(move |_, cx| {
                    if let Some(entity) = weak_cancel.upgrade() {
                        entity.update(cx, |_, cx| cx.emit(FolderPickerEvent::Closed));
                    }
                });
            input.set_text(initial, window, cx);
            input
        });
        input.focus_handle(cx).focus(window, cx);
        let mut picker = Self {
            base: start.clone(),
            home: home_dir(),
            text: String::new(),
            dir: start,
            listing,
            matches: Vec::new(),
            selected: 0,
            input,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            read_task: None,
            host,
        };
        picker.set_text(&text, window, cx);
        picker
    }

    /// The typed path changed: re-read the directory when it changed, else just re-filter.
    fn set_text(&mut self, text: &str, _window: &Window, cx: &mut Context<Self>) {
        if self.host.is_some() {
            // The host's folders are known up front; the typed path is the filter.
            self.text = text.to_owned();
            self.dir = host_path(text).unwrap_or_else(|| PathBuf::from(text.trim()));
            self.refilter(cx);
            return;
        }
        if self.text == text && self.read_task.is_some() {
            return;
        }
        self.text = text.to_owned();
        let (dir_part, _) = split_typed(text);
        let dir = resolve_dir(dir_part, &self.base, self.home.as_deref());
        if dir != self.dir || self.read_task.is_none() {
            self.dir = dir.clone();
            self.listing = Listing::Loading;
            self.read_task = Some(cx.spawn(async move |this, cx| {
                let read = cx
                    .background_spawn(async move { read_dir_capped(&dir, MAX_DIR_ENTRIES) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.listing = match read {
                        Ok(listing) => Listing::Ready(listing),
                        Err(_) => Listing::Missing,
                    };
                    this.refilter(cx);
                });
            }));
        }
        self.refilter(cx);
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let segment = match self.host {
            Some(_) => self.text.trim(),
            None => split_typed(&self.text).1,
        };
        self.matches = match &self.listing {
            Listing::Ready(listing) => filter_entries(&listing.entries, segment),
            Listing::Loading | Listing::Missing => Vec::new(),
        };
        self.selected = default_selection(segment, self.matches.len());
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Rows shown: the "open this directory" row plus the matches; none for a missing dir.
    pub(super) fn row_count(&self) -> usize {
        match self.listing {
            Listing::Missing => 0,
            Listing::Loading | Listing::Ready(_) => 1 + self.matches.len(),
        }
    }

    fn entries(&self) -> &[logic::DirEntryItem] {
        match &self.listing {
            Listing::Ready(listing) => &listing.entries,
            Listing::Loading | Listing::Missing => &[],
        }
    }

    fn set_input_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_text(text, window, cx));
        self.set_text(text, window, cx);
        self.input.focus_handle(cx).focus(window, cx);
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.row_count();
        if len == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn activate_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (dir_part, _) = split_typed(&self.text);
        let picked = match self.host {
            Some(_) => host_activation(row, &self.text, self.entries(), &self.matches),
            None => activation(row, &self.dir, dir_part, self.entries(), &self.matches),
        };
        match picked {
            Activation::Open(dir) => cx.emit(FolderPickerEvent::Open(dir)),
            Activation::Drill(text) => self.set_input_text(&text, window, cx),
            Activation::Nothing => {}
        }
    }

    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.row_count() > 0 {
            self.activate_row(self.selected, window, cx);
        }
    }

    fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A host's rows are whole paths, completed from nothing.
        let dir_part = match self.host {
            Some(_) => "",
            None => split_typed(&self.text).0,
        };
        if let Some(text) = tab_completion(self.selected, dir_part, self.entries(), &self.matches) {
            self.set_input_text(&text, window, cx);
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "pageup" => self.move_selection(-8, cx),
            "pagedown" => self.move_selection(8, cx),
            "tab" => self.complete(window, cx),
            "enter" => self.activate(window, cx),
            "escape" => cx.emit(FolderPickerEvent::Closed),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for FolderPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let placeholder = match &self.host {
            None => t!("overlay-folder-picker-placeholder-local"),
            Some(name) => t!("overlay-folder-picker-placeholder-remote", host = name),
        };
        self.input
            .update(cx, |input, _cx| input.set_placeholder(placeholder));
        let theme = cx.theme().clone();
        let (modal_w, modal_max_h, top_pad) =
            modal_dimensions(crate::frame::size(window, cx), false);
        let modal = div()
            .id(("folder-picker-modal", cx.entity_id()))
            .key_context(FOLDER_PICKER_KEY_CONTEXT)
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
            .child(render::header(&self.input, &theme))
            .child(render::body(self, modal_max_h, &theme, cx))
            .child(render::footer(self.host.is_some(), &theme));

        let scrim = div()
            .id(("folder-picker-scrim", cx.entity_id()))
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
                cx.listener(|_, _, _, cx| {
                    cx.emit(FolderPickerEvent::Closed);
                    cx.stop_propagation();
                }),
            )
            .child(modal);

        deferred(scrim).with_priority(10)
    }
}

/// The user's home folder for `~` expansion (`HOME` on Unix, `USERPROFILE` on Windows).
fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
#[path = "folder_picker/logic_tests.rs"]
mod logic_tests;
