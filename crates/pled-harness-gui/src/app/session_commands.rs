//! Session, history, rail panel, agent peek, tool details, settings, and file-index
//! commands on [`AppModel`].

use std::path::PathBuf;

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_app::file_index::FileIndex;
use pled_harness_app::state::PanelTarget;
use pled_harness_config::toml;
use pled_harness_i18n::t;
use pled_harness_types::{
    AgentId, Attach, BulkSessionOp, CallId, MAX_BULK_SESSIONS, ModelRoute, Request, SessionId,
    TaskId, ToastLevel,
};

use super::hooks::{GuiBg, GuiBgResponse};
use super::output_viewer::OutputViewer;
use super::pager::PageNav;
use super::task_tails::TAIL_LINES;
use super::{AppModel, AppUpdate};

impl AppModel {
    /// Returns `true` when at least one floating toast notification is visible.
    pub fn has_toasts(&self) -> bool {
        !self.core.toasts.is_empty()
    }

    /// Removes the toast at `index`, returning `true` when one was dismissed.
    pub fn dismiss_toast(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.core.toasts.remove(index).is_some() {
            cx.emit(AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            });
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Shows a one-line toast (a keyboard shortcut that cannot act says why).
    pub fn show_toast(&mut self, level: ToastLevel, text: &str, cx: &mut Context<Self>) {
        self.core
            .push_toast(level, text.to_owned(), None, std::time::Instant::now());
        cx.emit(AppUpdate {
            toasts: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }

    /// Dismisses the newest (topmost) floating toast, returning `true` when one was dismissed.
    pub fn dismiss_top_toast(&mut self, cx: &mut Context<Self>) -> bool {
        if self.core.toasts.pop_back().is_some() {
            cx.emit(AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            });
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Clears all floating toasts (used on the next user action instead of idle timers).
    pub(crate) fn clear_toasts(&mut self) -> bool {
        if self.core.toasts.is_empty() {
            false
        } else {
            self.core.toasts.clear();
            true
        }
    }

    /// Switches to an existing session by id.
    pub fn switch_session(&mut self, session: SessionId, cx: &mut Context<Self>) {
        if self
            .core
            .session
            .meta
            .as_ref()
            .is_some_and(|meta| meta.id == session)
        {
            return;
        }
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        self.dispatch_ui_action_into(
            Action::SwitchSession {
                attach: Attach::Resume { session },
            },
            &mut update,
        );
        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }

    /// Opens a brand-new session in `cwd` (defaulting to the current project directory).
    pub fn new_session(
        &mut self,
        cwd: Option<PathBuf>,
        model: Option<ModelRoute>,
        cx: &mut Context<Self>,
    ) {
        let dir = cwd.unwrap_or_else(|| self.core.cwd());
        self.core.cwd = dir.clone();
        let mut update = AppUpdate::default();
        if self.clear_toasts() {
            update.toasts = true;
        }
        // On what the user was using, not the config default — the Fusion pair included.
        let attach = self.core.new_session_attach(dir, model.clone());
        let fusion = self.core.new_session_fusion(model.as_ref());
        self.dispatch_ui_action_into(Action::SwitchSession { attach }, &mut update);
        if let Some(fusion) = fusion {
            // No session yet: the request waits in the pending queue and rides the attach.
            self.dispatch_ui_action_into(fusion, &mut update);
        }
        if !update.is_empty() {
            cx.emit(update);
            cx.notify();
        }
    }

    /// Renames a session.
    pub fn rename_session(&mut self, session: SessionId, name: String, cx: &mut Context<Self>) {
        let trimmed = name.trim().to_owned();
        self.dispatch_ui_action(
            Action::Send(Request::RenameSession {
                session,
                name: (!trimmed.is_empty()).then_some(trimmed),
            }),
            cx,
        );
    }

    /// Deletes a session.
    pub fn delete_session(&mut self, session: SessionId, cx: &mut Context<Self>) {
        self.session_statuses.remove(&session);
        self.dispatch_ui_action(Action::Send(Request::DeleteSession { session }), cx);
    }

    /// Refreshes the session list from the daemon (all projects).
    pub fn list_sessions(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(
            Action::Send(Request::ListSessions {
                limit: 100,
                cwd: None,
                before: None,
            }),
            cx,
        );
    }

    /// Pages in older transcript history via `Request::GetHistory` (`Action::LoadHistory`).
    pub fn load_older_history(&mut self, cx: &mut Context<Self>) {
        if !self.core.session.transcript.has_more_history
            || self.core.session.transcript.loading_history
        {
            return;
        }
        self.dispatch_ui_action(Action::LoadHistory, cx);
    }

    /// Opens a detail panel target (`Agent`, `Task`, `FileDiff`) and triggers its load + subscribe.
    pub fn open_panel(&mut self, target: PanelTarget, cx: &mut Context<Self>) {
        let mut update = AppUpdate::default();
        self.core.session.panel.target = Some(target.clone());
        match &target {
            PanelTarget::Agent(id) => {
                let _ = self.core.session.panel.agent_transcript_for(id);
                let sub = pled_harness_app::app::panel::interest_request(Some(&target));
                self.dispatch_ui_action_into(Action::Send(sub), &mut update);
                self.dispatch_ui_action_into(Action::LoadPanel, &mut update);
            }
            PanelTarget::Task(_) => {
                let _ = self.core.session.panel.lines_for(&target);
                self.dispatch_ui_action_into(Action::LoadPanel, &mut update);
            }
            PanelTarget::FileDiff { path } => {
                self.spawn_file_diff(path.clone());
            }
        }
        update.panel = true;
        update.rail = true;
        cx.emit(update);
        cx.notify();
    }

    /// Closes the detail panel and trims daemon agent subscription back to main + peeked agent.
    pub fn close_panel(&mut self, cx: &mut Context<Self>) {
        if self.core.session.panel.target.is_none() {
            return;
        }
        self.core.session.panel.target = None;
        self.core.session.panel.diff = None;
        let sub = self.build_interest_subscribe();
        let mut update = AppUpdate::default();
        self.dispatch_ui_action_into(Action::Send(sub), &mut update);
        update.panel = true;
        update.rail = true;
        cx.emit(update);
        cx.notify();
    }

    /// Opens the live `AgentPeek` stream for `agent`, subscribing and loading trailing items.
    pub fn open_agent_peek(&mut self, agent: AgentId, cx: &mut Context<Self>) {
        self.peek_cache.open(agent.clone());
        let sub = self.build_interest_subscribe();
        let mut update = AppUpdate::default();
        self.dispatch_ui_action_into(Action::Send(sub), &mut update);

        if let (Some(client), Some(bridge)) = (self.client.clone(), self.bridge.as_ref()) {
            let context = self.core.session_context();
            let client_context = client.event_context();
            let tx = self.bg_tx.clone();
            let agent_id = agent.clone();
            bridge.handle().spawn(async move {
                let result = client
                    .request_session_for(
                        client_context,
                        Request::GetHistory {
                            agent: agent_id.clone(),
                            before_seq: None,
                            limit: 64,
                        },
                    )
                    .await;
                let _ = tx.send(GuiBg::Frontend(GuiBgResponse::PeekHistory {
                    context,
                    agent: agent_id,
                    result,
                }));
            });
        }
        update.peek = true;
        cx.emit(update);
        cx.notify();
    }

    /// Closes the live `AgentPeek` cache and trims subscriptions.
    pub fn close_agent_peek(&mut self, cx: &mut Context<Self>) {
        if self.peek_cache.agent().is_none() {
            return;
        }
        self.peek_cache.clear();
        let sub = self.build_interest_subscribe();
        self.dispatch_ui_action(Action::Send(sub), cx);
    }

    fn build_interest_subscribe(&self) -> Request {
        let mut agents = vec![AgentId::main()];
        if let Some(PanelTarget::Agent(id)) = &self.core.session.panel.target
            && !id.is_main()
            && !agents.contains(id)
        {
            agents.push(id.clone());
        }
        if let Some(id) = self.peek_cache.agent()
            && !id.is_main()
            && !agents.contains(id)
        {
            agents.push(id.clone());
        }
        Request::Subscribe { agents, all: false }
    }

    /// Fetches durable [`pled_harness_types::ToolCallDetails`] via `Request::GetToolCall`.
    pub fn request_tool_details(
        &mut self,
        agent: AgentId,
        call_id: CallId,
        _cx: &mut Context<Self>,
    ) {
        if !self.tool_details.begin_fetch(&call_id) {
            return;
        }
        let Some(client) = self.client.clone() else {
            self.tool_details.fail_fetch(&call_id);
            return;
        };
        let Some(bridge) = &self.bridge else {
            self.tool_details.fail_fetch(&call_id);
            return;
        };
        let context = self.core.session_context();
        let client_context = client.event_context();
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client
                .request_session_for(
                    client_context,
                    Request::GetToolCall {
                        agent,
                        call_id: call_id.clone(),
                    },
                )
                .await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ToolCallDetails {
                context,
                call_id,
                result,
            }));
        });
    }

