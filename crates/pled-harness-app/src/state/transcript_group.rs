//! Exploration-group folding rules shared by frontends and the transcript view.
//!
//! Two or more consecutive read-only exploration calls fold into one compact
//! group. Grouping is purely a view: the cells, history and events are
//! untouched.

use std::collections::{HashSet, VecDeque};
use std::ops::Range;

use pled_harness_types::TranscriptKind;
use pled_harness_types::transcript::ToolStatus;

use super::{Cell, CellKind};

/// Member rows a group shows; older members fold into a `… N more` row.
pub const MAX_GROUP_ROWS: usize = 8;

/// The read-only exploration tools that fold, with the noun each one counts
/// as in the group's tally.
pub const EXPLORE_TOOLS: [(&str, &str, &str); 5] = [
    ("read", "read", "reads"),
    ("grep", "search", "searches"),
    ("glob", "search", "searches"),
    ("ls", "list", "lists"),
    ("symbols", "lookup", "lookups"),
];

/// One block of the transcript view: a cell drawn on its own, or a run of
/// cells drawn as one group. Indices are positions in the transcript's cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Cell(usize),
    Group(Range<usize>),
}

/// The header rows of a group drawn last frame (`lines`, content lines) and
/// the first and last cell it folds. A click there opens the whole group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupHead {
    pub lines: Range<usize>,
    pub first: u64,
    pub last: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Member,
    Transparent,
    Breaker,
}

pub fn noun_of(tool: &str) -> Option<(&'static str, &'static str)> {
    EXPLORE_TOOLS
        .iter()
        .find(|(name, _, _)| *name == tool)
        .map(|(_, one, many)| (*one, *many))
}

/// `open`: the cell is expanded, so it draws its own full cell.
fn role(cell: &Cell, open: bool, thinking: bool) -> Role {
    match &cell.kind {
        CellKind::Item(TranscriptKind::ToolCall {
            name,
            status: ToolStatus::Ok | ToolStatus::Running,
            ..
        }) if !open && noun_of(name).is_some() => Role::Member,
        CellKind::Item(TranscriptKind::Reasoning { .. }) if !thinking => Role::Transparent,
        CellKind::Item(_)
        | CellKind::Gap
        | CellKind::BackgroundResult(_)
        | CellKind::WarnBlock(_) => Role::Breaker,
    }
}

/// Cut the cells into the blocks the view draws: every maximal run of two
/// or more members (with only invisible cells between them) is one group,
/// everything else is a cell of its own.
pub fn segments<'a>(
    cells: impl Iterator<Item = &'a Cell>,
    expanded: &HashSet<u64>,
    thinking: bool,
) -> Vec<Segment> {
    let roles: Vec<Role> = cells
        .map(|cell| role(cell, expanded.contains(&cell.id), thinking))
        .collect();
    let mut out = Vec::with_capacity(roles.len());
    let mut i = 0;
    while i < roles.len() {
        match run_end(&roles, i) {
            Some(end) => {
                out.push(Segment::Group(i..end));
                i = end;
            }
            None => {
                out.push(Segment::Cell(i));
                i += 1;
            }
        }
    }
    out
}

/// One past the last member of the run that starts at `start`, when a run of
/// two or more members starts there. Trailing invisible cells stay outside.
fn run_end(roles: &[Role], start: usize) -> Option<usize> {
    if roles.get(start) != Some(&Role::Member) {
        return None;
    }
    let mut members = 0usize;
    let mut end = start;
    for (i, role) in roles.iter().enumerate().skip(start) {
        match role {
            Role::Member => {
                members += 1;
                end = i + 1;
            }
            Role::Transparent => {}
            Role::Breaker => break,
        }
    }
    (members >= 2).then_some(end)
}

/// The run the cell at `index` belongs to, expansion aside — what a toggle
/// on any of its cells acts on. `None` when it is in no run of two or more.
pub fn run_around(cells: &VecDeque<Cell>, index: usize, thinking: bool) -> Option<Range<usize>> {
    group_around(cells, index, &HashSet::new(), thinking)
}

/// The group the cell at `index` is drawn in with `expanded` open — `None`
/// when it is drawn as its own cell.
pub fn group_around(
    cells: &VecDeque<Cell>,
    index: usize,
    expanded: &HashSet<u64>,
    thinking: bool,
) -> Option<Range<usize>> {
    segments(cells.iter(), expanded, thinking)
        .into_iter()
        .find_map(|segment| match segment {
            Segment::Group(range) => range.contains(&index).then_some(range),
            Segment::Cell(_) => None,
        })
}

/// Ids of the tool calls among `range`.
pub fn member_ids(cells: &VecDeque<Cell>, range: Range<usize>) -> Vec<u64> {
    cells
        .range(range)
        .filter(|cell| matches!(cell.kind, CellKind::Item(TranscriptKind::ToolCall { .. })))
        .map(|cell| cell.id)
        .collect()
}

/// A group with a running member redraws every frame; a finished one can be cached.
pub fn has_running(cells: &VecDeque<Cell>, range: Range<usize>) -> bool {
    cells.range(range).any(|cell| {
        matches!(
            cell.kind,
            CellKind::Item(TranscriptKind::ToolCall {
                status: ToolStatus::Running,
                ..
            })
        )
    })
}
