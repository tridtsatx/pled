//! Full-screen `EmptySessionView` shown before the first message of a new session:
//! project/git/model summary, injected context files, recent project sessions,
//! and keyboard shortcuts.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Render, ScrollHandle,
    SharedString, Window, div, px,
};
use pled_harness_i18n::t;
use pled_harness_types::{Effort, SessionId, SessionMeta};

use crate::icons::git_branch_icon;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Scrollbar, spoiler_frame_driver};

use super::empty_session_blocks::{
    render_context_block, render_recent_block, render_shortcuts_block,
};
use super::first_run::compact_home_path;

/// Shortcut action triggered from the shortcuts footer in [`EmptySessionView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyShortcutAction {
    CommandPalette,
    Shortcuts,
    ModelPicker,
    CycleEffort,
    CycleMode,
    Sessions,
    SlashCommands,
    MentionFiles,
}

/// Events emitted by [`EmptySessionView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptySessionEvent {
    OpenContextFile(SharedString),
    OpenSession(SessionId),
    BrowseSessions,
    TriggerShortcut(EmptyShortcutAction),
}

/// File or directory automatically placed in the agent's initial context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextFileEntry {
    pub path: SharedString,
    pub description: SharedString,
    pub is_dir: bool,
}

impl ContextFileEntry {
    pub fn file(path: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self {
            path: path.into(),
            description: description.into(),
            is_dir: false,
        }
    }

    pub fn dir(path: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self {
            path: path.into(),
            description: description.into(),
            is_dir: true,
        }
    }
}

/// Recent session entry for the current project directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentSessionItem {
    pub id: SessionId,
    pub title: SharedString,
    pub age: SharedString,
    pub spoilered: bool,
}

impl RecentSessionItem {
    /// Extracts up to `limit` non-current sessions matching `cwd`, newest first.
    pub fn from_metas(
        metas: &[SessionMeta],
        cwd: &Path,
        current_id: Option<&SessionId>,
        now_ms: u64,
        limit: usize,
    ) -> Vec<Self> {
        let mut filtered: Vec<&SessionMeta> = metas
            .iter()
            .filter(|m| m.cwd == cwd && current_id != Some(&m.id))
            .collect();
        filtered.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
        filtered
            .into_iter()
            .take(limit)
            .map(|m| Self {
                id: m.id.clone(),
                title: SharedString::from(m.title()),
                age: SharedString::from(format_relative_age(m.updated_at_ms, now_ms)),
                spoilered: false,
            })
            .collect()
    }
}

/// Shortcut hint pill displayed at the bottom of [`EmptySessionView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptySessionShortcut {
    pub keys: Vec<SharedString>,
    pub label: SharedString,
    pub action: EmptyShortcutAction,
}

impl EmptySessionShortcut {
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                keys: vec!["/".into()],
                label: t!("settings-empty-session-shortcut-commands").into(),
                action: EmptyShortcutAction::SlashCommands,
            },
            Self {
                keys: vec!["@".into()],
                label: t!("settings-empty-session-shortcut-files").into(),
                action: EmptyShortcutAction::MentionFiles,
            },
            Self {
                keys: vec!["Alt".into(), "M".into()],
                label: t!("settings-empty-session-shortcut-model").into(),
                action: EmptyShortcutAction::ModelPicker,
            },
            Self {
                keys: vec!["Alt".into(), "E".into()],
                label: t!("settings-empty-session-shortcut-effort").into(),
                action: EmptyShortcutAction::CycleEffort,
            },
            Self {
                keys: vec!["Shift".into(), "Tab".into()],
                label: t!("settings-empty-session-shortcut-mode").into(),
                action: EmptyShortcutAction::CycleMode,
            },
            Self {
                keys: vec!["Ctrl".into(), "K".into()],
                label: t!("settings-empty-session-shortcut-palette").into(),
                action: EmptyShortcutAction::CommandPalette,
            },
            Self {
                keys: vec!["Ctrl".into(), "/".into()],
                label: t!("settings-empty-session-shortcut-shortcuts").into(),
                action: EmptyShortcutAction::Shortcuts,
            },
        ]
    }
}

/// Caller-supplied snapshot for [`EmptySessionView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptySessionInput {
    pub project_name: SharedString,
    pub cwd: PathBuf,
    pub git_branch: Option<SharedString>,
    pub git_dirty: Option<bool>,
    pub model_label: SharedString,
    pub effort: Option<Effort>,
    pub context_files: Vec<ContextFileEntry>,
    pub recent_sessions: Vec<RecentSessionItem>,
    pub shortcuts: Vec<EmptySessionShortcut>,
    /// Beginner Mode hides context files, git branch, effort, and shortcut pills.
    pub beginner_mode: bool,
}

impl Default for EmptySessionInput {
    fn default() -> Self {
        Self {
            project_name: t!("settings-empty-session-project-default").into(),
            cwd: PathBuf::from("."),
            git_branch: None,
            git_dirty: None,
            model_label: t!("settings-empty-session-model-none").into(),
            effort: None,
            context_files: Vec::new(),
            recent_sessions: Vec::new(),
            shortcuts: EmptySessionShortcut::defaults(),
            beginner_mode: false,
        }
    }
}