    /// Drops what was fetched for the session being left or whose context was cleared.
    pub(crate) fn clear_fetched(&mut self) {
        self.tool_details.clear();
        self.output_viewer = None;
        self.file_viewer = None;
        self.path_stats.clear();
        self.task_tails.clear();
    }

    /// Opens the full-output viewer on `call_id` and reads its first page.
    pub fn open_tool_output(&mut self, agent: AgentId, call_id: CallId, cx: &mut Context<Self>) {
        let mut viewer = OutputViewer::new(agent, call_id);
        let offset = viewer.open();
        self.output_viewer = Some(viewer);
        if let Some(offset) = offset {
            self.request_output_page(offset);
        }
        self.notify_output_viewer(cx);
    }

    /// Moves the open viewer; nothing happens when it has nowhere to go.
    pub fn output_viewer_go(&mut self, nav: PageNav, cx: &mut Context<Self>) {
        let Some(offset) = self
            .output_viewer
            .as_mut()
            .and_then(|viewer| viewer.go(nav))
        else {
            return;
        };
        self.request_output_page(offset);
        self.notify_output_viewer(cx);
    }

    pub fn close_tool_output(&mut self, cx: &mut Context<Self>) {
        if self.output_viewer.take().is_some() {
            self.notify_output_viewer(cx);
        }
    }

