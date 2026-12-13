//! The hub level (`MenuId::Root`, §4.1): one `Submenu` row per section with a
//! live summary in the right column. `Settings`/`Theme`/`Model` are `Item`
//! rows instead — `enter` swaps the menu for their own screen (the settings
//! screen, the bottom pickers) rather than pushing a level.

use pled_harness_i18n::t;

use crate::state::AppState;

use super::model::{Detail, DetailLine, MenuRow, RowId};
use super::stack::MenuStack;
use super::view::{MenuId, MenuUiState, MenuView};

/// The hub view — rebuilt per frame from live state.
pub fn view(state: &AppState, _ui: &MenuUiState) -> MenuView {
    let mut view = MenuView::new(MenuId::Root);
    view.rows = vec![
        item(
            "settings",
            t!("tui-menu-root-settings"),
            settings_summary(state),
            t!("tui-menu-root-settings-hint"),
        ),
        submenu(
            "plugins",
            t!("tui-menu-root-plugins"),
            plugins_summary(state),
            MenuId::Plugins,
        ),
        submenu("mcp", "MCP", mcp_summary(state), MenuId::Mcp),
        submenu(
            "skills",
            t!("tui-menu-root-skills"),
            skills_summary(state),
            MenuId::Skills,
        ),
        submenu(
            "keys",
            t!("tui-menu-root-keys"),
            keys_summary(state),
            MenuId::Keys,
        ),
        item(
            "theme",
            t!("tui-menu-root-theme"),
            Some(state.config.theme.name.clone()),
            t!("tui-menu-root-theme-hint"),
        ),
        item(
            "model",
            t!("tui-menu-root-model"),
            Some(model_summary(state)),
            t!("tui-menu-root-model-hint"),
        ),
        submenu(
            "sessions",
            t!("tui-menu-root-sessions"),
            sessions_summary(state),
            MenuId::Sessions,
        ),
        submenu(
            "files",
            t!("tui-menu-root-files"),
            files_summary(state),
            MenuId::Files,
        ),
        submenu(
            "background",
            t!("tui-menu-root-background"),
            background_summary(state),
            MenuId::Background,
        ),
        submenu("git", "Git", git_summary(state), MenuId::Git),
        submenu("import", t!("tui-menu-root-import"), None, MenuId::Import),
        submenu(
            "remote",
            t!("tui-menu-root-remote"),
            remote_summary(state),
            MenuId::Remote,
        ),
        submenu("help", t!("tui-menu-root-help"), None, MenuId::Help),
    ];
    view
}

/// `enter` on a hub `Item` row. The caller drops the menu stack because these
/// set `state.focus`.
pub fn on_row(
    state: &mut AppState,
    _stack: &mut MenuStack,
    _ui: &mut MenuUiState,
    row: &RowId,
) -> Vec<crate::keys::Action> {
    match row.as_str() {
        "settings" => {
            crate::ui::settings_ui::open(state);
            vec![]
        }
        "theme" => crate::commands::open_theme_picker(state),
        "model" => crate::commands::open_model_picker(state),
        _ => vec![],
    }
}

fn submenu(id: &str, label: impl Into<String>, right: Option<String>, target: MenuId) -> MenuRow {
    MenuRow::Submenu {
        id: RowId::new(id),
        label: label.into(),
        right,
        target,
    }
}

fn item(
    id: &str,
    label: impl Into<String>,
    right: Option<String>,
    hint: impl Into<String>,
) -> MenuRow {
    MenuRow::Item {
        id: RowId::new(id),
        mark: Default::default(),
        label: label.into(),
        right,
        detail: Detail {
            lines: vec![DetailLine::Text(hint.into())],
            ..Detail::default()
        },
    }
}

/// "68 fields · 3 changed" — action entries (`keys`, `mcp.servers`,
/// `theme.overrides`) are commands, not settings, so they count in neither.
fn settings_summary(state: &AppState) -> Option<String> {
    let entries: Vec<_> = pled_harness_config::registry::all_settings()
        .iter()
        .filter(|e| {
            !matches!(
                e.kind,
                pled_harness_config::registry::SettingKind::Action { .. }
            )
        })
        .collect();
    let total = entries.len();
    let changed = entries
        .iter()
        .filter(|e| pled_harness_config::registry::is_modified(&state.config, e))
        .count();
    if changed == 0 {
        Some(t!("tui-menu-root-settings-summary", total = total))
    } else {
        Some(t!(
            "tui-menu-root-settings-summary-changed",
            total = total,
            changed = changed
        ))
    }
}

