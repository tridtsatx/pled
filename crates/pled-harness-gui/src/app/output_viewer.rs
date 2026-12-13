//! The full-output viewer behind a tool row's `Show all`.
//!
//! A row shows at most [`crate::transcript::tools::MAX_EXPANDED_LINES`] lines of what a call
//! printed; the whole output stays with the daemon (the command's spool, else the stored
//! result) and is read from it one page at a time (`Request::ReadToolOutput`). This is the
//! client's side of that: which page is on screen, the offsets that lead back to the pages
//! before it, and the request in flight.
//!
//! Owner: `AppModel`, one viewer at most. Memory: the one page on screen, never more than
//! `MAX_TOOL_OUTPUT_PAGE_BYTES` of text plus its lines. Dropped when the viewer closes, the
//! session is left, or its context is cleared.

use pled_harness_i18n::t;
use pled_harness_types::{AgentId, CallId, TaskId, ToolOutputPage};

use super::pager::{PageNav, Pager};
use crate::transcript::tools::strip_ansi;

/// One page as the viewer draws it: the daemon's page, its text cut into display lines.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedPage {
    pub page: ToolOutputPage,
    /// ANSI-stripped lines of `page.text`.
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutputViewer {
    pub agent: AgentId,
    pub call_id: CallId,
    pager: Pager,
    page: Option<LoadedPage>,
}

impl OutputViewer {
    pub fn new(agent: AgentId, call_id: CallId) -> Self {
        Self {
            agent,
            call_id,
            pager: Pager::default(),
            page: None,
        }
    }

    pub fn page(&self) -> Option<&LoadedPage> {
        self.page.as_ref()
    }

    /// The page walk: what the navigation bar draws.
    pub fn pager(&self) -> &Pager {
        &self.pager
    }

    pub fn error(&self) -> Option<&str> {
        self.pager.error()
    }

    pub fn is_loading(&self) -> bool {
        self.pager.is_loading()
    }

    /// The task the page on screen was read from; `None` while loading, or when the page is
    /// the stored result.
    pub fn task(&self) -> Option<&TaskId> {
        self.page
            .as_ref()
            .and_then(|loaded| loaded.page.task.as_ref())
    }

    /// Starts the first read; the offset to request, `None` when one is already in flight.
    pub fn open(&mut self) -> Option<u64> {
        self.pager.open()
    }

    /// The offset to request for `nav`, `None` when it leads nowhere or a read is in flight.
    pub fn go(&mut self, nav: PageNav) -> Option<u64> {
        self.pager.go(nav)
    }

    /// Whether `nav` has somewhere to go from the page on screen.
    pub fn can(&self, nav: PageNav) -> bool {
        self.pager.can(nav)
    }

    /// The reply to the request in flight. A page that answers nothing asked (another call,
    /// a request already given up on) is dropped; `true` when it was taken.
    pub fn apply(&mut self, page: ToolOutputPage) -> bool {
        if page.call_id != self.call_id || !self.pager.land(page.offset, page.next) {
            return false;
        }
        let lines = strip_ansi(&page.text).lines().map(str::to_owned).collect();
        self.page = Some(LoadedPage { page, lines });
        true
    }

    /// The request in flight failed; the page on screen stays.
    pub fn fail(&mut self, message: String) {
        self.pager.fail(message);
    }

    /// `bytes 64 KiB – 128 KiB of 372 KiB`, plus where the page came from.
    pub fn range_label(&self) -> Option<String> {
        let loaded = self.page.as_ref()?;
        let page = &loaded.page;
        let end = page.offset + page.text.len() as u64;
        let (from, to, total) = (
            format_bytes(page.offset),
            format_bytes(end),
            format_bytes(page.total_bytes),
        );
        Some(if page.task.is_some() {
            t!("shell-viewer-range", from = from, to = to, total = total)
        } else {
            t!(
                "shell-viewer-range-stored",
                from = from,
                to = to,
                total = total
            )
        })
    }
}

/// Bytes the way a log reader wants them: exact below 1 KiB, then KiB or MiB.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    if bytes < KIB {
        t!("shell-size-bytes", value = bytes.to_string())
    } else if bytes < MIB {
        t!(
            "shell-size-kib",
            value = format!("{:.1}", bytes as f64 / KIB as f64)
        )
    } else {
        t!(
            "shell-size-mib",
            value = format!("{:.1}", bytes as f64 / MIB as f64)
        )
    }
}

#[cfg(test)]
#[path = "output_viewer_tests.rs"]
mod output_viewer_tests;
