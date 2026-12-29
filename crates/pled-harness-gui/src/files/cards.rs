//! The card a handed-over file (`pled://file/<path>`) is drawn as under its message: icon by kind,
//! name, size or item count. Pure model; `transcript::link_strip` draws it.

use pled_harness_i18n::t;
use pled_harness_types::{PathKind, PathStat};

use super::links::{FileKind, file_kind, file_name, file_url};
use crate::app::output_viewer::format_bytes;

/// Cards and web links one message shows at most (the rest stay links in the text).
pub const MAX_CARDS: usize = 8;
pub const MAX_WEB_LINKS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    Dir,
    File(FileKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileCard {
    /// Where the path resolved (absolute, on the daemon's machine).
    pub path: String,
    pub line: Option<u32>,
    pub name: String,
    pub kind: CardKind,
    /// `12.4 KiB`, `3 items`.
    pub meta: String,
}

impl FileCard {
    pub fn from_stat(stat: &PathStat, line: Option<u32>) -> Self {
        let kind = match stat.kind {
            PathKind::Dir => CardKind::Dir,
            PathKind::File => CardKind::File(file_kind(&stat.path)),
        };
        Self {
            path: stat.path.clone(),
            line,
            name: file_name(&stat.path).to_owned(),
            kind,
            meta: size_label(stat),
        }
    }

    /// The link a click on the card follows (`Shell::open_link`).
    pub fn link(&self) -> String {
        let mut url = file_url(&self.path);
        if let Some(line) = self.line {
            url.push_str(&format!("#L{line}"));
        }
        url
    }

    /// The page a preview shoots: an HTML file's `file://` URL.
    pub fn preview_url(&self) -> Option<String> {
        match self.kind {
            CardKind::File(FileKind::Html) => Some(file_url(&self.path)),
            CardKind::File(
                FileKind::Text
                | FileKind::Pdf
                | FileKind::Docx
                | FileKind::Pptx
                | FileKind::Xlsx
                | FileKind::Image
                | FileKind::Video
                | FileKind::Audio,
            )
            | CardKind::Dir => None,
        }
    }

    /// Short uppercase format badge for document and media cards (`PDF`, `DOCX`, `VID`, ...).
    pub fn badge_label(&self) -> Option<&'static str> {
        match self.kind {
            CardKind::Dir => None,
            CardKind::File(kind) => kind_badge(kind),
        }
    }
}

/// Short uppercase badge text for a [`FileKind`], if it uses a distinct format square.
pub fn kind_badge(kind: FileKind) -> Option<&'static str> {
    match kind {
        FileKind::Pdf => Some("PDF"),
        FileKind::Docx => Some("DOCX"),
        FileKind::Pptx => Some("PPTX"),
        FileKind::Xlsx => Some("XLSX"),
        FileKind::Video => Some("VID"),
        FileKind::Audio => Some("AUD"),
        FileKind::Text | FileKind::Image | FileKind::Html => None,
    }
}

/// Localized short label for a [`FileKind`] badge or preview chip.
pub fn kind_label(kind: FileKind) -> Option<String> {
    match kind {
        FileKind::Pdf => Some("PDF".to_owned()),
        FileKind::Docx => Some("DOCX".to_owned()),
        FileKind::Pptx => Some("PPTX".to_owned()),
        FileKind::Xlsx => Some("XLSX".to_owned()),
        FileKind::Video => Some(t!("composer-kind-video")),
        FileKind::Audio => Some(t!("composer-kind-audio")),
        FileKind::Text | FileKind::Image | FileKind::Html => None,
    }
}

/// A file's size, or a folder's item count.
pub fn size_label(stat: &PathStat) -> String {
    match stat.kind {
        PathKind::File => format_bytes(stat.bytes),
        PathKind::Dir => {
            if stat.entries_capped {
                t!("transcript-file-dir-items-capped", count = stat.entries)
            } else {
                t!("transcript-file-dir-items", count = stat.entries)
            }
        }
    }
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod cards_tests;
