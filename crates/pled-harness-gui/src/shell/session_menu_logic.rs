//! Pure model of the sidebar's context menus (a session, a selection of sessions, a project
//! header): their actions, item lists and the "empty session" rule behind the bulk delete.

use std::path::PathBuf;

use gpui::SharedString;
use pled_harness_i18n::{key, t};
use pled_harness_types::SessionId;

use crate::overlays::context_menu::MenuItemSpec;
use crate::overlays::sessions::{SessionEntry, SessionStatus};

/// Summary of spoiler state across the sidebar's sessions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpoilerSummary {
    pub any_spoilered: bool,
    pub all_spoilered: bool,
}

impl SpoilerSummary {
    pub fn from_entries(entries: &[SessionEntry], all_mode: bool) -> Self {
        let any_spoilered = all_mode || entries.iter().any(|e| e.spoilered);
        let all_spoilered = if entries.is_empty() {
            all_mode
        } else {
            entries.iter().all(|e| e.spoilered)
        };
        Self {
            any_spoilered,
            all_spoilered,
        }
    }
}

/// What a row of a sidebar context menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionMenuAction {
    Rename,
    Clone,
    OpenInNewWindow,
    Pin,
    Unpin,
    Archive,
    Spoiler,
    Reveal,
    SpoilerAll,
    RevealAll,
    Delete,
    CopyId,
    OpenFolder,
    DeleteEmpty,
    PinProject,
    UnpinProject,
}

impl SessionMenuAction {
    pub fn key(self) -> &'static str {
        match self {
            Self::Rename => key!("shell-menu-rename"),
            Self::Clone => key!("shell-menu-clone"),
            Self::OpenInNewWindow => key!("shell-menu-open-in-new-window"),
            Self::Pin => key!("shell-menu-pin"),
            Self::Unpin => key!("shell-menu-unpin"),
            Self::Archive => key!("shell-menu-archive"),
            Self::Spoiler => key!("shell-menu-spoiler"),
            Self::Reveal => key!("shell-menu-reveal"),
            Self::SpoilerAll => key!("shell-menu-spoiler-all"),
            Self::RevealAll => key!("shell-menu-reveal-all"),
            Self::Delete => key!("shell-menu-delete"),
            Self::CopyId => key!("shell-menu-copy-id"),
            Self::OpenFolder => key!("shell-menu-open-folder"),
            Self::DeleteEmpty => key!("shell-menu-delete-empty"),
            Self::PinProject => key!("shell-menu-pin-project"),
            Self::UnpinProject => key!("shell-menu-unpin-project"),
        }
    }

    pub fn label(self) -> String {
        pled_harness_i18n::tr(self.key())
    }
}

/// What the menu was opened on.
#[derive(Clone, Debug)]
pub enum MenuTarget {
    Session {
        id: SessionId,
        title: String,
        cwd: PathBuf,
        pinned: bool,
        busy: bool,
        spoilered: bool,
    },
    /// Several selected sessions; `ids` are the ones Archive and Delete may act on (the open
    /// or working ones are left out, as the single menu disables them for those).
    /// `all_ids` includes busy/current sessions for client-side actions like Spoiler/Reveal.
    Selection {
        ids: Vec<SessionId>,
        all_ids: Vec<SessionId>,
        any_spoilered: bool,
        all_spoilered: bool,
    },
    Project {
        cwd: PathBuf,
        pinned: bool,
    },
}

impl MenuTarget {
    pub fn session(entry: &SessionEntry) -> Self {
        Self::Session {
            id: entry.meta.id.clone(),
            title: entry.meta.title(),
            cwd: entry.meta.cwd.clone(),
            pinned: entry.meta.pinned,
            busy: is_busy(entry),
            spoilered: entry.spoilered,
        }
    }

