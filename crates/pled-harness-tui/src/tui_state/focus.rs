//! Interaction modes and overlays (spec §5): the `Focus` layer stack's types,
//! the panel/agent targeting queries built on them, and the `/analyze` page
//! opener.

use pled_harness_i18n::t;
use pled_harness_types::{AgentId, Event, TranscriptKind};

pub use pled_harness_app::state::PanelTarget;

use crate::state::{AppState, RailState};

/// Interaction modes (spec §5). Layers are removed one at a time by `esc`.
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    Normal,
    /// `alt+↓` pressed: the rail lists agents, one is highlighted.
    SelectAgent {
        index: usize,
    },
    /// Panel open on an agent or task.
    Panel {
        target: PanelTarget,
        follow: bool,
        follow_paused: bool,
    },
    /// Slash pickers and other overlays.
    Overlay(Overlay),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
    EffortPicker {
        index: usize,
    },
    ModePicker {
        index: usize,
    },
    /// Questions the model asked. The turn is waiting on the answers, so
    /// this overlay owns the keyboard until the queue in `state.questions`
    /// is empty — the questions and the per-question picker state live
    /// there, not on the layer, so several pending asks can be walked.
    QuestionPicker,
    ThemePicker {
        index: usize,
        original_theme: Box<pled_harness_render::Theme>,
        original_name: String,
        step: ThemePickerStep,
        user_themes: Vec<String>,
    },
    /// Plan + agents on the `Tiny` tier.
    RailOverlay {
        selected: AgentId,
    },
    /// The menu base (§3): the stack of levels plus the UI state of the one on
    /// screen. An empty stack means closed — `keys` restores `Focus::Normal`.
    /// Every central submenu (`MenuId`) lives inside this variant.
    Menu {
        stack: crate::ui::menu::MenuStack,
        ui: crate::ui::menu::MenuUiState,
    },
    /// The central model palette (`/model`, `/login`, Alt+Z): fuzzy search,
    /// models grouped by provider, inline sign-in and the effort ladder of
    /// the highlighted model.
    ModelPalette {
        palette: crate::ui::model_palette::ModelPalette,
    },
    /// The settings screen: tabs, the tab's groups, the group's
    /// `setting  value` rows, a fixed description block, and a search across
    /// every tab.
    Settings {
        ui: crate::ui::settings::SettingsState,
    },
    /// The Shift Shift search (spec §3): one ranked list over commands,
    /// settings, themes, models, sessions, files, keys and the hub.
    Search {
        search: crate::ui::search::SearchState,
    },
    /// The `ctrl+r` history search: fuzzy over the prompt and `!` history,
    /// Enter puts the entry into the prompt.
    HistorySearch {
        search: crate::ui::history_search::HistorySearch,
    },
    /// The `/analyze` page. Reachable only when the client was started with
    /// `--analyze-mode`: the report is a reading of work the daemon did, and
    /// offering it unconditionally would put a scorecard in front of someone
    /// who never asked for one.
    Analyze {
        view: crate::ui::analyze::AnalyzeView,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemePickerStep {
    SelectTheme,
    SelectBase,
}

impl AppState {
    /// Whether a subagent (or task) takes over the conversation column instead of
    /// splitting it. Task output always splits: it is read against the chat.
    pub fn agent_replaces_dialog(&self) -> bool {
        self.config.ui.agent_view == pled_harness_types::config::AgentView::Replace
            && matches!(self.panel_agent_target(), Some(PanelTarget::Agent(_)))
    }

    /// The panel's current target, whether it came from focus or from a previous
    /// selection that is still open.
    pub fn panel_agent_target(&self) -> Option<PanelTarget> {
        match &self.focus {
            Focus::Panel { target, .. } => Some(target.clone()),
            _ => self.panel.target.clone(),
        }
    }

    pub fn agent_is_interesting(&self, agent: &AgentId) -> bool {
        if agent.is_main() {
            return true;
        }
        if matches!(
            self.panel_agent_target(),
            Some(PanelTarget::Agent(ref id)) if id == agent
        ) {
            return true;
        }
        match &self.focus {
            Focus::Panel {
                target: PanelTarget::Agent(id),
                ..
            } => id == agent,
            Focus::SelectAgent { index } => {
                self.selectable_agent_id(*index).as_ref() == Some(agent)
            }
            Focus::Overlay(Overlay::RailOverlay { selected }) => selected == agent,
            _ => false,
        }
    }

    pub fn event_is_interesting(&self, event: &Event) -> bool {
        match event {
            Event::TextDelta { agent, .. } | Event::ReasoningDelta { agent, .. } => {
                self.agent_is_interesting(agent)
            }
            Event::ItemAdded(item) | Event::ItemUpdated(item) => {
                item.agent.is_main()
                    || self.agent_is_interesting(&item.agent)
                    || matches!(&item.kind, TranscriptKind::ToolCall { .. })
            }
            _ => true,
        }
    }

    fn selectable_agent_id(&self, index: usize) -> Option<AgentId> {
        selectable_agent_id_in(&self.rail, index)
    }

    /// How long the `/analyze` page is and how much of it fits, for the scroll
    /// keys. Built here rather than in the key handler because the row count
    /// needs the report *and* the width, and both live on the state.
    pub fn analyze_geometry(&self) -> (usize, usize) {
        let Some(report) = &self.analyze_report else {
            return (0, 0);
        };
        // The page is a centred overlay; approximating it with the full screen
        // is close enough for a scroll bound and avoids threading a `Rect`
        // through the key handler.
        let area = ratatui::layout::Rect::new(0, 0, self.cols, self.rows);
        let width = usize::from(area.width.saturating_sub(2));
        let rows =
            crate::ui::analyze::rows::build(report, width, &self.render_options(area.width)).len();
        (rows, crate::ui::analyze::visible_rows(area))
    }

    /// Open the `/analyze` page. Gated on `--analyze-mode`, and saying so when
    /// it is off is the whole point: a command that silently does nothing is
    /// worse than one that explains itself.
    pub fn open_analyze(&mut self) {
        if !self.analyze_mode {
            self.push_notice(t!("app-cmd-analyze-needs-flag"));
            return;
        }
        self.focus = Focus::Overlay(Overlay::Analyze {
            view: crate::ui::analyze::AnalyzeView::default(),
        });
        self.dirty = true;
    }
}

pub(crate) fn selectable_agent_id_in(rail: &RailState, index: usize) -> Option<AgentId> {
    if rail.agents.is_empty() {
        return None;
    }
    let has_main = rail.agents.iter().any(|agent| agent.id.is_main());
    let sub_index = index.saturating_sub(if has_main { 1 } else { 0 });
    if index == 0 {
        return Some(AgentId::main());
    }
    rail.agents
        .iter()
        .filter(|agent| !agent.id.is_main())
        .nth(sub_index)
        .map(|agent| agent.id.clone())
}
