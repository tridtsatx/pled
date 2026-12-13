//! Settings › Context › Memory status block: the embedder in effect, the vector index, the
//! local model with its explicit download (and progress), and the index rebuild. The
//! registry rows of the group (embedder, model pickers) follow it. Nothing here asks the
//! daemon to do work until a button is clicked.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, relative};
use pled_harness_i18n::t;

use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;
use super::settings_memory_logic::{EMBEDDING_MODEL_KEY, page_model};
use super::settings_network::{card, dim_mono};
use super::settings_sections::section_heading;

/// Memory block UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct MemoryPageState {
    requested_cwd: Option<PathBuf>,
    mismatched_cwd: Option<PathBuf>,
}

impl MemoryPageState {
    fn should_request(&mut self, cwd: &Path, status_cwd: Option<&Path>) -> bool {
        let changed = self.requested_cwd.as_deref() != Some(cwd);
        let mismatch = status_cwd.filter(|status_cwd| *status_cwd != cwd);
        let retry = mismatch.is_some() && self.mismatched_cwd.as_deref() != mismatch;
        if changed {
            self.requested_cwd = Some(cwd.to_owned());
        }
        if self.mismatched_cwd.as_deref() != mismatch {
            self.mismatched_cwd = mismatch.map(Path::to_owned);
        }
        changed || retry
    }
}

impl SettingsView {
    pub(crate) fn memory_project(&self) -> &Path {
        &self.input.memory_cwd
    }

    /// Refresh once per opening/project, and again for a late mismatched response.
    pub(crate) fn request_memory_status_once(&mut self, cx: &mut Context<Self>) {
        if self.memory.should_request(
            &self.input.memory_cwd,
            self.input.memory_status.as_deref().map(|s| s.cwd.as_path()),
        ) {
            self.emit_action(SettingsAction::MemoryRefresh, cx);
        }
    }
}

fn dim(theme: &Theme, text: String) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .child(text)
}

fn progress_bar(theme: &Theme, ratio: f32) -> gpui::Div {
    div()
        .w_full()
        .h(theme.spacing.s4)
        .rounded(theme.radii.sm)
        .bg(theme.surface_2)
        .child(
            div()
                .h_full()
                .w(relative(ratio.clamp(0.0, 1.0)))
                .rounded(theme.radii.sm)
                .bg(theme.accent),
        )
}

/// The block above the Memory group's registry rows.
pub(super) fn render_memory_status(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let routes = view
        .input
        .select_options
        .get(EMBEDDING_MODEL_KEY)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let model = page_model(
        view.input.memory_status.as_deref(),
        &view.input.memory_cwd,
        routes,
    );
    let outcome_color = |ok: bool| if ok { theme.green } else { theme.red };
    card(theme)
        .child(section_heading(&t!("settings-memory-heading"), theme))
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("settings-memory-embedder", embedder = &model.embedder)),
        )
        .when_some(model.in_use.clone(), |this, line| {
            this.child(dim(theme, line))
        })
        .children(model.index.iter().map(|line| dim_mono(line.clone(), theme)))
        .when_some(model.local_model.clone(), |this, line| {
            this.child(dim_mono(
                t!("settings-memory-local-model", details = line),
                theme,
            ))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .gap(theme.spacing.s8)
                .when(model.show_download, |this| {
                    this.child(
                        Button::new("settings-memory-download", model.download_label.clone())
                            .small()
                            .disabled(!model.can_download)
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.emit_action(SettingsAction::MemoryDownload, cx);
                            })),
                    )
                })
                .child(
                    Button::new(
                        "settings-memory-reindex",
                        if model.reindexing {
                            t!("settings-memory-reindexing")
                        } else {
                            t!("settings-memory-reindex")
                        },
                    )
                    .small()
                    .disabled(!model.can_reindex)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::MemoryReindex, cx);
                    })),
                )
                .when_some(model.cancel_job_id, |this, job_id| {
                    this.child(
                        Button::new("settings-memory-cancel", t!("settings-memory-cancel"))
                            .small()
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                this.emit_action(SettingsAction::MemoryCancel { job_id }, cx);
                            })),
                    )
                }),
        )
        .when_some(model.progress.clone(), |this, progress| {
            this.child(progress_bar(theme, progress.ratio))
                .child(dim(theme, progress.label))
        })
        .when_some(model.outcome.clone(), |this, outcome| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(outcome_color(outcome.ok))
                    .child(outcome.text),
            )
        })
        .into_any_element()
}

#[cfg(test)]
#[path = "settings_memory_tests.rs"]
mod settings_memory_tests;
