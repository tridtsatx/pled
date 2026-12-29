//! The page walk shared by the rail's paged viewers (a tool call's whole output, a file): which
//! page is on screen, the offsets that lead back to the pages before it, and the one request in
//! flight. What a page holds is the viewer's; this knows only offsets.

use pled_harness_types::TOOL_OUTPUT_TAIL;

/// Where the viewer moves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageNav {
    /// The start.
    First,
    /// The page before the one on screen.
    Prev,
    /// The page after it.
    Next,
    /// The end.
    Last,
}

/// What a request in flight will do to the way back once its page arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    Open,
    Reload,
    Nav(PageNav),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    offset: u64,
    movement: Move,
}

/// The offset of the page on screen and where the next one starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
    offset: u64,
    next: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pager {
    /// Offsets of the pages before the one on screen, oldest first.
    back: Vec<u64>,
    at: Option<At>,
    pending: Option<Pending>,
    error: Option<String>,
}

impl Pager {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn is_loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Starts the first read; the offset to request, `None` when one is already in flight.
    pub fn open(&mut self) -> Option<u64> {
        self.begin(0, Move::Open)
    }

    /// Re-reads the current offset (or `0` if no page landed yet), preserving the back stack.
    pub fn reload(&mut self) -> Option<u64> {
        let offset = self.at.map_or(0, |at| at.offset);
        self.begin(offset, Move::Reload)
    }

    /// Whether the loaded content spans more than one page.
    pub fn is_multi_page(&self) -> bool {
        self.at.is_some_and(|at| at.offset > 0 || at.next.is_some())
    }

    /// The offset to request for `nav`, `None` when it leads nowhere or a read is in flight.
    pub fn go(&mut self, nav: PageNav) -> Option<u64> {
        if !self.can(nav) {
            return None;
        }
        let at = self.at?;
        let offset = match nav {
            PageNav::First => 0,
            PageNav::Prev => *self.back.last()?,
            PageNav::Next => at.next?,
            PageNav::Last => TOOL_OUTPUT_TAIL,
        };
        self.begin(offset, Move::Nav(nav))
    }

    /// Whether `nav` has somewhere to go from the page on screen.
    pub fn can(&self, nav: PageNav) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some(at) = self.at else {
            return false;
        };
        match nav {
            PageNav::First => at.offset > 0,
            PageNav::Prev => !self.back.is_empty(),
            PageNav::Next | PageNav::Last => at.next.is_some(),
        }
    }

    fn begin(&mut self, offset: u64, movement: Move) -> Option<u64> {
        if self.pending.is_some() {
            return None;
        }
        self.error = None;
        self.pending = Some(Pending { offset, movement });
        Some(offset)
    }

    /// The page at `offset` (next one at `next`) answered the request in flight; `false` when
    /// nothing was asked, and the page is to be dropped.
    pub fn land(&mut self, offset: u64, next: Option<u64>) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        match pending.movement {
            Move::Open | Move::Nav(PageNav::First | PageNav::Last) => self.back.clear(),
            Move::Reload => {}
            Move::Nav(PageNav::Prev) => {
                self.back.pop();
            }
            Move::Nav(PageNav::Next) => {
                if let Some(current) = self.at {
                    self.back.push(current.offset);
                }
            }
        }
        self.at = Some(At { offset, next });
        true
    }

    /// The request in flight failed; the page on screen stays.
    pub fn fail(&mut self, message: String) {
        self.pending = None;
        self.error = Some(message);
    }
}
