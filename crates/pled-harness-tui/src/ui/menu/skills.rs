//! The attached session's skills, populated by `Reply::Skills`.

use pled_harness_app::commands::SlashCommand;
use pled_harness_i18n::t;

use crate::state::AppState;

use super::model::{Detail, DetailLine, Mark, MenuRow, RowId};
use super::view::{EmptyState, MenuId, MenuUiState, MenuView};

pub fn view(_state: &AppState, _ui: &MenuUiState) -> MenuView {
    let mut view = MenuView::new(MenuId::Skills);
    view.rows = SlashCommand::session_skills()
        .iter()
        .map(|skill| {
            let mut detail = Detail::default();
            if !skill.description.is_empty() {
                detail
                    .lines
                    .push(DetailLine::Text(skill.description.clone()));
            }
            MenuRow::Item {
                id: RowId::new(format!("skill:{}", skill.name)),
                mark: Mark::Ok,
                label: skill.name.clone(),
                right: None,
                detail,
            }
        })
        .collect();
    view.empty = EmptyState::new(
        t!("tui-menu-skills-unavailable"),
        t!("tui-menu-skills-unavailable-hint"),
    );
    view
}
