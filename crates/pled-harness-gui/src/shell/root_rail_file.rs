//! Interactive `MarkdownView` entity lifecycle, copy feedback, relative Markdown link
//! resolution, and drag edge-autoscroll for the Activity rail file viewer.

use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, SharedString, Subscription, Window, point, px,
};
use pled_harness_types::PathKind;

use crate::app::FileViewMode;
use crate::files::links::{file_name, is_document_preview_path};
use crate::markdown::{MarkdownView, MarkdownViewEvent};
use crate::widgets::autoscroll::{edge_scroll_velocity, frame_scroll_delta};
use crate::widgets::code_block::FindHighlight;

use super::layout::RailDetail;
use super::root::Shell;

/// Frame interval of the rail file drag autoscroll (30 fps; active only while dragging).
const AUTOSCROLL_FRAME: Duration = Duration::from_millis(33);

#[derive(Clone, Debug, PartialEq, Eq)]
struct RailFileViewKey {
    path: String,
    offset: u64,
    generation: u64,
    mode: FileViewMode,
}

/// Owned interactive view state for the currently displayed text file in the Activity rail.
/// Cleared whenever the file detail closes, switches to a non-text target, or the session resets.
pub(super) struct RailFileViewState {
    key: RailFileViewKey,
    pub(super) view: Entity<MarkdownView>,
    _sub: Subscription,
    selection_drag: bool,
    autoscroll_ticking: bool,
}

/// Tracks which copy action succeeded most recently for inline checkmark feedback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RailFileCopied {
    Content {
        path: String,
        offset: u64,
        generation: u64,
    },
    Path(String),
}

impl Shell {
    pub(super) fn clear_rail_file_view(&mut self) {
        self.rail_file_view = None;
        self.rail_file_copied = None;
    }

