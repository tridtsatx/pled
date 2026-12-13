//! Shell-mode (`!cmd`) glue for [`Composer`]: command history (Up/Down on the first/last
//! line, persisted in the `history.jsonl` the TUI shares) and Tab path completion relative to
//! the session directory. Decisions live in `shell_history` / `shell_complete`; this file
//! only moves text in and out of the input and keeps all disk IO off the UI thread.

use std::path::PathBuf;

use gpui::{AppContext as _, Context, Window};
use pled_harness_app::bash::complete::complete_filesystem;
use pled_harness_app::state::history_store;
use pled_harness_app::state::input::HISTORY_CAP;

use super::Composer;
use super::logic::{InputMode, input_mode};
use super::shell_complete::{ArmedCycle, Cycle, first_tab, token_before_caret};
use super::shell_history::{InputHistory, caret_on_first_line, caret_on_last_line};

/// Where shell mode lives: the session directory and the shared history file.
struct ShellContext {
    cwd: PathBuf,
    history_file: PathBuf,
}

/// Per-composer shell-mode state. Bounded: the history is capped by
/// `pled_harness_app::bash::BASH_HISTORY_CAP`, the armed cycle holds at most
/// `MAX_COMPLETIONS` short strings, and nothing runs while the composer is idle.
pub(super) struct ShellState {
    history: InputHistory,
    /// The prompts (Up on an empty draft), seeded from the same file.
    prompts: InputHistory,
    context: Option<ShellContext>,
    armed: Option<ArmedCycle>,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            history: InputHistory::default(),
            prompts: InputHistory::prompts(),
            context: None,
            armed: None,
        }
    }
}