impl EmptySessionInput {
    /// Builds an [`EmptySessionInput`] from a [`SessionMeta`] header.
    pub fn from_meta(
        meta: &SessionMeta,
        context_files: Vec<ContextFileEntry>,
        recent_sessions: Vec<RecentSessionItem>,
    ) -> Self {
        let project_name = derive_project_name(&meta.cwd);
        Self {
            project_name: SharedString::from(project_name),
            cwd: meta.cwd.clone(),
            git_branch: meta
                .git_branch
                .as_deref()
                .map(|b| SharedString::from(b.to_owned())),
            git_dirty: meta.git_dirty,
            model_label: SharedString::from(meta.model.display_name()),
            effort: Some(meta.effort),
            context_files,
            recent_sessions,
            shortcuts: EmptySessionShortcut::defaults(),
            beginner_mode: false,
        }
    }
}

/// Derives a concise directory name for a project path.
pub fn derive_project_name(cwd: &Path) -> String {
    cwd.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| compact_home_path(cwd))
}

/// Formats the header subtitle (`branch · clean/dirty · model, effort X`).
pub fn format_session_subtitle(input: &EmptySessionInput) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(branch) = &input.git_branch {
        parts.push(branch.to_string());
    }
    match input.git_dirty {
        Some(true) => parts.push(t!("settings-empty-session-git-dirty")),
        Some(false) => parts.push(t!("settings-empty-session-git-clean")),
        None => {}
    }
    let model_part = match input.effort {
        Some(effort) => t!(
            "settings-empty-session-subtitle-model-effort",
            model = input.model_label.to_string(),
            effort = effort.as_str()
        ),
        None => input.model_label.to_string(),
    };
    parts.push(model_part);
    parts.join(" · ")
}

/// Formats a past epoch millisecond timestamp relative to `now_ms`.
pub fn format_relative_age(ts_ms: u64, now_ms: u64) -> String {
    if ts_ms == 0 {
        return "—".to_owned();
    }
    let secs = now_ms.saturating_sub(ts_ms) / 1_000;
    if secs < 60 {
        t!("settings-empty-session-age-now")
    } else if secs < 3_600 {
        t!("settings-empty-session-age-minutes", count = secs / 60)
    } else if secs < 86_400 {
        t!("settings-empty-session-age-hours", count = secs / 3_600)
    } else if secs < 172_800 {
        t!("settings-empty-session-age-yesterday")
    } else if secs < 2_592_000 {
        t!("settings-empty-session-age-days", count = secs / 86_400)
    } else {
        t!(
            "settings-empty-session-age-months",
            count = secs / 2_592_000
        )
    }
}

/// Full-screen empty-session view rendered inside the transcript pane prior to turn 1.
pub struct EmptySessionView {
    pub(super) input: EmptySessionInput,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<EmptySessionEvent> for EmptySessionView {}

impl Focusable for EmptySessionView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EmptySessionView {
    /// Creates an [`EmptySessionView`] from `input`.
    pub fn new(input: EmptySessionInput, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            input,
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Updates the displayed project/context/recent-session snapshot.
    pub fn set_input(&mut self, input: EmptySessionInput, cx: &mut Context<Self>) {
        self.input = input;
        cx.notify();
    }
}

impl Render for EmptySessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let animate_spoilers =
            window.is_window_active() && self.input.recent_sessions.iter().any(|s| s.spoilered);
        let beginner = self.input.beginner_mode;
        let subtitle = if beginner {
            self.input.model_label.to_string()
        } else {
            format_session_subtitle(&self.input)
        };

        let content = div()
            .w_full()
            .max_w(px(560.0))
            .px(theme.spacing.s24)
            .pt(px(64.0))
            .pb(theme.spacing.s48)
            .flex()
            .flex_col()
            .gap(theme.spacing.s24)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s4)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_14)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(t!(
                                "settings-empty-session-title",
                                project = self.input.project_name.to_string()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .when(!beginner, |this| {
                                this.child(git_branch_icon(theme.fg_dim, px(13.0)))
                            })
                            .child(div().min_w_0().truncate().child(subtitle)),
                    ),
            )
            .when(beginner, |this| {
                this.child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-empty-session-beginner-hint")),
                )
            })
            .when(!beginner, |this| {
                this.child(render_context_block(self, &theme, cx))
            })
            .children(render_recent_block(self, &theme, cx))
            .when(!beginner, |this| {
                this.children(render_shortcuts_block(self, &theme, cx))
            });

        div()
            .id(("empty-session-view", entity_id))
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .id(("empty-session-scroll", entity_id))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(content),
                    ),
            )
            .child(Scrollbar::vertical(
                ("empty-session-scrollbar", entity_id),
                self.scroll_handle.clone(),
            ))
            .when(animate_spoilers, |this| {
                this.child(spoiler_frame_driver(("es-spoiler-driver", entity_id)))
            })
    }
}