    pub(super) fn sync_rail_file_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.rail_detail, Some(RailDetail::File(_))) {
            self.clear_rail_file_view();
            return;
        }
        let next = {
            let app = self.app.read(cx);
            let Some(viewer) = app.file_viewer.as_ref() else {
                self.clear_rail_file_view();
                return;
            };
            let Some(page) = viewer.page() else {
                self.clear_rail_file_view();
                return;
            };
            if page.kind != PathKind::File || page.binary || page.text.is_empty() {
                self.clear_rail_file_view();
                return;
            }
            let key = RailFileViewKey {
                path: page.path.clone(),
                offset: page.offset,
                generation: viewer.generation(),
                mode: viewer.effective_view_mode(),
            };
            if self.rail_file_view.as_ref().is_some_and(|st| st.key == key) {
                return;
            }
            (key, page.text.clone())
        };

        let (key, text) = next;
        let preserve_scroll = self.rail_file_view.as_ref().is_some_and(|prev| {
            prev.key.path == key.path && prev.key.offset == key.offset && prev.key.mode == key.mode
        });
        match &self.rail_file_copied {
            Some(RailFileCopied::Content {
                path,
                offset,
                generation,
            }) if *path != key.path || *offset != key.offset || *generation != key.generation => {
                self.rail_file_copied = None;
            }
            Some(RailFileCopied::Path(path)) if *path != key.path => {
                self.rail_file_copied = None;
            }
            Some(_) | None => {}
        }

        if !preserve_scroll {
            self.rail_detail_scroll.set_offset(point(px(0.0), px(0.0)));
        }

        let mode = key.mode;
        let offset = key.offset;
        let path_for_lang = key.path.clone();
        let md_key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            key.path.hash(&mut h);
            offset.hash(&mut h);
            h.finish() as usize
        };
        let doc_preview = is_document_preview_path(&key.path) && key.offset == 0;
        let view = cx.new(|cx| match mode {
            FileViewMode::Rendered => MarkdownView::new(("rail-file-md", md_key), text, cx)
                .with_unselected_context_menu(true),
            FileViewMode::Source if doc_preview => {
                MarkdownView::new(("rail-file-doc", md_key), text, cx)
                    .with_unselected_context_menu(true)
            }
            FileViewMode::Source => MarkdownView::code(
                ("rail-file-code", md_key),
                text,
                Some(SharedString::from(file_name(&path_for_lang).to_owned())),
                offset == 0,
                1,
                cx,
            )
            .with_unselected_context_menu(true),
        });

        let doc_path = key.path.clone();
        let sub = cx.subscribe_in(
            &view,
            window,
            move |this, _, ev: &MarkdownViewEvent, window, cx| match ev {
                MarkdownViewEvent::SelectionContextMenu(menu_ev) => {
                    this.open_selection_menu(menu_ev, window, cx);
                }
                MarkdownViewEvent::LinkClicked(url) => {
                    if let Some(resolved) = resolve_markdown_file_link(&doc_path, url.as_ref()) {
                        this.open_link(&resolved, window, cx);
                    }
                }
                MarkdownViewEvent::SelectionDrag { active } => {
                    this.on_rail_file_selection_drag(*active, window, cx);
                }
            },
        );

        let had_rail_focus = self.rail_detail_focus.contains_focused(window, cx);
        self.rail_file_view = Some(RailFileViewState {
            key,
            view,
            _sub: sub,
            selection_drag: false,
            autoscroll_ticking: false,
        });
        if had_rail_focus {
            window.focus(&self.rail_detail_focus, cx);
        }
    }

    /// Applies or clears inline find highlights on the active rail file `MarkdownView`.
    pub(super) fn sync_rail_file_find(
        &mut self,
        highlight: Option<FindHighlight>,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.rail_file_view.as_ref() {
            state
                .view
                .update(cx, |mv, cx| mv.set_find_highlight(highlight, cx));
        }
    }

    pub(super) fn copy_rail_file_content(&mut self, cx: &mut Context<Self>) {
        let copied = {
            let app = self.app.read(cx);
            let Some(viewer) = app.file_viewer.as_ref() else {
                return;
            };
            let Some(page) = viewer.page() else {
                return;
            };
            if page.kind != PathKind::File || page.binary || page.text.is_empty() {
                return;
            }
            (
                page.text.clone(),
                RailFileCopied::Content {
                    path: page.path.clone(),
                    offset: page.offset,
                    generation: viewer.generation(),
                },
            )
        };
        cx.write_to_clipboard(ClipboardItem::new_string(copied.0));
        self.rail_file_copied = Some(copied.1);
        cx.notify();
    }

    pub(super) fn copy_rail_file_path(&mut self, cx: &mut Context<Self>) {
        let path = {
            let app = self.app.read(cx);
            let Some(viewer) = app.file_viewer.as_ref() else {
                return;
            };
            viewer.path().to_owned()
        };
        if path.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
        self.rail_file_copied = Some(RailFileCopied::Path(path));
        cx.notify();
    }

    pub(super) fn rail_file_copy_flags(&self, cx: &gpui::App) -> (bool, bool) {
        let Some(viewer) = self.app.read(cx).file_viewer.as_ref() else {
            return (false, false);
        };
        match &self.rail_file_copied {
            Some(RailFileCopied::Content {
                path,
                offset,
                generation,
            }) => {
                let matched = viewer.page().is_some_and(|page| {
                    page.path == *path
                        && page.offset == *offset
                        && viewer.generation() == *generation
                });
                (matched, false)
            }
            Some(RailFileCopied::Path(path)) => (false, viewer.path() == path.as_str()),
            None => (false, false),
        }
    }

    fn on_rail_file_selection_drag(
        &mut self,
        active: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.rail_file_view.as_mut() else {
            return;
        };
        if state.selection_drag == active {
            return;
        }
        state.selection_drag = active;
        if active && !state.autoscroll_ticking {
            state.autoscroll_ticking = true;
            cx.spawn_in(window, async move |this, cx| {
                let mut last = Instant::now();
                loop {
                    cx.background_executor().timer(AUTOSCROLL_FRAME).await;
                    let now = Instant::now();
                    let dt = now.saturating_duration_since(last);
                    last = now;
                    let more = this
                        .update_in(cx, |this, window, cx| {
                            this.rail_file_autoscroll_frame(dt, window, cx)
                        })
                        .unwrap_or(false);
                    if !more {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn rail_file_autoscroll_frame(
        &mut self,
        dt: Duration,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.rail_file_view.as_mut() else {
            return false;
        };
        if !state.selection_drag {
            state.autoscroll_ticking = false;
            return false;
        }
        let viewport = self.rail_detail_scroll.bounds();
        let velocity = edge_scroll_velocity(
            f32::from(window.mouse_position().y),
            f32::from(viewport.top()),
            f32::from(viewport.bottom()),
        );
        if velocity != 0.0 {
            let max_y = f32::from(self.rail_detail_scroll.max_offset().y).max(0.0);
            let mut offset = self.rail_detail_scroll.offset();
            let next_y =
                (f32::from(offset.y) - frame_scroll_delta(velocity, dt)).clamp(-max_y, 0.0);
            if (next_y - f32::from(offset.y)).abs() > f32::EPSILON {
                offset.y = px(next_y);
                self.rail_detail_scroll.set_offset(offset);
                cx.notify();
            }
        }
        true
    }
}

/// Resolves a clicked link from inside a rendered Markdown file at `doc_path`.
///
/// Pure lexical resolution: ignores empty strings and in-document `#anchors`, passes through
/// URLs and absolute/home paths untouched, and joins relative paths against `doc_path`'s parent
/// directory (collapsing `.` and `..` and keeping only `#L<digits>` line fragments).
pub(crate) fn resolve_markdown_file_link(doc_path: &str, url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    if trimmed.contains("://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("~/")
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || has_windows_drive(trimmed)
    {
        return Some(trimmed.to_owned());
    }

    let (raw_path, fragment) = match trimmed.split_once('#') {
        Some((path, frag)) => (path, Some(frag)),
        None => (trimmed, None),
    };
    if raw_path.is_empty() {
        return None;
    }

    let line_suffix = fragment
        .filter(|frag| {
            frag.strip_prefix('L').is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            })
        })
        .map(|frag| format!("#{frag}"))
        .unwrap_or_default();

    let joined = join_relative_to_parent(doc_path, raw_path);
    Some(format!("{joined}{line_suffix}"))
}

fn has_windows_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

fn join_relative_to_parent(doc_path: &str, rel_path: &str) -> String {
    let use_backslash = doc_path.contains('\\') && !doc_path.contains('/');
    let norm_doc = doc_path.replace('\\', "/");
    let norm_rel = rel_path.replace('\\', "/");

    let parent = match norm_doc.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((dir, _)) => dir,
        None => "",
    };

    let (prefix, start_rest): (String, &str) = if let Some(rest) = norm_parent_drive(parent) {
        rest
    } else if let Some(rest) = parent.strip_prefix('/') {
        ("/".to_owned(), rest)
    } else {
        (String::new(), parent)
    };

    let mut segments: Vec<&str> = Vec::new();
    for seg in start_rest.split('/').chain(norm_rel.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = segments.last()
                    && *last != ".."
                {
                    segments.pop();
                } else if prefix.is_empty() {
                    segments.push("..");
                }
            }
            other => segments.push(other),
        }
    }

    let out = format!("{prefix}{}", segments.join("/"));
    if use_backslash {
        out.replace('/', "\\")
    } else {
        out
    }
}

fn norm_parent_drive(parent: &str) -> Option<(String, &str)> {
    let bytes = parent.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = &parent[..2];
        let rest = parent[2..].strip_prefix('/').unwrap_or(&parent[2..]);
        Some((format!("{drive}/"), rest))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "root_rail_file_tests.rs"]
mod root_rail_file_tests;