impl Composer {
    /// Points shell mode at the session directory and the shared history file; the history
    /// is read once per change, on a background thread. Idempotent for an unchanged pair.
    pub fn set_shell_context(
        &mut self,
        cwd: PathBuf,
        history_file: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self
            .shell
            .context
            .as_ref()
            .is_some_and(|c| c.cwd == cwd && c.history_file == history_file)
        {
            return;
        }
        let load_cwd = cwd.clone();
        let load_file = history_file.clone();
        self.shell.context = Some(ShellContext { cwd, history_file });
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(
                    async move { history_store::load(&load_file, &load_cwd, HISTORY_CAP) },
                )
                .await;
            let _ = this.update(cx, |this, _| {
                this.shell.history.seed(loaded.clone());
                this.shell.prompts.seed(loaded);
            });
        })
        .detach();
    }

    /// A draft was submitted: remember it for Up and append it to the shared history file
    /// (off the UI thread; secrets and oversized entries are dropped by the store).
    pub(super) fn record_submit(&mut self, text: &str, cx: &mut Context<Self>) {
        let entry = if input_mode(text) == InputMode::Shell {
            let cmd = pled_harness_app::bash::command_text(text);
            if cmd.is_empty() {
                return;
            }
            self.shell.history.record(cmd);
            self.shell.armed = None;
            format!("!{cmd}")
        } else {
            let prompt = text.trim();
            if prompt.is_empty() {
                return;
            }
            self.shell.prompts.record(prompt);
            prompt.to_owned()
        };
        let Some(ctx) = &self.shell.context else {
            return;
        };
        let file = ctx.history_file.clone();
        let cwd = ctx.cwd.clone();
        let ts = pled_harness_types::time::now_ms();
        cx.background_spawn(async move {
            if let Err(err) = history_store::append(&file, &cwd, ts, &[entry]) {
                log::warn!("history: append to {} failed: {err}", file.display());
            }
        })
        .detach();
    }

    /// Up/Down in a shell draft: when the caret is on the first (Up) or last (Down) logical
    /// line, swaps the draft for the older/newer command. Returns `true` when it did.
    ///
    /// ponytail: "line" is the logical line, so on a soft-wrapped single-line command Up
    /// recalls instead of moving to the previous visual row; a visual-row query on the input
    /// would refine that.
    pub(super) fn recall_shell_history(&mut self, up: bool, cx: &mut Context<Self>) -> bool {
        let text = self.input.text();
        if input_mode(text) != InputMode::Shell {
            return false;
        }
        let caret = self.input.cursor_offset();
        let on_edge = if up {
            caret_on_first_line(text, caret)
        } else {
            caret_on_last_line(text, caret)
        };
        if !on_edge {
            return false;
        }
        self.shell.history.sync(text);
        let recalled = if up {
            self.shell.history.prev(text)
        } else {
            self.shell.history.next()
        };
        let Some(recalled) = recalled else {
            return false;
        };
        self.shell.armed = None;
        self.set_text(recalled, cx);
        true
    }

    /// Up/Down in a prompt draft, like the TUI: Up on an empty draft recalls the newest
    /// sent prompt and walks back; Down walks forward and ends on the draft that was there.
    /// A draft the user typed is never replaced (Up only starts on an empty one, and an
    /// edited recall stops being browsed). Returns `true` when it swapped the text.
    pub(super) fn recall_prompt_history(&mut self, up: bool, cx: &mut Context<Self>) -> bool {
        let text = self.input.text();
        if input_mode(text) == InputMode::Shell {
            return false;
        }
        let caret = self.input.cursor_offset();
        let on_edge = if up {
            caret_on_first_line(text, caret)
        } else {
            caret_on_last_line(text, caret)
        };
        if !on_edge {
            return false;
        }
        self.shell.prompts.sync(text);
        if up && !self.shell.prompts.is_browsing() && !text.trim().is_empty() {
            return false;
        }
        let recalled = if up {
            self.shell.prompts.prev(text)
        } else {
            self.shell.prompts.next()
        };
        let Some(recalled) = recalled else {
            return false;
        };
        self.set_text(recalled, cx);
        true
    }

    /// Tab in a shell draft: completes the path under the caret against the session
    /// directory. Returns `false` (not handled) outside shell mode or before the context
    /// is known. The first Tab lists the directory on a background thread and inserts the
    /// single match / common prefix / first match; further Tabs cycle the matches.
    pub(super) fn shell_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        // The command runs on the host; this disk's names would be wrong completions.
        if input_mode(self.input.text()) != InputMode::Shell || !self.local_files {
            return false;
        }
        let Some(cwd) = self.shell.context.as_ref().map(|c| c.cwd.clone()) else {
            return false;
        };
        let caret = self.input.cursor_offset();
        if self
            .shell
            .armed
            .as_ref()
            .is_some_and(|armed| armed.matches(self.input.text(), caret))
            && let Some(mut armed) = self.shell.armed.take()
        {
            let candidate = armed.cycle.step().to_owned();
            self.insert_shell_completion(armed.start, caret, &candidate, Some(armed.cycle), cx);
            return true;
        }
        self.shell.armed = None;
        let Some((start, token)) = token_before_caret(self.input.text(), caret) else {
            return true;
        };
        let token = token.to_owned();
        let snapshot = self.input.text().to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let query = token.clone();
            let found = cx
                .background_spawn(async move { complete_filesystem(&query, &cwd) })
                .await;
            let replacements: Vec<String> = found.into_iter().map(|c| c.replacement).collect();
            let _ = this.update(cx, |this, cx| {
                // The user kept typing while the directory was read: the answer is stale.
                if this.input.text() != snapshot || this.input.cursor_offset() != caret {
                    return;
                }
                if let Some(plan) = first_tab(&token, replacements) {
                    this.insert_shell_completion(start, caret, &plan.text, plan.cycle, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Replaces `start..caret` with `text` and arms `cycle` (when present) against the draft
    /// as it now stands.
    fn insert_shell_completion(
        &mut self,
        start: usize,
        caret: usize,
        text: &str,
        cycle: Option<Cycle>,
        cx: &mut Context<Self>,
    ) {
        self.input.replace_utf8_range(start..caret, text, None);
        self.sync_active_menu(true);
        self.shell.armed = cycle.map(|cycle| ArmedCycle {
            cycle,
            start,
            text: self.input.text().to_owned(),
            caret: self.input.cursor_offset(),
        });
        cx.notify();
    }
}
