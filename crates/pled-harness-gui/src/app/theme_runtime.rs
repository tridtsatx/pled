//! The active GUI theme at runtime: activation by name, hot reload of theme files, hover previews.
//!
//! Exactly one baked theme is resident (see [`crate::theme`]); a switch, a reload and a preview
//! each build the next one, install it and let the previous one go. The themes directory is
//! watched only while a theme file is active or the theme picker is open, with no polling: the
//! platform watcher wakes a task, which waits out the burst of events one save produces and
//! reloads once.

use std::cell::OnceCell;
use std::time::{Duration, Instant};

use gpui::{App, Context, Task};
use pled_harness_config::watcher::DirWatcher;
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;
use tokio::sync::mpsc;

use crate::theme::{Diagnostic, Resolved, Theme, ThemeDir, ThemeError, builtin, resolve};

use super::{AppModel, AppUpdate, theme_mode_for_name};

/// Quiet period after the last file event before the theme is reloaded.
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(150);
/// Warnings shown in one toast; the rest are summarized as a count.
const MAX_WARNING_LINES: usize = 3;

/// What the app knows about the installed theme.
#[derive(Default)]
pub(crate) struct ThemeRuntime {
    /// The `gui.theme` the installed theme was resolved from; empty before the first activation.
    pub(super) active_id: String,
    /// The active theme comes from a file, so edits to that file hot reload.
    active_is_file: bool,
    /// The theme a hover preview currently shows instead of the active one.
    previewing: Option<String>,
    /// The Settings theme page is open.
    picker_open: bool,
    watch: Option<ThemeWatch>,
    /// Warnings of the last toast, so a reload that yields the same ones stays quiet.
    last_warnings: String,
}

/// A live directory watch; dropping it stops the watcher and cancels the reload task.
struct ThemeWatch {
    _watcher: DirWatcher,
    _task: Task<()>,
}

enum Loaded {
    /// Boxed: a baked theme is ~1.4 KB, the other variants a few words.
    Resolved(Box<Resolved>, bool),
    /// No theme file of that name: a legacy name that only picks dark or light.
    Legacy,
    Failed(ThemeError),
}

/// A font-availability check backed by the text system; the family list is fetched on first use
/// and dropped with the check.
fn font_checker(cx: &App) -> impl Fn(&str) -> bool + '_ {
    let names = OnceCell::new();
    move |name| {
        names
            .get_or_init(|| cx.text_system().all_font_names())
            .binary_search_by(|candidate| candidate.as_str().cmp(name))
            .is_ok()
    }
}

impl AppModel {
    pub(crate) fn themes_dir(&self) -> ThemeDir {
        ThemeDir::for_paths(&self.core.paths)
    }

    /// Applies the configured theme once the app exists (the window starts on a builtin).
    pub fn start_theme(&mut self, cx: &mut Context<Self>) {
        self.migrate_gui_theme();
        if let Some(percent) = super::gui_prefs::load_ui_zoom(&self.core.paths) {
            Theme::set_zoom(percent, cx);
        }
        let name = self.core.config.gui.theme_name().to_owned();
        let mut update = AppUpdate::default();
        self.apply_theme_name(&name, &mut update, cx);
        self.emit_update(update, cx);
    }

    /// Older configs kept the GUI's theme in `theme.name`, shared with the terminal UI,
    /// which cannot show a GUI theme file. A name only the GUI knows moves to `gui.theme`
    /// and `theme.name` goes back to the terminal default.
    fn migrate_gui_theme(&mut self) {
        let Some(name) =
            pled_harness_config::theme::gui_theme_to_migrate(&self.core.paths, &self.core.config)
        else {
            return;
        };
        self.core.config.gui.theme = Some(name.clone());
        self.core.config.theme.name = pled_harness_types::ThemeConfig::default().name;
        let paths = self.core.paths.clone();
        self.rt_handle.spawn_blocking(move || {
            let moved = pled_harness_config::update_config_value(
                &paths,
                "gui.theme",
                pled_harness_config::toml::Value::String(name),
            )
            .and_then(|()| pled_harness_config::remove_config_value(&paths, "theme.name"));
            if let Err(error) = moved {
                log::warn!("moving the GUI theme to gui.theme failed: {error}");
            }
        });
    }

    /// Resolves and installs theme `name` (a builtin or a file). A broken file keeps the theme
    /// that is showing and reports the error in a toast.
    pub(crate) fn apply_theme_name(
        &mut self,
        name: &str,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        self.theme_rt.previewing = None;
        match self.load_theme(name, cx) {
            Loaded::Resolved(resolved, from_file) => {
                self.report_warnings(&resolved.warnings, update);
                Theme::install(resolved.theme, cx);
                self.theme_rt.active_is_file = from_file;
            }
            Loaded::Legacy => {
                Theme::install(Theme::for_mode(theme_mode_for_name(name)), cx);
                self.theme_rt.active_is_file = false;
            }
            Loaded::Failed(error) => {
                self.report_theme_error(name, &error, update);
                // Keep watching: fixing the file reloads it.
                self.theme_rt.active_is_file = true;
            }
        }
        self.theme_rt.active_id = name.to_owned();
        update.themes = true;
        self.sync_theme_watch(cx);
    }

