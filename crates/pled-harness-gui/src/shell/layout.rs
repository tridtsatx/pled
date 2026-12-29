//! Width-driven docking breakpoints and rail card visibility rules for [`super::Shell`].

use std::collections::HashSet;

use pled_harness_app::state::{FilesState, RailState};
use pled_harness_types::{AgentId, CallId, TaskId, UsageTotals};

/// Viewport width below which the left sidebar docks off-canvas as a slide-over drawer.
pub const SIDEBAR_DOCK_PX: f32 = 1180.0;

/// Docked left sidebar width; mirrors `theme.layout.sidebar_w`.
pub const SIDEBAR_W_PX: f32 = 240.0;

/// Default Activity rail width (double-click on the resize handle restores it).
pub const RAIL_DEFAULT_W_PX: f32 = 340.0;

/// Default width of the rail's detail column when it docks as a second column (the file
/// viewer's screenshot and code want more than the overview). Double-click on its handle
/// restores it.
pub const RAIL_DETAIL_DEFAULT_W_PX: f32 = 440.0;

/// Narrowest the Activity rail may be dragged or squeezed to.
pub const RAIL_MIN_W_PX: f32 = 240.0;

/// Widest the Activity rail may be dragged to.
pub const RAIL_MAX_W_PX: f32 = 960.0;

/// Width the center column keeps when the rail grows or the window shrinks; below
/// `RAIL_MIN_W_PX + CENTER_MIN_W_PX` the rail stays at its minimum and the center takes
/// whatever is left (the rail never turns into an overlay).
pub const CENTER_MIN_W_PX: f32 = 360.0;

/// Viewport width at or above which an open rail detail splits into a second docked column
/// (only when both rail columns still leave the center its minimum width).
pub const RAIL_SPLIT_PX: f32 = 1800.0;

/// Viewport width below which the topbar context meter switches to its compact single-stat pill.
pub const METER_COMPACT_PX: f32 = 1200.0;

/// Viewport width below which the topbar breadcrumb drops the project prefix.
pub const BREADCRUMB_PROJECT_PX: f32 = 1000.0;

/// Viewport width below which the topbar git branch chip hides to preserve breathing room.
pub const BRANCH_CHIP_PX: f32 = 1100.0;

/// Active primary workspace view inside the center pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActiveView {
    #[default]
    Chat,
    Context,
    Settings,
    Usage,
}

/// Which off-canvas drawer is currently open when viewport width prevents docking.
/// The Activity rail never becomes a drawer: it always docks beside the center column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveDrawer {
    Sidebar,
}

/// Active drill-down view inside the right rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RailDetail {
    Agent(AgentId),
    Task(TaskId),
    FileDiff(String),
    /// The whole output of one tool call of the main agent, paged (`OutputViewer`).
    ToolOutput(CallId),
    /// A file or folder a link named, read-only (`FileViewer`): the path as the link had it.
    File(String),
    /// Live WebView preview of `url` (optional `source_file` jumps back to `RailDetail::File`).
    WebPreview {
        url: String,
        source_file: Option<String>,
    },
}

/// Pure width-driven docking and chrome responsiveness layout computed from viewport width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayout {
    pub can_dock_sidebar: bool,
    pub sidebar_docked: bool,
    pub rail_docked: bool,
    /// The viewport leaves room for the rail at its minimum width beside the center column.
    /// The standalone shell docks the rail regardless (the center takes what is left); an
    /// embedded panel, usually much narrower, hides the rail when it does not fit.
    pub rail_fits: bool,
    /// Effective width of the rail overview, already clamped.
    pub rail_w: f32,
    /// Effective width of the detail column, already clamped: its own when it docks as a second
    /// column (`rail_split`), else the rail's, which it replaces.
    pub rail_detail_w: f32,
    pub rail_split: bool,
    pub sidebar_drawer: bool,
    pub meter_compact: bool,
    pub show_project_crumb: bool,
    pub show_branch_chip: bool,
}

