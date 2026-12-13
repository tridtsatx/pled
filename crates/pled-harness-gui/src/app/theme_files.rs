//! Theme file actions of the Settings theme page: open the folder, export the active theme,
//! import Zed themes. File IO runs off the UI thread; results come back as toasts.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::{AppContext as _, Context, PathPromptOptions};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::theme::{
    ActiveTheme as _, Diagnostic, ThemeDir, ThemeError, export_theme, import_zed, slug,
};

use super::{AppModel, AppUpdate};

/// A Zed theme file larger than this is not read (real ones are tens of kilobytes).
const MAX_ZED_FILE_BYTES: u64 = 2 * 1024 * 1024;

impl AppModel {
    /// Opens the themes directory in the system file manager, creating it first.
    pub(crate) fn open_themes_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.themes_dir();
        match std::fs::create_dir_all(dir.path()) {
            Ok(()) => cx.open_with_system(dir.path()),
            Err(error) => {
                let message = t!(
                    "shell-theme-dir-create-error",
                    path = dir.path().display().to_string(),
                    error = error.to_string()
                );
                self.theme_toast(
                    ToastLevel::Error,
                    &t!("shell-theme-dir-toast-title"),
                    message,
                    cx,
                );
            }
        }
    }

    /// Writes the active theme, fully resolved and commented, as a new file in the themes
    /// directory (the name never overwrites an existing theme).
    pub(crate) fn export_current_theme(&mut self, cx: &mut Context<Self>) {
        let theme = cx.theme();
        let text = export_theme(theme);
        let dir = self.themes_dir();
        let id = dir.unused_id(&slug(theme.name.as_ref()));
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_spawn(async move { dir.write(&id, &text) })
                .await;
            let _ = this.update(cx, |model, cx| match written {
                Ok(path) => model.theme_toast(
                    ToastLevel::Info,
                    &t!("shell-theme-exported-title"),
                    t!(
                        "shell-theme-exported-body",
                        path = path.display().to_string()
                    ),
                    cx,
                ),
                Err(error) => model.theme_toast(
                    ToastLevel::Error,
                    &t!("shell-theme-export-failed-title"),
                    error.to_string(),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Asks for a Zed theme JSON file and writes one Pled Harness theme per variant it contains.
    pub(crate) fn import_zed_theme(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("shell-theme-import-prompt").into()),
        });
        let dir = self.themes_dir();
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |model, cx| {
                        model.theme_toast(
                            ToastLevel::Error,
                            &t!("shell-theme-import-failed-title"),
                            t!("shell-theme-file-dialog-error", error = error.to_string()),
                            cx,
                        );
                    });
                    None
                }
                Err(_) => None,
            };
            let Some(path) = path else { return };
            let outcome = cx
                .background_spawn(async move { import_file(&dir, &path) })
                .await;
            let _ = this.update(cx, |model, cx| match outcome {
                Ok(written) => {
                    let lines: Vec<String> = written
                        .iter()
                        .map(|(name, file)| format!("{name} -> {}", file.display()))
                        .collect();
                    model.theme_toast(
                        ToastLevel::Info,
                        &t!("shell-theme-imported-title", count = written.len()),
                        lines.join("\n"),
                        cx,
                    );
                }
                Err(error) => model.theme_toast(
                    ToastLevel::Error,
                    &t!("shell-theme-import-failed-title"),
                    error.to_string(),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn theme_toast(
        &mut self,
        level: ToastLevel,
        title: &str,
        detail: String,
        cx: &mut Context<Self>,
    ) {
        self.core
            .push_toast(level, title.to_owned(), Some(detail), Instant::now());
        self.emit_update(
            AppUpdate {
                toasts: true,
                themes: true,
                ..AppUpdate::default()
            },
            cx,
        );
    }
}

/// Reads a Zed theme file and writes each of its variants as a new theme file; returns
/// `(theme name, written path)` pairs.
fn import_file(dir: &ThemeDir, path: &Path) -> Result<Vec<(String, PathBuf)>, ThemeError> {
    let read_error = |source| ThemeError::Read {
        path: path.display().to_string(),
        source,
    };
    let file = std::fs::File::open(path).map_err(read_error)?;
    let mut text = String::new();
    file.take(MAX_ZED_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(read_error)?;
    if text.len() as u64 > MAX_ZED_FILE_BYTES {
        return Err(ThemeError::Invalid(vec![Diagnostic::file_level(
            &path.display().to_string(),
            t!("shell-theme-file-too-large"),
        )]));
    }
    let mut written = Vec::new();
    for imported in import_zed(&text)? {
        let id = dir.unused_id(&imported.id);
        written.push((imported.name.clone(), dir.write(&id, &imported.toml)?));
    }
    Ok(written)
}

#[cfg(test)]
#[path = "theme_files_tests.rs"]
mod theme_files_tests;