fn plugins_summary(state: &AppState) -> Option<String> {
    let n = state.plugins.len();
    let m = state.marketplace.len();
    if n == 0 && m == 0 {
        None
    } else if m == 0 {
        Some(t!("tui-menu-root-plugins-installed", count = n))
    } else {
        Some(t!(
            "tui-menu-root-plugins-available",
            installed = n,
            available = m
        ))
    }
}

/// "4 · 1 failed" (§4.1) — the daemon's server list when it has landed, else
/// the configured count while the first `ListMcpServers` is in flight; the
/// failed tail shows only when there is something to report.
fn mcp_summary(state: &AppState) -> Option<String> {
    let n = state.mcp_servers.len().max(state.config.mcp.servers.len());
    if n == 0 {
        return None;
    }
    let failed = state
        .mcp_servers
        .iter()
        .filter(|s| s.status == "failed")
        .count();
    if failed == 0 {
        Some(format!("{n}"))
    } else {
        Some(t!("tui-menu-root-mcp-failed", total = n, failed = failed))
    }
}

fn skills_summary(state: &AppState) -> Option<String> {
    let n: u32 = state.plugins.iter().map(|p| p.skill_dirs).sum();
    (n > 0).then(|| t!("tui-menu-root-skills-summary", count = n))
}

/// `link · N device(s)` once the daemon reported its remote control; nothing before.
fn remote_summary(state: &AppState) -> Option<String> {
    let status = state.core.remote_status.as_deref()?;
    let link = match status.link {
        pled_harness_types::RemoteLinkState::Off if status.enabled => {
            t!("tui-menu-remote-link-connecting")
        }
        pled_harness_types::RemoteLinkState::Off => t!("tui-menu-remote-link-off"),
        pled_harness_types::RemoteLinkState::Connecting => {
            t!("tui-menu-remote-link-connecting")
        }
        pled_harness_types::RemoteLinkState::Connected => {
            t!("tui-menu-remote-link-connected")
        }
        pled_harness_types::RemoteLinkState::Retrying => t!("tui-menu-remote-link-retrying"),
    };
    Some(t!(
        "tui-menu-remote-status",
        link = link,
        devices = status.devices.len()
    ))
}

fn keys_summary(state: &AppState) -> Option<String> {
    let n = state.config.keys.bindings.len();
    (n > 0).then(|| t!("tui-menu-root-keys-summary", count = n))
}

fn model_summary(state: &AppState) -> String {
    state
        .model()
        .map(|r| r.to_string())
        .unwrap_or_else(|| t!("common-default"))
}

fn sessions_summary(state: &AppState) -> Option<String> {
    let n = state.sessions.len();
    (n > 0).then(|| t!("tui-menu-root-sessions-summary", count = n))
}

/// "5 files · +120 −30" (§5.5's aggregate on the hub row) — plain `N files`
/// while no tool call carried a `DiffStat` yet.
fn files_summary(state: &AppState) -> Option<String> {
    let (n, added, removed) = state.files.totals();
    if n == 0 {
        None
    } else if added + removed == 0 {
        Some(t!("tui-menu-root-files-summary", count = n))
    } else {
        Some(t!(
            "tui-menu-root-files-summary-diff",
            count = n,
            added = added,
            removed = removed
        ))
    }
}

fn background_summary(state: &AppState) -> Option<String> {
    let n = state.rail.running_task_count();
    (n > 0).then(|| t!("tui-menu-root-background-summary", count = n))
}

/// `N commits · branch` once history is loaded (§5.10); the bare branch
/// while nothing is loaded yet, `None` outside a repo.
fn git_summary(state: &AppState) -> Option<String> {
    let n = state.git.commits.len();
    let branch = state.meta.as_ref().and_then(|m| m.git_branch.as_deref());
    match (n, branch) {
        (0, None) => None,
        (0, Some(b)) => Some(b.to_string()),
        (n, Some(b)) => Some(t!(
            "tui-menu-root-git-summary-branch",
            count = n,
            branch = b
        )),
        (n, None) => Some(t!("tui-menu-root-git-summary", count = n)),
    }
}