impl DockLayout {
    /// Computes docking state from `viewport_w`, user visibility preferences, active drawer,
    /// whether a rail detail view is open, and the user's preferred rail and detail widths.
    pub fn compute(
        viewport_w: f32,
        sidebar_pref: bool,
        rail_pref: bool,
        drawer: Option<ActiveDrawer>,
        rail_detail_open: bool,
        rail_w_pref: f32,
        detail_w_pref: f32,
    ) -> Self {
        let can_dock_sidebar = viewport_w >= SIDEBAR_DOCK_PX;
        let sidebar_docked = can_dock_sidebar && sidebar_pref;
        let sidebar_drawer = !can_dock_sidebar && drawer == Some(ActiveDrawer::Sidebar);
        let room = rail_room(viewport_w, sidebar_docked);
        let rail_w = clamp_rail_width(rail_w_pref, room);
        // What is left beside the rail once the center has its minimum.
        let detail_room = room - rail_w;
        let rail_split = rail_pref
            && rail_detail_open
            && viewport_w >= RAIL_SPLIT_PX
            && detail_room >= RAIL_MIN_W_PX;
        let rail_detail_w = if rail_split {
            clamp_rail_width(detail_w_pref, detail_room)
        } else {
            rail_w
        };

        Self {
            can_dock_sidebar,
            sidebar_docked,
            rail_docked: rail_pref,
            rail_fits: room >= RAIL_MIN_W_PX,
            rail_w,
            rail_detail_w,
            rail_split,
            sidebar_drawer,
            meter_compact: viewport_w < METER_COMPACT_PX,
            show_project_crumb: viewport_w >= BREADCRUMB_PROJECT_PX,
            show_branch_chip: viewport_w >= BRANCH_CHIP_PX,
        }
    }
}

/// Horizontal space the rail may take while the center keeps [`CENTER_MIN_W_PX`].
pub fn rail_room(viewport_w: f32, sidebar_docked: bool) -> f32 {
    let sidebar = if sidebar_docked { SIDEBAR_W_PX } else { 0.0 };
    viewport_w - sidebar - CENTER_MIN_W_PX
}

/// Clamps a requested rail width to `[RAIL_MIN_W_PX, RAIL_MAX_W_PX]` and to `room`, never
/// below the minimum; non-finite input falls back to the default. Rounded to whole pixels.
pub fn clamp_rail_width(requested: f32, room: f32) -> f32 {
    let requested = if requested.is_finite() {
        requested
    } else {
        RAIL_DEFAULT_W_PX
    };
    requested
        .min(RAIL_MAX_W_PX)
        .min(room)
        .max(RAIL_MIN_W_PX)
        .round()
}

/// The rail cards the user collapsed, by card id. A `Card` keeps its open flag in window
/// state that is dropped once the card is not drawn, and a detail view replaces the
/// overview: the flag would reset on every trip into a detail and back. The shell keeps
/// this set for the life of the window instead.
#[derive(Clone, Debug, Default)]
pub struct RailCollapsed(HashSet<&'static str>);

impl RailCollapsed {
    pub fn is_open(&self, card: &'static str) -> bool {
        !self.0.contains(card)
    }

    pub fn set_open(&mut self, card: &'static str, open: bool) {
        if open {
            self.0.remove(card);
        } else {
            self.0.insert(card);
        }
    }
}

/// Which activity rail cards have real protocol data to display.
///
/// Cards without protocol backing stay hidden rather than rendering placeholder content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RailCardVisibility {
    pub plan: bool,
    pub agents: bool,
    pub background: bool,
    pub changes: bool,
    pub context: bool,
}

impl RailCardVisibility {
    /// Evaluates card visibility from live `RailState`, `FilesState`, the meter `usage`
    /// (`usage_meters::meter_usage`), and `turn_active`.
    pub fn from_state(
        rail: &RailState,
        files: &FilesState,
        usage: &UsageTotals,
        turn_active: bool,
    ) -> Self {
        let has_subagents = rail.agents.iter().any(|agent| !agent.id.is_main());
        let has_active_agents = rail.agents.iter().any(|agent| agent.status.is_active());
        let has_background_tasks = rail.tasks.iter().any(|task| task.backgrounded);
        let has_changes = files
            .rows
            .iter()
            .any(|row| row.kinds.has_edit() || row.kinds.has_write() || row.has_diff);
        let has_context = usage.context_window.is_some() || usage.context_tokens > 0;

        Self {
            plan: !rail.plan.is_empty(),
            agents: has_subagents
                || (has_active_agents && !rail.agents.is_empty())
                || (turn_active && !rail.agents.is_empty()),
            background: has_background_tasks,
            changes: has_changes,
            context: has_context,
        }
    }

    pub fn any_visible(self) -> bool {
        self.plan || self.agents || self.background || self.changes || self.context
    }
}