    /// The selected `entries` (in the order given), or a plain session menu for a lone one.
    pub fn selection(entries: &[&SessionEntry]) -> Self {
        match entries {
            [only] => Self::session(only),
            many => Self::Selection {
                ids: many
                    .iter()
                    .filter(|entry| !is_busy(entry))
                    .map(|entry| entry.meta.id.clone())
                    .collect(),
                all_ids: many.iter().map(|entry| entry.meta.id.clone()).collect(),
                any_spoilered: many.iter().any(|entry| entry.spoilered),
                all_spoilered: !many.is_empty() && many.iter().all(|entry| entry.spoilered),
            },
        }
    }
}

/// Open in the GUI or running something: the daemon refuses to delete it.
pub fn is_busy(entry: &SessionEntry) -> bool {
    entry.is_current || entry.status != SessionStatus::Idle
}

/// A session nobody wrote to: no first prompt, no name, not the open one, not busy.
/// The daemon's list carries no message count, so the first prompt is the signal.
pub fn is_empty_session(entry: &SessionEntry) -> bool {
    entry.meta.first_prompt.is_none()
        && entry.meta.name.is_none()
        && !entry.is_current
        && entry.status == SessionStatus::Idle
}

/// Ids of every empty session in `entries`.
pub fn empty_session_ids(entries: &[SessionEntry]) -> Vec<SessionId> {
    entries
        .iter()
        .filter(|entry| is_empty_session(entry))
        .map(|entry| entry.meta.id.clone())
        .collect()
}

/// What a delete of `target` removes and the question that confirms it; `None` when there is
/// nothing it may delete (a busy session, an empty selection, a project).
pub fn delete_prompt(target: &MenuTarget) -> Option<(Vec<SessionId>, String)> {
    match target {
        MenuTarget::Session { busy: true, .. } | MenuTarget::Project { .. } => None,
        MenuTarget::Session {
            id,
            title,
            spoilered,
            ..
        } => {
            let shown_title = if *spoilered {
                t!("shell-spoiler-hidden-title")
            } else {
                title.clone()
            };
            Some((
                vec![id.clone()],
                t!("shell-menu-confirm-delete-one", title = shown_title),
            ))
        }
        MenuTarget::Selection { ids, .. } if ids.is_empty() => None,
        MenuTarget::Selection { ids, .. } => Some((
            ids.clone(),
            t!("shell-menu-confirm-delete-many", count = ids.len()),
        )),
    }
}

/// The confirmation for deleting `empty` sessions at once.
pub fn delete_empty_prompt(empty: &[SessionId]) -> String {
    t!("shell-menu-confirm-delete-empty", count = empty.len())
}

/// `"Archive 3"`, `"Spoiler 3"`, `"Reveal 3"`, `"Delete 3…"`.
fn counted(action: SessionMenuAction, count: usize) -> SharedString {
    let text = match action {
        SessionMenuAction::Archive => t!("shell-menu-archive-count", count = count),
        SessionMenuAction::Spoiler => t!("shell-menu-spoiler-count", count = count),
        SessionMenuAction::Reveal => t!("shell-menu-reveal-count", count = count),
        SessionMenuAction::Delete
        | SessionMenuAction::Rename
        | SessionMenuAction::Clone
        | SessionMenuAction::OpenInNewWindow
        | SessionMenuAction::Pin
        | SessionMenuAction::Unpin
        | SessionMenuAction::SpoilerAll
        | SessionMenuAction::RevealAll
        | SessionMenuAction::CopyId
        | SessionMenuAction::OpenFolder
        | SessionMenuAction::DeleteEmpty
        | SessionMenuAction::PinProject
        | SessionMenuAction::UnpinProject => t!("shell-menu-delete-count", count = count),
    };
    SharedString::from(text)
}

/// The menu rows for `target`. Delete and Archive stay off for a session that is open or
/// working; the bulk row shows its count and is off when there is nothing to delete. "Open
/// folder" is left out unless `open_folder` (a remote host's folders are not on this computer).
#[cfg(test)]
pub fn menu_items(
    target: &MenuTarget,
    empty_count: usize,
    open_folder: bool,
) -> Vec<MenuItemSpec<SessionMenuAction>> {
    menu_items_with_options(
        target,
        empty_count,
        SpoilerSummary::default(),
        open_folder,
        true,
    )
}