    fn notify_output_viewer(&self, cx: &mut Context<Self>) {
        cx.emit(AppUpdate {
            panel: true,
            rail: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }

    /// Sends one `ReadToolOutput` for the open viewer; a send that cannot happen fails the
    /// viewer's request so it can be tried again.
    fn request_output_page(&mut self, offset: u64) {
        let Some(viewer) = self.output_viewer.as_mut() else {
            return;
        };
        let (agent, call_id) = (viewer.agent.clone(), viewer.call_id.clone());
        let (Some(client), Some(bridge)) = (self.client.clone(), &self.bridge) else {
            viewer.fail(t!("shell-error-not-connected-daemon"));
            return;
        };
        let context = self.core.session_context();
        let client_context = client.event_context();
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client
                .request_session_for(
                    client_context,
                    Request::ReadToolOutput {
                        agent,
                        call_id: call_id.clone(),
                        offset,
                        max_bytes: 0,
                    },
                )
                .await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ToolOutputPage {
                context,
                call_id,
                result,
            }));
        });
    }

    /// Reads the output tail of a background task for its row to show once it has ended.
    pub fn request_task_tail(&mut self, task: TaskId) {
        if self.task_tails.begin_fetch(&task) {
            self.send_task_tail(task);
        }
    }

    /// Sends the read the cache has already booked as in flight.
    pub(crate) fn send_task_tail(&mut self, task: TaskId) {
        let (Some(client), Some(bridge)) = (self.client.clone(), &self.bridge) else {
            self.task_tails.fail_fetch(&task);
            return;
        };
        let context = self.core.session_context();
        let client_context = client.event_context();
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client
                .request_session_for(
                    client_context,
                    Request::GetTaskOutput {
                        task: task.clone(),
                        tail_lines: TAIL_LINES as u32 + 1,
                    },
                )
                .await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::TaskTail {
                context,
                task,
                result,
            }));
        });
    }

    /// Stops a running subagent.
    pub fn stop_agent(&mut self, agent: AgentId, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::StopAgent { agent }), cx);
    }

    /// Sends a steer message to a live subagent.
    pub fn steer_agent(&mut self, agent: AgentId, text: String, cx: &mut Context<Self>) {
        let trimmed = text.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.dispatch_ui_action(
            Action::Send(Request::SteerAgent {
                agent,
                text: trimmed,
                resume_stopped: false,
            }),
            cx,
        );
    }

    /// Kills a running background task.
    pub fn kill_task(&mut self, task: TaskId, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::KillTask { task }), cx);
    }

    /// Acknowledges a failed background task.
    pub fn ack_task(&mut self, task: TaskId, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::AckTask { task }), cx);
    }

    /// Triggers manual context compaction (`/compact`).
    pub fn compact_now(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::Compact), cx);
    }

    /// Asks the daemon what the window is made of (`Reply::ContextBreakdown` lands in the
    /// session state; the open context view redraws from it).
    pub fn request_context_breakdown(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::ContextBreakdown), cx);
    }

    /// Replaces the results the context view flags (minus `keep`) with stubs.
    pub fn prune_context(&mut self, keep: Vec<String>, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::PruneContext { keep }), cx);
    }

    /// Archives sessions in one request: they leave the list, their history stays. The daemon
    /// answers once for the lot (`Reply::SessionsBulk`), so the user gets one summary.
    pub fn archive_sessions(&mut self, sessions: Vec<SessionId>, cx: &mut Context<Self>) {
        self.bulk_sessions(sessions, BulkSessionOp::Archive, cx);
    }

    /// Deletes sessions for good in one request, answered by one summary.
    pub fn delete_sessions(&mut self, sessions: Vec<SessionId>, cx: &mut Context<Self>) {
        self.bulk_sessions(sessions, BulkSessionOp::Delete, cx);
    }

    fn bulk_sessions(
        &mut self,
        sessions: Vec<SessionId>,
        op: BulkSessionOp,
        cx: &mut Context<Self>,
    ) {
        if sessions.is_empty() {
            return;
        }
        // One request carries at most MAX_BULK_SESSIONS; a longer list goes in several, each
        // answered by its own summary.
        for chunk in sessions.chunks(MAX_BULK_SESSIONS) {
            for session in chunk {
                self.session_statuses.remove(session);
            }
            self.dispatch_ui_action(
                Action::Send(Request::BulkSessions {
                    sessions: chunk.to_vec(),
                    op,
                }),
                cx,
            );
        }
    }

    /// Pins a session to the top of the sidebar or lets it go.
    pub fn pin_session(&mut self, session: SessionId, pinned: bool, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::PinSession { session, pinned }), cx);
    }

    /// Clears the current conversation context (`/clear`).
    pub fn clear_context(&mut self, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::ClearContext), cx);
    }

    /// Requests daemon runtime stats (used by Settings › Daemon).
    pub fn request_runtime_stats(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(bridge) = &self.bridge else {
            return;
        };
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client.request(Request::RuntimeStats).await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::RuntimeStats { result }));
        });
    }

    /// Persists a single config key on a blocking thread and reloads the effective [`Config`].
    pub fn update_setting(
        &mut self,
        key: impl Into<String>,
        value: toml::Value,
        cx: &mut Context<Self>,
    ) {
        let key = key.into();
        if self.refuse_host_setting(&key, cx) {
            return;
        }
        if key == "gui.theme"
            && let Some(raw) = value.as_str()
        {
            self.core.config.gui.theme = Some(raw.to_owned());
            let mut update = AppUpdate::default();
            self.apply_theme_name(raw, &mut update, cx);
            self.emit_update(update, cx);
            cx.notify();
        }
        let paths = self.core.paths.clone();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn_blocking(move || {
            let result = pled_harness_config::update_config_value(&paths, &key, value)
                .and_then(|()| pled_harness_config::load(&paths));
            match result {
                Ok(config) => {
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ConfigUpdated {
                        config: Box::new(config),
                        notice: None,
                        is_error: false,
                    }));
                }
                Err(err) => {
                    let fallback = pled_harness_config::load(&paths).unwrap_or_default();
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ConfigUpdated {
                        config: Box::new(fallback),
                        notice: Some(t!(
                            "shell-config-save-failed",
                            key = &key,
                            error = err.to_string()
                        )),
                        is_error: true,
                    }));
                }
            }
        });
    }

    /// `/instructions enable`: saves the files (and the foreign formats) through the settings
    /// path and confirms with a toast. A remote window refuses, as for any host setting.
    pub fn enable_instructions(&mut self, files: &[String], foreign: bool, cx: &mut Context<Self>) {
        let writes = pled_harness_app::commands::instructions::enable_writes(
            &self.core.config,
            files,
            foreign,
        );
        for (key, value) in writes {
            self.update_setting(key, value, cx);
        }
        if self.remote.is_some() {
            return;
        }
        self.core.push_toast(
            pled_harness_types::ToastLevel::Success,
            t!(
                "app-cmd-instructions-saved",
                targets = pled_harness_app::commands::instructions::enabled_summary(files, foreign)
            ),
            None,
            std::time::Instant::now(),
        );
        self.emit_update(
            AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            },
            cx,
        );
    }

    /// Resets a single config key back to its default on a blocking thread and reloads [`Config`].
    pub fn reset_setting(&mut self, key: impl Into<String>, cx: &mut Context<Self>) {
        let key = key.into();
        if self.refuse_host_setting(&key, cx) {
            return;
        }
        let paths = self.core.paths.clone();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn_blocking(move || {
            let result = pled_harness_config::remove_config_value(&paths, &key)
                .and_then(|()| pled_harness_config::load(&paths));
            match result {
                Ok(config) => {
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ConfigUpdated {
                        config: Box::new(config),
                        notice: None,
                        is_error: false,
                    }));
                }
                Err(err) => {
                    let fallback = pled_harness_config::load(&paths).unwrap_or_default();
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ConfigUpdated {
                        config: Box::new(fallback),
                        notice: Some(t!(
                            "shell-config-reset-failed",
                            key = &key,
                            error = err.to_string()
                        )),
                        is_error: true,
                    }));
                }
            }
        });
    }

    /// Ensures the project file index is built off the UI thread for the current session cwd
    /// (something that lists files — the `@` popup, the palette — is up).
    pub fn ensure_file_index(&mut self) {
        self.drive_file_index(true);
    }

    /// The `@` popup closed: the index is no longer in use, so the next opening refreshes it.
    pub fn release_file_index(&mut self) {
        self.drive_file_index(false);
    }

    fn drive_file_index(&mut self, in_use: bool) {
        // The session folder is on the host: walking the same path here would list this
        // computer's files. The `@` popup has no files in a remote window.
        if self.remote.is_some() {
            return;
        }
        let cwd = self.core.cwd();
        let Some(root) = self.core.file_index.claim_walk(&cwd, in_use) else {
            return;
        };
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn_blocking(move || {
            let index = FileIndex::build(&root);
            let _ = tx.send(GuiBg::FileIndexReady { index });
        });
    }

    fn spawn_file_diff(&mut self, path: String) {
        let Some(client) = self.client.clone() else {
            return;
        };
        // Arms the reply: `BgResponse::FileDiffReady` is dropped unless it names the
        // path marked in flight, so without this the panel waited for its diff forever.
        self.core.session.files.diff_in_flight = Some(path.clone());
        let context = self.core.session_context();
        let client_context = client.event_context();
        let cwd = self.core.cwd();
        let tx = self.bg_tx.clone();
        // The worktree is on the host; this computer's git would diff a different (or no) file.
        let remote = self.remote.as_ref().map(|host| host.name().to_owned());
        self.rt_handle.spawn(async move {
            let diff = match remote {
                Some(host) => pled_harness_vcs::FileDiff {
                    patch: None,
                    status: None,
                    truncated: false,
                    note: Some(t!("shell-diff-remote-note", host = &host)),
                },
                None => pled_harness_vcs::file_diff(&cwd, &path).await,
            };
            let _ = tx.send(GuiBg::FileDiffReady {
                context,
                client_context,
                path,
                diff,
            });
        });
    }
}
