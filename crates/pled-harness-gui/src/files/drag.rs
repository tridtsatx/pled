//! Outbound OS file drag-and-drop (`ExternalDragPayload::Files`).
//!
//! Uses a custom [`DraggedFile`] marker type (never `ExternalPaths`) so dropping a dragged
//! chip or card inside Pled's own composer never re-attaches it back into the draft.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    App, Context, ExternalDragPayload, FileDragPaths, Render, SharedString,
    StatefulInteractiveElement, Window, div, px,
};

use crate::icons::{file_text_icon, folder_icon};
use crate::theme::ActiveTheme as _;

/// Internal drag marker carried alongside an [`ExternalDragPayload::Files`] payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedFile {
    pub path: PathBuf,
    pub label: SharedString,
    pub is_dir: bool,
}

impl DraggedFile {
    pub fn new(path: PathBuf, is_dir: bool) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Some(Self {
            path,
            label: SharedString::from(name),
            is_dir,
        })
    }

    pub fn external_payload(&self) -> ExternalDragPayload {
        ExternalDragPayload::Files(FileDragPaths::new([(self.path.clone(), self.is_dir)]))
    }
}

struct DraggedFilePreview {
    label: SharedString,
    is_dir: bool,
}

impl Render for DraggedFilePreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let icon = if self.is_dir {
            folder_icon(theme.fg_dim, px(13.0)).into_any_element()
        } else {
            file_text_icon(theme.fg_dim, px(13.0)).into_any_element()
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s6)
            .px(theme.spacing.s8)
            .py(theme.spacing.s4)
            .max_w(px(260.0))
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.surface_2)
            .shadow(vec![theme.shadow_pop.clone()])
            .font_family(theme.fonts.ui.clone())
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_strong)
            .child(icon)
            .child(div().min_w_0().truncate().child(self.label.clone()))
    }
}

/// Attaches outbound OS file drag onto `el` when `path` is a local absolute path.
/// Relative paths and remote sessions (`local == false`) are left unchanged.
pub fn attach_external_file_drag<E: StatefulInteractiveElement>(
    el: E,
    path: Option<PathBuf>,
    is_dir: bool,
    local: bool,
) -> E {
    if !local {
        return el;
    }
    let Some(dragged) = path.and_then(|p| DraggedFile::new(p, is_dir)) else {
        return el;
    };
    el.on_drag(dragged, |item, _, _, cx| {
        cx.new(|_| DraggedFilePreview {
            label: item.label.clone(),
            is_dir: item.is_dir,
        })
    })
    .external_drag_payload(|item: &DraggedFile, _: &mut Window, _: &mut App| {
        Some(item.external_payload())
    })
}

/// Helper for parsing a string path into an absolute `PathBuf`.
pub fn absolute_local_path(raw: &str, remote: bool) -> Option<PathBuf> {
    if remote {
        return None;
    }
    let path = Path::new(raw);
    path.is_absolute().then(|| path.to_path_buf())
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod drag_tests;