    fn load_theme(&self, name: &str, cx: &App) -> Loaded {
        let dir = self.themes_dir();
        let fonts = font_checker(cx);
        match resolve(name, &dir, &fonts) {
            Ok(resolved) => Loaded::Resolved(Box::new(resolved), builtin(name).is_none()),
            Err(ThemeError::NotFound(missing)) if missing == name => Loaded::Legacy,
            Err(error) => Loaded::Failed(error),
        }
    }

    /// A theme file changed on disk: re-list for the picker and reload the active file theme.
    pub(crate) fn on_theme_files_changed(&mut self, cx: &mut Context<Self>) {
        let mut update = AppUpdate {
            themes: true,
            ..AppUpdate::default()
        };
        if self.theme_rt.active_is_file && self.theme_rt.previewing.is_none() {
            let name = self.theme_rt.active_id.clone();
            match self.load_theme(&name, cx) {
                Loaded::Resolved(resolved, _) => {
                    self.report_warnings(&resolved.warnings, &mut update);
                    Theme::install(resolved.theme, cx);
                }
                Loaded::Legacy => {
                    // The file is gone: fall back to the builtin its name stands for.
                    Theme::install(Theme::for_mode(theme_mode_for_name(&name)), cx);
                    self.theme_rt.active_is_file = false;
                    self.sync_theme_watch(cx);
                }
                Loaded::Failed(error) => self.report_theme_error(&name, &error, &mut update),
            }
        }
        self.emit_update(update, cx);
    }

    /// Shows theme `id` instead of the active one without changing the setting; `None` ends the
    /// preview. The preview theme is a temporary baked value: ending the preview drops it.
    pub(crate) fn preview_theme(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        match id {
            Some(id) if self.theme_rt.previewing.as_deref() != Some(id) => {
                if let Loaded::Resolved(resolved, _) = self.load_theme(id, cx) {
                    Theme::install(resolved.theme, cx);
                    self.theme_rt.previewing = Some(id.to_owned());
                }
            }
            Some(_) => {}
            None => {
                if self.theme_rt.previewing.take().is_some() {
                    let name = self.theme_rt.active_id.clone();
                    let theme = match self.load_theme(&name, cx) {
                        Loaded::Resolved(resolved, _) => resolved.theme,
                        Loaded::Legacy | Loaded::Failed(_) => {
                            Theme::for_mode(theme_mode_for_name(&name))
                        }
                    };
                    Theme::install(theme, cx);
                }
            }
        }
    }

    /// The Settings theme page opened or closed: the directory watch follows it.
    pub(crate) fn set_theme_picker_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.theme_rt.picker_open == open {
            return;
        }
        self.theme_rt.picker_open = open;
        if !open {
            // Leaving the page ends a preview that was still showing.
            self.preview_theme(None, cx);
        }
        self.sync_theme_watch(cx);
    }

    fn sync_theme_watch(&mut self, cx: &mut Context<Self>) {
        let wanted = self.theme_rt.active_is_file || self.theme_rt.picker_open;
        match (wanted, self.theme_rt.watch.is_some()) {
            (true, false) => self.theme_rt.watch = self.start_theme_watch(cx),
            (false, true) => self.theme_rt.watch = None,
            (true, true) | (false, false) => {}
        }
    }

    fn start_theme_watch(&mut self, cx: &mut Context<Self>) -> Option<ThemeWatch> {
        let dir = self.themes_dir();
        let (tx, mut rx) = mpsc::unbounded_channel::<()>();
        let watcher = match DirWatcher::watch(dir.path(), "toml", move || {
            let _ = tx.send(());
        }) {
            Ok(watcher) => watcher,
            Err(error) => {
                log::warn!("cannot watch the themes directory: {error}");
                return None;
            }
        };
        let task = cx.spawn(async move |this, cx| {
            while rx.recv().await.is_some() {
                // Trailing-edge debounce: let the burst of events of one save settle, drain
                // what piled up meanwhile, reload once. The timer only exists after an event.
                cx.background_executor().timer(RELOAD_DEBOUNCE).await;
                while rx.try_recv().is_ok() {}
                if this
                    .update(cx, |model, cx| model.on_theme_files_changed(cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Some(ThemeWatch {
            _watcher: watcher,
            _task: task,
        })
    }

    fn report_warnings(&mut self, warnings: &[Diagnostic], update: &mut AppUpdate) {
        let mut text = warnings
            .iter()
            .take(MAX_WARNING_LINES)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        if warnings.len() > MAX_WARNING_LINES {
            text.push('\n');
            text.push_str(&t!(
                "shell-theme-warnings-more",
                count = warnings.len() - MAX_WARNING_LINES
            ));
        }
        if text == self.theme_rt.last_warnings {
            return;
        }
        self.theme_rt.last_warnings.clone_from(&text);
        if !text.is_empty() {
            self.core.push_toast(
                ToastLevel::Warn,
                t!("shell-theme-warnings-title"),
                Some(text),
                Instant::now(),
            );
            update.toasts = true;
        }
    }

    fn report_theme_error(&mut self, name: &str, error: &ThemeError, update: &mut AppUpdate) {
        self.core.push_toast(
            ToastLevel::Error,
            t!("shell-theme-not-applied", name = name),
            Some(error.to_string()),
            Instant::now(),
        );
        update.toasts = true;
    }

    pub(crate) fn emit_update(&mut self, update: AppUpdate, cx: &mut Context<Self>) {
        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }
}
