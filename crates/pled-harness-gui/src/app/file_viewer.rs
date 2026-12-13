//! The read-only file viewer a file link opens in the rail: one bounded page of a text file (or
//! a folder's first entries), read through the daemon (`Request::ReadPath`) so a remote window
//! shows the host's file. The page walk is the output viewer's ([`Pager`]).
//!
//! Owner: `AppModel`, one viewer at most. Memory: the page on screen, at most
//! `MAX_TOOL_OUTPUT_PAGE_BYTES` of text or `MAX_DIR_ENTRIES` entries. Dropped when the viewer
//! closes or the session is left.

use pled_harness_i18n::t;
use pled_harness_types::{PathKind, PathPage};

use super::output_viewer::format_bytes;
use super::pager::{PageNav, Pager};

#[derive(Clone, Debug, PartialEq)]
pub struct FileViewer {
    /// The path as the link named it (what the daemon resolves and the reply echoes).
    pub asked: String,
    pager: Pager,
    page: Option<PathPage>,
}

impl FileViewer {
    pub fn new(asked: String) -> Self {
        Self {
            asked,
            pager: Pager::default(),
            page: None,
        }
    }

    pub fn page(&self) -> Option<&PathPage> {
        self.page.as_ref()
    }

    pub fn pager(&self) -> &Pager {
        &self.pager
    }

    pub fn open(&mut self) -> Option<u64> {
        self.pager.open()
    }

    pub fn go(&mut self, nav: PageNav) -> Option<u64> {
        self.pager.go(nav)
    }

    /// The reply to the request in flight; a page for another path, or nothing asked, is
    /// dropped (`false`).
    pub fn apply(&mut self, page: PathPage) -> bool {
        if page.asked != self.asked || !self.pager.land(page.offset, page.next) {
            return false;
        }
        self.page = Some(page);
        true
    }

    pub fn fail(&mut self, message: String) {
        self.pager.fail(message);
    }

    /// The resolved path once a page arrived, else the path as asked.
    pub fn path(&self) -> &str {
        self.page.as_ref().map_or(&self.asked, |page| &page.path)
    }

    /// The line over the page: where it sits in the file, or what is happening instead.
    pub fn status(&self) -> String {
        let loading = self.pager.is_loading();
        let Some(page) = &self.page else {
            return if loading {
                t!("shell-viewer-loading")
            } else {
                t!("shell-viewer-nothing")
            };
        };
        let label = match page.kind {
            PathKind::Dir => {
                let more = if page.more_entries { "+" } else { "" };
                t!(
                    "shell-viewer-items",
                    count = page.entries.len(),
                    more = more
                )
            }
            PathKind::File if page.binary => {
                t!("shell-viewer-binary", size = format_bytes(page.total_bytes))
            }
            PathKind::File if page.offset == 0 && page.next.is_none() => {
                format_bytes(page.total_bytes)
            }
            PathKind::File => t!(
                "shell-viewer-range",
                from = format_bytes(page.offset),
                to = format_bytes(page.offset + page.text.len() as u64),
                total = format_bytes(page.total_bytes),
            ),
        };
        if loading {
            t!("shell-viewer-label-loading", label = label)
        } else {
            label
        }
    }
}

#[cfg(test)]
#[path = "file_viewer_tests.rs"]
mod file_viewer_tests;