/// Same as [`menu_items`], additionally controlling spoiler summary actions and whether
/// "Open in new window" is offered (standalone windows only; embedded hosts manage their own).
pub fn menu_items_with_options(
    target: &MenuTarget,
    empty_count: usize,
    spoilers: SpoilerSummary,
    open_folder: bool,
    open_in_new_window: bool,
) -> Vec<MenuItemSpec<SessionMenuAction>> {
    let mut items = all_menu_items(target, empty_count, spoilers);
    if !open_folder {
        items.retain(|item| !matches!(item.action, SessionMenuAction::OpenFolder));
    }
    if !open_in_new_window {
        items.retain(|item| !matches!(item.action, SessionMenuAction::OpenInNewWindow));
    }
    items
}

fn all_menu_items(
    target: &MenuTarget,
    empty_count: usize,
    spoilers: SpoilerSummary,
) -> Vec<MenuItemSpec<SessionMenuAction>> {
    let row = |action: SessionMenuAction, enabled: bool, separator_before: bool| MenuItemSpec {
        action,
        label: action.label().into(),
        shortcut: None,
        enabled,
        separator_before,
    };
    let bulk_empty = row(SessionMenuAction::DeleteEmpty, empty_count > 0, false);
    match target {
        MenuTarget::Session {
            pinned,
            busy,
            spoilered,
            ..
        } => {
            let mut items = vec![
                row(SessionMenuAction::Rename, true, false),
                row(SessionMenuAction::Clone, true, false),
                row(SessionMenuAction::OpenInNewWindow, true, false),
                row(
                    if *pinned {
                        SessionMenuAction::Unpin
                    } else {
                        SessionMenuAction::Pin
                    },
                    true,
                    false,
                ),
                row(SessionMenuAction::Archive, !*busy, false),
                row(
                    if *spoilered {
                        SessionMenuAction::Reveal
                    } else {
                        SessionMenuAction::Spoiler
                    },
                    true,
                    true,
                ),
            ];
            if !spoilers.all_spoilered {
                items.push(row(SessionMenuAction::SpoilerAll, true, false));
            }
            if spoilers.any_spoilered {
                items.push(row(SessionMenuAction::RevealAll, true, false));
            }
            items.extend([
                row(SessionMenuAction::CopyId, true, true),
                row(SessionMenuAction::OpenFolder, true, false),
                row(SessionMenuAction::Delete, !*busy, true),
                bulk_empty,
            ]);
            items
        }
        MenuTarget::Selection {
            ids,
            all_ids,
            any_spoilered,
            all_spoilered,
        } => {
            let any = !ids.is_empty();
            let mut archive = row(SessionMenuAction::Archive, any, false);
            archive.label = counted(SessionMenuAction::Archive, ids.len());
            let mut items = vec![archive];
            if !all_ids.is_empty() {
                let mut sep = true;
                if !*all_spoilered {
                    let mut spoiler = row(SessionMenuAction::Spoiler, true, sep);
                    spoiler.label = counted(SessionMenuAction::Spoiler, all_ids.len());
                    items.push(spoiler);
                    sep = false;
                }
                if *any_spoilered {
                    let mut reveal = row(SessionMenuAction::Reveal, true, sep);
                    reveal.label = counted(SessionMenuAction::Reveal, all_ids.len());
                    items.push(reveal);
                }
            }
            let mut delete = row(SessionMenuAction::Delete, any, true);
            delete.label = counted(SessionMenuAction::Delete, ids.len());
            items.push(delete);
            items.push(bulk_empty);
            items
        }
        MenuTarget::Project { pinned, .. } => vec![
            row(
                if *pinned {
                    SessionMenuAction::UnpinProject
                } else {
                    SessionMenuAction::PinProject
                },
                true,
                false,
            ),
            row(SessionMenuAction::OpenFolder, true, false),
        ],
    }
}

#[cfg(test)]
#[path = "session_menu_logic_tests.rs"]
mod session_menu_logic_tests;
