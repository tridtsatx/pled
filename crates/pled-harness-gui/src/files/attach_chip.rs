//! The chip of an attached file or folder: a square marking its type, the name, and the size
//! with the type. The composer draws one for every file above the draft (removable); a sent
//! message draws its [`FileRef`]s the same way and, on this computer, opens a file with the
//! system's viewer.

use std::path::Path;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, MouseButton, SharedString, Window, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{FileKind, FileRef};

use crate::composer::chips::format_byte_size;
use crate::icons::{file_text_icon, folder_icon, image_icon, layers_icon};
use crate::theme::Theme;
use crate::widgets::tooltip::text_tooltip;

#[cfg(test)]
#[path = "attach_chip_tests.rs"]
mod attach_chip_tests;

/// Edge of the square that marks a file's type.
pub const MARK_EDGE: f32 = 40.0;

/// Opens the file or folder at the given index of the message.
pub type OnOpenFile = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// What a click on a sent file's chip does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipClick {
    /// The system's viewer opens it.
    Open,
    /// The file manager shows where it lies; nothing is opened.
    Reveal,
}

/// A file in the daemon's upload store came from a paired device: its name and extension are
/// the sender's (a right-to-left override can make `.exe` read as `.pdf`), so a click only
/// shows where it lies and never hands it to the system to open. Every other file is the
/// user's own.
pub fn click_of(path: &Path, uploads_dir: &Path) -> ChipClick {
    let windows = cfg!(windows);
    let resolved = |path: &Path| {
        let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        pled_harness_types::path_key_of(
            Path::new(&pled_harness_types::strip_verbatim(
                real.to_string_lossy().into_owned(),
            )),
            windows,
        )
    };
    if resolved(path).starts_with(resolved(uploads_dir)) {
        ChipClick::Reveal
    } else {
        ChipClick::Open
    }
}

/// How a type is drawn in its square: a vector icon, or the format's name for a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindMark {
    Folder,
    Text,
    Image,
    Archive,
    Badge(&'static str),
}

pub fn mark_of(kind: FileKind) -> KindMark {
    match kind {
        FileKind::Dir => KindMark::Folder,
        FileKind::Text => KindMark::Text,
        FileKind::Image => KindMark::Image,
        FileKind::Video => KindMark::Badge("VID"),
        FileKind::Audio => KindMark::Badge("AUD"),
        FileKind::Archive => KindMark::Archive,
        FileKind::Pdf => KindMark::Badge("PDF"),
        FileKind::Docx => KindMark::Badge("DOCX"),
        FileKind::Pptx => KindMark::Badge("PPTX"),
        FileKind::Xlsx => KindMark::Badge("XLSX"),
        FileKind::Binary => KindMark::Badge("BIN"),
    }
}

/// The type as a person reads it (`PDF`, `folder`, `text`).
pub fn kind_label(kind: FileKind) -> String {
    match kind {
        FileKind::Text => t!("composer-kind-text"),
        // Format names, the same in every language.
        FileKind::Pdf => "PDF".to_owned(),
        FileKind::Docx => "DOCX".to_owned(),
        FileKind::Pptx => "PPTX".to_owned(),
        FileKind::Xlsx => "XLSX".to_owned(),
        FileKind::Image => t!("composer-kind-image"),
        FileKind::Video => t!("composer-kind-video"),
        FileKind::Audio => t!("composer-kind-audio"),
        FileKind::Archive => t!("composer-kind-archive"),
        FileKind::Binary => t!("composer-kind-binary"),
        FileKind::Dir => t!("composer-kind-dir"),
    }
}

/// The second line of a chip: `2.1 MB · PDF`, or `folder`. What is not known is left out.
pub fn meta_label(size: Option<u64>, kind: Option<FileKind>) -> String {
    match (kind, size) {
        (Some(FileKind::Dir), _) => kind_label(FileKind::Dir),
        (Some(kind), Some(size)) => t!(
            "composer-attach-meta",
            size = format_byte_size(size),
            kind = kind_label(kind)
        ),
        (Some(kind), None) => kind_label(kind),
        (None, Some(size)) => t!("composer-attach-file-sized", size = format_byte_size(size)),
        (None, None) => t!("composer-attach-file"),
    }
}

/// The type a file's name alone settles, for a chip drawn before the daemon has seen the file:
/// a folder is one, any other name only when its extension says so.
pub fn kind_of_path(path: &Path, is_dir: bool) -> Option<FileKind> {
    if is_dir {
        return Some(FileKind::Dir);
    }
    FileKind::from_name(&path.file_name()?.to_string_lossy())
}

/// The square that marks the type of a file.
pub fn render_mark(mark: KindMark, theme: &Theme) -> AnyElement {
    let inner: AnyElement = match mark {
        KindMark::Folder => folder_icon(theme.fg_dim, px(18.0)).into_any_element(),
        KindMark::Text => file_text_icon(theme.fg_dim, px(18.0)).into_any_element(),
        KindMark::Image => image_icon(theme.fg_dim, px(18.0)).into_any_element(),
        KindMark::Archive => layers_icon(theme.fg_dim, px(18.0)).into_any_element(),
        KindMark::Badge(name) => div()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_dim)
            .child(name)
            .into_any_element(),
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(MARK_EDGE))
        .rounded(theme.radii.xs)
        .bg(theme.surface_2)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .child(inner)
        .into_any_element()
}

/// The name and the meta line next to a mark.
pub fn render_caption(name: String, meta: String, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_strong)
                .child(name),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(meta),
        )
        .into_any_element()
}

/// The files of the sent message `cell_id`: a row of chips. With `on_open` (a window of this
/// computer's own daemon) a click opens the file; without it (a remote host's file is not
/// here) the chips only show it.
pub fn render_file_row(
    cell_id: u64,
    files: &[FileRef],
    on_open: Option<OnOpenFile>,
    theme: &Theme,
) -> AnyElement {
    div()
        .id(("transcript-user-files", cell_id))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_start()
        .gap(theme.spacing.s6)
        .pb(theme.spacing.s2)
        .children(files.iter().enumerate().map(|(index, file)| {
            let chip = div()
                .id(("transcript-user-file", index as u64))
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .p(theme.spacing.s4)
                .max_w(px(300.0))
                .min_w_0()
                .overflow_hidden()
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(theme.line_strong)
                .bg(theme.surface)
                .child(render_mark(mark_of(file.kind), theme))
                .child(render_caption(
                    file.name.clone(),
                    meta_label(Some(file.size), Some(file.kind)),
                    theme,
                ));
            match &on_open {
                Some(on_open) => {
                    let on_open = on_open.clone();
                    let drag_path = crate::files::drag::absolute_local_path(&file.path, false);
                    let chip =
                        crate::files::drag::attach_external_file_drag(chip, drag_path, false, true);
                    chip.cursor_pointer()
                        .tooltip(text_tooltip(SharedString::from(file.path.clone())))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| {
                            on_open(index, window, cx);
                        })
                        .into_any_element()
                }
                None => chip.into_any_element(),
            }
        }))
        .into_any_element()
}
