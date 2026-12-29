//! Full-view management, rail detail navigation, and child-entity event dispatchers for [`Shell`].

use std::time::Instant;

use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Focusable, ModifiersChangedEvent, Window};
use pled_harness_app::commands::{MenuTarget, UiCommand};
use pled_harness_app::state::{AlertKind, CellKind, PanelTarget};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::{
    AgentId, ModelRoute, Reply, Request, SessionId, TranscriptItem, UsagePeriod,
};

use crate::composer::ComposerEvent;
use crate::embed::SettingsRequest;
use crate::notifications::{NotificationKind, NotificationRequest, notify_for_hosting};
use crate::overlays::context_menu::{
    SelectionAction, SelectionContext, SelectionMenu, SelectionMenuEvent,
};
use crate::overlays::models::ModelUseFor;
use crate::overlays::peek::{PeekEntry, build_peek_entries};
use crate::theme::{ActiveTheme as _, ThemeMode};
use crate::transcript::TranscriptViewEvent;
use crate::views::{
    ContextView, ContextViewEvent, EmptySessionEvent, EmptyShortcutAction, UsageView,
    UsageViewEvent,
};
use crate::widgets::log_view::is_problem_line;
use crate::window_title::{WindowTitleStatus, apply_window_title, format_live_title};

use super::layout::{ActiveView, RailDetail};
use super::overlays::{ActiveOverlay, build_context_snapshot};
use super::rail_detail::TaskLogFilter;
use super::root::Shell;
use super::settings_pane::{SettingsPane, SettingsPaneEvent};

impl Shell {
    /// Shows the settings on `tab`: a page of this shell when standalone; when embedded the host
    /// decides (by default Pled Harness's own settings window opens).
    pub(crate) fn open_settings(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_at(tab, None, window, cx);
    }

    /// Shows the settings on `tab`, optionally highlighting/scrolling to `focus_key`.
    pub(crate) fn open_settings_at(
        &mut self,
        tab: SettingsTab,
        focus_key: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(window, cx);
        self.drawer = None;
        if let Some(host) = self.hosting.host().cloned() {
            let mut req = SettingsRequest::new(self.app.clone(), tab);
            if let Some(key) = focus_key {
                req = req.with_focus_key(key);
            }
            host.open_settings(req, window, cx);
            cx.notify();
            return;
        }
        let app = self.app.clone();
        let pane = cx.new(|cx| {
            let mut pane = SettingsPane::new(app, tab, window, cx);
            if let Some(key) = focus_key {
                pane.jump_to_key(tab, key, window, cx);
            }
            pane
        });
        let sub = cx.subscribe_in(
            &pane,
            window,
            |this, _, event: &SettingsPaneEvent, window, cx| match event {
                SettingsPaneEvent::Close => this.close_full_view(window, cx),
                SettingsPaneEvent::ImportSetupFile => {
                    this.prompt_import_setup_file(window, cx);
                }
            },
        );
        self.settings_pane = Some(pane);
        self.context_view = None;
        self.usage_view = None;
        self.view_sub = Some(sub);
        self.active_view = ActiveView::Settings;
        cx.notify();
    }

    pub(super) fn open_usage_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlay(window, cx);
        self.drawer = None;
        let initial_period = UsagePeriod::Days30;
        let view = cx.new(|cx| UsageView::new(initial_period, window, cx));
        let sub = cx.subscribe_in(
            &view,
            window,
            |this, _, ev: &UsageViewEvent, window, cx| match ev {
                UsageViewEvent::Close => this.close_full_view(window, cx),
                UsageViewEvent::SelectPeriod(period) => {
                    this.usage_req_gen = this.usage_req_gen.wrapping_add(1);
                    let req_gen = this.usage_req_gen;
                    this.fetch_usage_overview(*period, false, true, false, req_gen, cx);
                }
                UsageViewEvent::Refresh {
                    period,
                    refresh_quotas,
                } => {
                    this.usage_req_gen = this.usage_req_gen.wrapping_add(1);
                    let req_gen = this.usage_req_gen;
                    this.fetch_usage_overview(
                        *period,
                        *refresh_quotas,
                        !*refresh_quotas,
                        false,
                        req_gen,
                        cx,
                    );
                }
                UsageViewEvent::RedeemResetCredit { provider } => {
                    this.redeem_usage_reset_credit(provider.clone(), cx);
                }
            },
        );
        window.focus(&view.focus_handle(cx), cx);
        self.usage_view = Some(view);
        self.context_view = None;
        self.settings_pane = None;
        self.view_sub = Some(sub);
        self.active_view = ActiveView::Usage;
        // Two-phase progressive load: render local SQLite rollups immediately while
        // live provider quotas refresh in the background without blocking the view.
        self.usage_req_gen = self.usage_req_gen.wrapping_add(1);
        let req_gen = self.usage_req_gen;
        self.fetch_usage_overview(initial_period, false, false, true, req_gen, cx);
        self.fetch_usage_overview(initial_period, true, false, false, req_gen, cx);
        cx.notify();
    }

    fn fetch_usage_overview(
        &mut self,
        period: UsagePeriod,
        refresh_quotas: bool,
        preserve_live: bool,
        keep_refreshing: bool,
        req_gen: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.usage_view.clone() else {
            return;
        };
        if refresh_quotas {
            view.update(cx, |v, cx| v.set_refreshing_quotas(true, cx));
        }
        let req = Request::GetUsageOverview {
            period,
            refresh_quotas,
        };
        let Some(rx) = self.app.read(cx).request_daemon(req) else {
            view.update(cx, |v, cx| {
                v.set_error(Some(t!("shell-error-not-connected-daemon")), cx);
            });
            return;
        };
        let weak_self = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = rx.await;
            let is_current = weak_self
                .read_with(cx, |this, _| this.usage_req_gen == req_gen)
                .unwrap_or(false);
            if !is_current {
                return;
            }
            view.update(cx, |v, cx| match result {
                Ok(Ok(Reply::UsageOverview(overview))) => {
                    v.set_overview_preserving_quotas(*overview, preserve_live, keep_refreshing, cx);
                }
                Ok(Ok(Reply::Error { message })) => v.set_error(Some(message), cx),
                Ok(Err(err)) => v.set_error(Some(err), cx),
                Ok(Ok(_)) | Err(_) => {
                    v.set_error(Some(t!("shell-error-unexpected-daemon-reply")), cx);
                }
            });
        })
        .detach();
    }

    fn redeem_usage_reset_credit(&mut self, provider: String, cx: &mut Context<Self>) {
        let Some(view) = self.usage_view.clone() else {
            return;
        };
        let req = Request::RedeemResetCredit {
            provider: provider.clone(),
        };
        let Some(rx) = self.app.read(cx).request_daemon(req) else {
            view.update(cx, |v, cx| {
                v.set_error(Some(t!("shell-error-not-connected-daemon")), cx);
            });
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let refresh_credits = match result {
                Ok(Ok(Reply::ResetRedeemed(redeemed))) => {
                    let ok = redeemed.ok;
                    let code = redeemed.code;
                    let credits = redeemed.credits;
                    view.update(cx, |v, cx| {
                        if let Some(credits) = credits.clone() {
                            v.apply_reset_credits(credits, cx);
                        } else {
                            v.set_redeeming(None, cx);
                        }
                        if !ok {
                            v.set_error(Some(code), cx);
                        }
                    });
                    credits.is_none()
                }
                Ok(Ok(Reply::ResetCredits(credits))) => {
                    view.update(cx, |v, cx| v.apply_reset_credits(*credits, cx));
                    false
                }
                Ok(Ok(Reply::Error { message })) => {
                    view.update(cx, |v, cx| v.set_error(Some(message), cx));
                    false
                }
                Ok(Err(err)) => {
                    view.update(cx, |v, cx| v.set_error(Some(err), cx));
                    false
                }
                Ok(Ok(_)) | Err(_) => {
                    view.update(cx, |v, cx| {
                        v.set_error(Some(t!("shell-error-unexpected-daemon-reply")), cx);
                    });
                    false
                }
            };
            if refresh_credits {
                let maybe_rx = this
                    .update(cx, |shell, cx| {
                        shell
                            .app
                            .read(cx)
                            .request_daemon(Request::ResetCredits { provider })
                    })
                    .ok()
                    .flatten();
                if let Some(rx) = maybe_rx
                    && let Ok(Ok(Reply::ResetCredits(credits))) = rx.await
                {
                    view.update(cx, |v, cx| v.apply_reset_credits(*credits, cx));
                }
            }
        })
        .detach();
    }

    pub(super) fn open_context_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_rate_limits_if_stale(cx);
        self.close_overlay(window, cx);
        self.drawer = None;
        self.context_kept.clear();
        self.app
            .update(cx, |app, cx| app.request_context_breakdown(cx));
        let snap = build_context_snapshot(self.app.read(cx), &self.context_kept);
        let view = cx.new(|cx| ContextView::new(snap, window, cx));
        let sub = cx.subscribe_in(
            &view,
            window,
            |this, view, ev: &ContextViewEvent, window, cx| match ev {
                ContextViewEvent::Close => this.close_full_view(window, cx),
                ContextViewEvent::CompactNow => {
                    this.app.update(cx, |app, cx| app.compact_now(cx));
                }
                ContextViewEvent::PruneNow { .. } => {
                    // The daemon recomputes what is flagged; only the kept ids travel.
                    let keep: Vec<String> = this.context_kept.iter().cloned().collect();
                    this.app.update(cx, |app, cx| app.prune_context(keep, cx));
                }
                ContextViewEvent::SetChunkKeep { id, keep } => {
                    if *keep {
                        this.context_kept.insert(id.0.to_string());
                    } else {
                        this.context_kept.remove(&*id.0);
                    }
                }
                ContextViewEvent::KeepAll => {
                    let flagged: Vec<String> = view
                        .read(cx)
                        .snapshot()
                        .chunks
                        .iter()
                        .filter(|chunk| chunk.has_prune_mark())
                        .map(|chunk| chunk.id.0.to_string())
                        .collect();
                    this.context_kept.extend(flagged);
                }
                ContextViewEvent::AllowAllPruning => this.context_kept.clear(),
            },
        );
        window.focus(&view.focus_handle(cx), cx);
        self.context_view = Some(view);
        self.usage_view = None;
        self.settings_pane = None;
        self.view_sub = Some(sub);
        self.active_view = ActiveView::Context;
        cx.notify();
    }

    pub(super) fn close_full_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Chat;
        self.context_view = None;
        self.usage_view = None;
        self.context_kept.clear();
        self.settings_pane = None;
        self.view_sub = None;
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(super) fn open_rail_detail(
        &mut self,
        detail: RailDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The panel target is what the daemon-side panel loads; the output viewer has its own
        // reads and no panel, so opening it lets go of the one a previous detail held.
        let keeps_webview = matches!(detail, RailDetail::WebPreview { .. });
        if !keeps_webview {
            self.close_live_webview();
        }
        let target = match &detail {
            RailDetail::Agent(id) => Some(PanelTarget::Agent(id.clone())),
            RailDetail::Task(id) => Some(PanelTarget::Task(id.clone())),
            RailDetail::FileDiff(path) => Some(PanelTarget::FileDiff { path: path.clone() }),
            RailDetail::ToolOutput(_) | RailDetail::File(_) | RailDetail::WebPreview { .. } => None,
        };
        let output_call = match &detail {
            RailDetail::ToolOutput(call_id) => Some(call_id.clone()),
            RailDetail::Agent(_)
            | RailDetail::Task(_)
            | RailDetail::FileDiff(_)
            | RailDetail::File(_)
            | RailDetail::WebPreview { .. } => None,
        };
        let file = match &detail {
            RailDetail::File(path) => Some(path.clone()),
            RailDetail::Agent(_)
            | RailDetail::Task(_)
            | RailDetail::FileDiff(_)
            | RailDetail::ToolOutput(_)
            | RailDetail::WebPreview { .. } => None,
        };
        let has_file = file.is_some();
        self.rail_detail = Some(detail);
        self.rail_find.close();
        self.rail_find_input
            .update(cx, |inp, cx| inp.clear(window, cx));
        self.rail_detail_scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        if !has_file {
            self.clear_rail_file_view();
        }
        self.task_filter = TaskLogFilter::All;
        self.app.update(cx, |app, cx| {
            match target {
                Some(target) => app.open_panel(target, cx),
                None => app.close_panel(cx),
            }
            match output_call {
                // Only the main agent's rows can ask: the transcript pane draws no other.
                Some(call_id) => app.open_tool_output(AgentId::main(), call_id, cx),
                None => app.close_tool_output(cx),
            }
            match file {
                Some(path) => app.open_file_viewer(path, cx),
                None => app.close_file_viewer(cx),
            }
        });
        if self.may_move_focus(window, cx) {
            window.focus(&self.rail_detail_focus, cx);
        }
        cx.notify();
    }

    pub(super) fn open_web_preview(
        &mut self,
        url: String,
        source_file: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rail_pref = true;
        self.open_rail_detail(
            RailDetail::WebPreview {
                url: url.clone(),
                source_file: source_file.clone(),
            },
            window,
            cx,
        );
        if !crate::webview::is_allowed_preview_url(&url) {
            self.close_live_webview();
            *self.live_webview.borrow_mut() =
                Some(crate::webview::LiveWebView::open(url, source_file, window));
            cx.notify();
            return;
        }
        let reuse = {
            let mut slot = self.live_webview.borrow_mut();
            if let Some(wv) = slot.as_mut()
                && wv.is_active()
            {
                if wv.navigate(&url) {
                    wv.set_source_file(source_file.clone());
                }
                true
            } else {
                false
            }
        };
        if !reuse {
            let wv = crate::webview::LiveWebView::open(url.clone(), source_file, window);
            let active = wv.is_active();
            *self.live_webview.borrow_mut() = Some(wv);
            if active {
                self.start_webview_pump(cx);
            } else {
                self.webview_pump_task = None;
                let previews = self.transcript.read(cx).web_previews().clone();
                previews.update(cx, |previews, cx| previews.shoot(url, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn close_live_webview(&mut self) {
        self.webview_pump_task = None;
        if let Some(mut wv) = self.live_webview.borrow_mut().take() {
            wv.shutdown();
        }
    }

    fn start_webview_pump(&mut self, cx: &mut Context<Self>) {
        if self.webview_pump_task.is_some() {
            return;
        }
        let slot = std::rc::Rc::clone(&self.live_webview);
        self.webview_pump_task = Some(cx.spawn(async move |this, cx| {
            let mut last_url = String::new();
            let mut last_loading = false;
            loop {
                let sleep_ms = {
                    let guard = slot.borrow();
                    match guard.as_ref() {
                        Some(wv) if wv.is_active() => {
                            if wv.is_visible() {
                                16
                            } else {
                                250
                            }
                        }
                        Some(_) | None => break,
                    }
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(sleep_ms))
                    .await;
                let (keep_going, changed) = {
                    let guard = slot.borrow();
                    match guard.as_ref() {
                        Some(wv) if wv.is_active() => {
                            if !wv.is_visible() {
                                (true, false)
                            } else {
                                wv.pump();
                                let url = wv.current_url();
                                let loading = wv.is_loading();
                                let changed = url != last_url || loading != last_loading;
                                last_url = url;
                                last_loading = loading;
                                (true, changed)
                            }
                        }
                        Some(_) | None => (false, false),
                    }
                };
                if !keep_going {
                    break;
                }
                if changed {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }
            let _ = this.update(cx, |shell, _| shell.webview_pump_task = None);
        }));
    }

    pub(super) fn close_rail_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_live_webview();
        self.rail_detail = None;
        self.rail_find.close();
        self.rail_find_input
            .update(cx, |inp, cx| inp.clear(window, cx));
        self.clear_rail_file_view();
        self.app.update(cx, |app, cx| {
            app.close_panel(cx);
            app.close_tool_output(cx);
            app.close_file_viewer(cx);
        });
        if self.active_view == ActiveView::Chat && self.first_run.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_rail_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rail_find.open();
        self.recompute_rail_find(cx);
        self.rail_find_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_rail_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.rail_find.is_open() {
            return;
        }
        self.rail_find.close();
        self.rail_find_input
            .update(cx, |inp, cx| inp.clear(window, cx));
        self.sync_rail_file_find(None, cx);
        if self.rail_detail.is_some() && self.may_move_focus(window, cx) {
            window.focus(&self.rail_detail_focus, cx);
        }
        cx.notify();
    }

    pub(super) fn step_rail_find(
        &mut self,
        delta: i32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if delta < 0 {
            self.rail_find.prev();
        } else {
            self.rail_find.next();
        }
        if matches!(self.rail_detail, Some(RailDetail::File(_))) {
            let hl = self.rail_find.to_highlight();
            self.sync_rail_file_find(hl, cx);
        }
        cx.notify();
    }

    pub(super) fn on_rail_find_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        self.rail_find.set_query(query);
        self.recompute_rail_find(cx);
        cx.notify();
    }

    pub(super) fn recompute_rail_find(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = self.rail_detail.clone() else {
            self.rail_find.set_matches(Vec::new(), false);
            self.sync_rail_file_find(None, cx);
            return;
        };
        let is_file = matches!(detail, RailDetail::File(_));
        let texts: Vec<String> = {
            let app = self.app.read(cx);
            match detail {
                RailDetail::Agent(agent_id) => {
                    let items: Vec<TranscriptItem> = app
                        .core
                        .session
                        .panel
                        .owned_agent_transcript(&agent_id)
                        .map(|tr| {
                            tr.cells
                                .iter()
                                .filter_map(|cell| match &cell.kind {
                                    CellKind::Item(kind) => Some(TranscriptItem {
                                        seq: cell.id,
                                        agent: agent_id.clone(),
                                        ts_ms: cell.ts_ms,
                                        kind: kind.clone(),
                                    }),
                                    CellKind::Gap
                                    | CellKind::BackgroundResult(_)
                                    | CellKind::WarnBlock(_) => None,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    build_peek_entries(&items, 48)
                        .0
                        .into_iter()
                        .filter_map(|entry| match entry {
                            PeekEntry::Message { text, .. } => Some(text),
                            PeekEntry::Tool(_)
                            | PeekEntry::ToolGroup(_)
                            | PeekEntry::Permission { .. } => None,
                        })
                        .collect()
                }
                RailDetail::Task(task_id) => {
                    let target = PanelTarget::Task(task_id);
                    app.core
                        .session
                        .panel
                        .owned_lines(&target)
                        .unwrap_or(&[])
                        .iter()
                        .filter(|line| match self.task_filter {
                            TaskLogFilter::All => true,
                            TaskLogFilter::Problems => is_problem_line(line),
                        })
                        .cloned()
                        .collect()
                }
                RailDetail::ToolOutput(_) => app
                    .output_viewer
                    .as_ref()
                    .and_then(|v| v.page())
                    .map(|p| p.lines.clone())
                    .unwrap_or_default(),
                RailDetail::FileDiff(path) => app
                    .core
                    .session
                    .panel
                    .diff
                    .as_ref()
                    .filter(|d| d.path == path)
                    .and_then(|d| d.patch.as_deref())
                    .map(|patch| patch.lines().map(ToOwned::to_owned).collect())
                    .unwrap_or_default(),
                RailDetail::File(_) => app
                    .file_viewer
                    .as_ref()
                    .and_then(|v| v.page())
                    .map(|p| vec![p.text.clone()])
                    .unwrap_or_default(),
                RailDetail::WebPreview { .. } => Vec::new(),
            }
        };
        self.rail_find
            .recompute_in_texts(texts.iter().map(String::as_str));
        if is_file {
            let hl = self.rail_find.to_highlight();
            self.sync_rail_file_find(hl, cx);
        }
    }

    pub(super) fn forward_pending_alerts(
        &mut self,
        alerts: &[(AlertKind, String)],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (enabled, session_id, session_title) = {
            let app = self.app.read(cx);
            let enabled = app.core.config.ui.desktop_notifications;
            let meta = app.core.session.meta.as_ref();
            let id = meta.map(|m| m.id.clone());
            let title = meta
                .map(|m| {
                    if self.session_spoilers.is_spoilered(&m.id) {
                        t!("shell-spoiler-hidden-title")
                    } else {
                        m.title()
                    }
                })
                .unwrap_or_default();
            (enabled, id, title)
        };
        let Some(session_id) = session_id else {
            return;
        };
        let finished_text = t!("app-notice-turn-finished");
        for (kind, body) in alerts {
            let notif_kind = match kind {
                AlertKind::TurnEnded => {
                    if *body == finished_text {
                        NotificationKind::TurnFinished
                    } else {
                        NotificationKind::TurnFailed
                    }
                }
                AlertKind::Permission | AlertKind::Question => NotificationKind::NeedsAttention,
            };
            let request = NotificationRequest {
                session_id: session_id.clone(),
                session_title: session_title.clone(),
                body: body.clone(),
                kind: notif_kind,
            };
            let _ = notify_for_hosting(enabled, &self.hosting, window, &request, cx);
        }
    }

    pub(super) fn sync_window_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (enabled, session_title, status, remote_name) = {
            let app = self.app.read(cx);
            let enabled = app.core.config.ui.live_window_title;
            let meta = app.core.session.meta.as_ref();
            let title =
                meta.and_then(|m| (!self.session_spoilers.is_spoilered(&m.id)).then(|| m.title()));
            let status = meta
                .map(|m| WindowTitleStatus::from(app.session_status(&m.id)))
                .unwrap_or(WindowTitleStatus::Idle);
            let remote = app.remote().map(|host| host.name().to_owned());
            (enabled, title, status, remote)
        };
        let next = format_live_title(
            enabled,
            &self.base_window_title,
            session_title.as_deref(),
            status,
            remote_name.as_deref(),
        );
        apply_window_title(window, &mut self.last_applied_window_title, &next);
    }

    pub(super) fn open_selection_menu(
        &mut self,
        menu_ev: &crate::markdown::SelectionContextMenuEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prior = self.capture_pre_overlay_focus(window, cx);
        let menu = cx.new(|cx| SelectionMenu::from_markdown_event(menu_ev, window, cx));
        let sub = cx.subscribe_in(
            &menu,
            window,
            |this, entity, ev: &SelectionMenuEvent, window, cx| match ev {
                SelectionMenuEvent::Selected(action) => {
                    let selection_ctx = entity.read(cx).context().clone();
                    this.close_overlay(window, cx);
                    this.handle_selection_action(*action, &selection_ctx, window, cx);
                }
                SelectionMenuEvent::Closed => this.close_overlay(window, cx),
            },
        );
        self.set_overlay(ActiveOverlay::Selection(menu), Some(sub), prior, cx);
    }

    pub(super) fn on_transcript_event(
        &mut self,
        event: &TranscriptViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TranscriptViewEvent::SelectionContextMenu(menu_ev) => {
                self.open_selection_menu(menu_ev, window, cx);
            }
            TranscriptViewEvent::LinkClicked(url) => self.open_link(url, window, cx),
            TranscriptViewEvent::PreviewUrl(url) => {
                self.open_web_preview(url.clone(), None, window, cx);
            }
            TranscriptViewEvent::OpenFile(path) => self.open_abs_file(path, window, cx),
            TranscriptViewEvent::PermissionDecision {
                id,
                decision,
                reason,
            } => {
                self.app.update(cx, |app, cx| {
                    app.reply_permission(id.clone(), *decision, reason.clone(), cx);
                });
                if self.active_view == ActiveView::Chat && self.first_run.is_none() {
                    self.focus_composer(window, cx);
                }
            }
            TranscriptViewEvent::ExplainPermission(id) => {
                self.app
                    .update(cx, |app, cx| app.explain_permission(id.clone(), cx));
            }
            TranscriptViewEvent::AnswerQuestion { id, answer } => {
                self.app.update(cx, |app, cx| {
                    app.answer_question(id.clone(), answer.clone(), cx);
                });
                if self.active_view == ActiveView::Chat && self.first_run.is_none() {
                    self.focus_composer(window, cx);
                }
            }
            TranscriptViewEvent::ShowToolDetails(call_id) => {
                self.app.update(cx, |app, cx| {
                    app.request_tool_details(AgentId::main(), call_id.clone(), cx);
                });
            }
            TranscriptViewEvent::ShowToolOutput(call_id) => {
                self.rail_pref = true;
                self.open_rail_detail(RailDetail::ToolOutput(call_id.clone()), window, cx);
            }
            TranscriptViewEvent::ShowTaskTail(task_id) => {
                self.app
                    .update(cx, |app, _| app.retry_task_tail(task_id.clone()));
            }
            TranscriptViewEvent::EnsureTaskTail(task_id) => {
                self.app
                    .update(cx, |app, _| app.request_task_tail(task_id.clone()));
            }
            TranscriptViewEvent::OpenTask(task_id) => {
                self.rail_pref = true;
                self.open_rail_detail(RailDetail::Task(task_id.clone()), window, cx);
            }
            TranscriptViewEvent::LoadOlderHistory => {
                self.app.update(cx, |app, cx| app.load_older_history(cx));
            }
            TranscriptViewEvent::OpenModelPicker => {
                self.open_model_picker(None, window, cx);
            }
            TranscriptViewEvent::BranchFrom {
                item_seq,
                exclusive,
                prefill,
            } => {
                let item_seq = *item_seq;
                let exclusive = *exclusive;
                let prefill = prefill.clone();
                self.app.update(cx, |app, cx| {
                    if let Some(session) = app.core.session.meta.as_ref().map(|m| m.id.clone()) {
                        app.clone_session(session, Some(item_seq), exclusive, None, prefill, cx);
                    }
                });
            }
            TranscriptViewEvent::SyncFileLinks => {
                self.app.update(cx, |app, cx| {
                    self.transcript.update(cx, |view, cx| {
                        view.flush_pending_file_links(app, cx);
                    });
                });
            }
            TranscriptViewEvent::FindClosed | TranscriptViewEvent::LightboxClosed => {
                self.focus_composer(window, cx);
            }
        }
    }

    pub(super) fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Submit {
                text,
                images,
                files,
                steer,
            } => {
                self.double_esc.reset();
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                self.app.update(cx, |app, cx| {
                    app.submit_prompt_with_files(
                        text.clone(),
                        images.clone(),
                        files.clone(),
                        *steer,
                        cx,
                    );
                });
            }
            ComposerEvent::SendNow {
                text,
                images,
                files,
            } => {
                self.double_esc.reset();
                self.composer.update(cx, |c, cx| c.set_esc_armed(false, cx));
                self.app.update(cx, |app, cx| {
                    app.send_prompt_now_with_files(text.clone(), images.clone(), files.clone(), cx);
                });
            }
            ComposerEvent::SendQueuedNow => {
                self.app
                    .update(cx, |app, cx| app.send_queued_prompt_now(cx));
                self.sync_composer_chrome(cx);
            }
            ComposerEvent::InterruptAndRunNow => {
                self.app.update(cx, |app, cx| app.interrupt(cx));
            }
            ComposerEvent::SetupFileDropped(path) => {
                self.import_setup_from_path(path.clone(), false, window, cx);
            }
            ComposerEvent::AttachRejected(rejection) => {
                self.toast_error(&t!("shell-attach-failed"), Some(rejection.message()), cx);
            }
            ComposerEvent::Stop => {
                self.app.update(cx, |app, cx| app.interrupt(cx));
            }
            ComposerEvent::RecallQueued => {
                // Queued prompts wait client-side until the turn ends, so the
                // newest one can be taken back before it reaches the daemon.
                let prompt = self
                    .app
                    .update(cx, |app, _| app.core.session.input.queue_pop_back());
                if let Some(prompt) = prompt {
                    self.composer.update(cx, |c, cx| {
                        c.restore_queued_message(&prompt.text, prompt.images, prompt.files, cx)
                    });
                }
                self.sync_composer_chrome(cx);
            }
            ComposerEvent::ModeCycle => {
                self.app.update(cx, |app, cx| app.cycle_mode(cx));
            }
            ComposerEvent::ModeWheel(step) => {
                self.app.update(cx, |app, cx| app.step_mode(*step, cx));
            }
            ComposerEvent::EffortWheel(step) => {
                self.app.update(cx, |app, cx| app.step_effort(*step, cx));
            }
            ComposerEvent::OpenModelPicker => {
                self.open_model_picker(None, window, cx);
            }
            ComposerEvent::MentionPopup { open } => {
                self.app.update(cx, |app, _| {
                    if *open {
                        app.ensure_file_index();
                    } else {
                        app.release_file_index();
                    }
                });
            }
            ComposerEvent::OpenEffortMenu => {
                if matches!(self.overlay, Some(ActiveOverlay::EffortPopover { .. })) {
                    self.close_overlay(window, cx);
                } else {
                    let prior = self.capture_pre_overlay_focus(window, cx);
                    let anchor = self.composer.read(cx).effort_anchor_bounds(window, cx);
                    self.set_overlay(ActiveOverlay::EffortPopover { anchor }, None, prior, cx);
                }
            }
            ComposerEvent::VoiceToggle => {
                self.toggle_voice_input(crate::voice::VoiceTrigger::Button, cx);
            }
            ComposerEvent::VoiceMenu { anchor } => {
                let prior = self.capture_pre_overlay_focus(window, cx);
                let (selected_device, live_mode, noise_suppression) = {
                    let v = &self.app.read(cx).core.config.voice;
                    (v.device.clone(), v.live_mode, v.noise_suppression)
                };
                let menu = cx.new(|cx| {
                    super::voice_menu::VoiceMenu::new(
                        *anchor,
                        selected_device,
                        live_mode,
                        noise_suppression,
                        window,
                        cx,
                    )
                });
                let sub = cx.subscribe_in(
                    &menu,
                    window,
                    |this, _, ev: &super::voice_menu::VoiceMenuEvent, window, cx| {
                        this.close_overlay(window, cx);
                        match ev {
                            super::voice_menu::VoiceMenuEvent::Close => {}
                            super::voice_menu::VoiceMenuEvent::SelectDevice(dev) => {
                                let value = pled_harness_config::toml::Value::String(
                                    dev.clone().unwrap_or_default(),
                                );
                                this.app.update(cx, |app, cx| {
                                    app.update_setting("voice.device", value, cx);
                                });
                            }
                            super::voice_menu::VoiceMenuEvent::ToggleLiveMode(enabled) => {
                                this.app.update(cx, |app, cx| {
                                    app.update_setting(
                                        "voice.live_mode",
                                        pled_harness_config::toml::Value::Boolean(*enabled),
                                        cx,
                                    );
                                });
                            }
                            super::voice_menu::VoiceMenuEvent::ToggleNoiseSuppression(enabled) => {
                                this.app.update(cx, |app, cx| {
                                    app.update_setting(
                                        "voice.noise_suppression",
                                        pled_harness_config::toml::Value::Boolean(*enabled),
                                        cx,
                                    );
                                });
                            }
                            super::voice_menu::VoiceMenuEvent::ChooseModel => {
                                this.open_model_picker_for_kind(
                                    None,
                                    Some(pled_harness_types::ModelKind::Stt),
                                    window,
                                    cx,
                                );
                            }
                            super::voice_menu::VoiceMenuEvent::OpenSettings => {
                                this.open_settings_at(
                                    SettingsTab::Input,
                                    Some("voice.model"),
                                    window,
                                    cx,
                                );
                            }
                        }
                    },
                );
                self.set_overlay(ActiveOverlay::VoiceMenu(menu), Some(sub), prior, cx);
            }
            ComposerEvent::VoiceFinish => {
                self.voice_key_down_at = None;
                self.app.update(cx, |app, cx| app.finish_voice(cx));
            }
            ComposerEvent::VoiceCancel => {
                self.voice_key_down_at = None;
                self.app.update(cx, |app, cx| app.cancel_voice(cx));
            }
        }
    }

    pub(super) fn on_empty_session_event(
        &mut self,
        event: &EmptySessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EmptySessionEvent::OpenContextFile(path) => {
                self.composer.update(cx, |c, cx| {
                    c.insert_text(&format!("@{path}"), cx);
                });
                self.focus_composer(window, cx);
            }
            EmptySessionEvent::OpenSession(id) => {
                self.app
                    .update(cx, |app, cx| app.switch_session(id.clone(), cx));
            }
            EmptySessionEvent::BrowseSessions => self.open_sessions(window, cx),
            EmptySessionEvent::TriggerShortcut(shortcut) => match shortcut {
                EmptyShortcutAction::CommandPalette => self.open_palette("", window, cx),
                EmptyShortcutAction::Shortcuts => self.open_shortcuts(window, cx),
                EmptyShortcutAction::ModelPicker => self.open_model_picker(None, window, cx),
                EmptyShortcutAction::CycleEffort => {
                    self.app.update(cx, |app, cx| app.cycle_effort(cx));
                }
                EmptyShortcutAction::CycleMode => {
                    self.app.update(cx, |app, cx| app.cycle_mode(cx));
                }
                EmptyShortcutAction::Sessions => self.open_sessions(window, cx),
                EmptyShortcutAction::SlashCommands => {
                    self.composer.update(cx, |c, cx| c.set_text("/", cx));
                    self.focus_composer(window, cx);
                }
                EmptyShortcutAction::MentionFiles => {
                    self.app.update(cx, |app, _| app.ensure_file_index());
                    self.composer.update(cx, |c, cx| c.set_text("@", cx));
                    self.focus_composer(window, cx);
                }
            },
        }
    }

    pub(super) fn handle_ui_command(
        &mut self,
        cmd: &UiCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            UiCommand::LoginPicker => self.open_model_picker(None, window, cx),
            UiCommand::ModelPicker { query } => self.open_model_picker(query.clone(), window, cx),
            UiCommand::EffortPicker { .. } => {
                let prior = self.capture_pre_overlay_focus(window, cx);
                let anchor = self.composer.read(cx).effort_anchor_bounds(window, cx);
                self.set_overlay(ActiveOverlay::EffortPopover { anchor }, None, prior, cx);
            }
            UiCommand::ModePicker { .. } => {
                self.app.update(cx, |app, cx| app.cycle_mode(cx));
            }
            UiCommand::ThemePicker => self.open_settings(SettingsTab::Appearance, window, cx),
            UiCommand::SetTheme(name) => {
                self.app.update(cx, |app, cx| {
                    app.update_setting(
                        "gui.theme",
                        pled_harness_config::toml::Value::String(name.clone()),
                        cx,
                    );
                });
            }
            UiCommand::EnableInstructions { files, foreign } => {
                self.app
                    .update(cx, |app, cx| app.enable_instructions(files, *foreign, cx));
            }
            UiCommand::OpenMenu(target) => match target {
                MenuTarget::Root => self.open_palette("", window, cx),
                MenuTarget::Sessions => self.open_sessions(window, cx),
                MenuTarget::Mcp => self.open_settings(SettingsTab::Tools, window, cx),
                MenuTarget::Plugins { .. } => self.open_settings(SettingsTab::Plugins, window, cx),
                MenuTarget::Keys | MenuTarget::Help => self.open_shortcuts(window, cx),
                MenuTarget::Import => self.open_settings(SettingsTab::Providers, window, cx),
            },
            UiCommand::OpenSettings => self.open_settings(SettingsTab::Appearance, window, cx),
            UiCommand::OpenUsage => self.open_usage_view(window, cx),
            UiCommand::CopyText { text, code_only: _ } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.app.update(cx, |app, cx| {
                    app.show_toast(
                        pled_harness_types::ToastLevel::Success,
                        &t!("shell-copy-copied"),
                        cx,
                    );
                });
            }
            UiCommand::OpenRemote => self.open_settings(SettingsTab::Remote, window, cx),
            UiCommand::OpenBugReport { initial_text } => {
                self.open_bug_report_dialog(initial_text.clone(), window, cx);
            }
            UiCommand::OpenFeedback { initial_text } => {
                self.open_feedback_dialog(initial_text.clone(), window, cx);
            }
            UiCommand::Quit => cx.quit(),
            UiCommand::SessionLeft => {
                self.close_live_webview();
                self.rail_detail = None;
                self.clear_rail_file_view();
                cx.notify();
            }
        }
    }

    pub(super) fn handle_palette_item(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action_id) = id.strip_prefix("action:") {
            match action_id {
                "new_session" => self.trigger_new_session(window, cx),
                "clone_session" => {
                    self.app.update(cx, |app, cx| {
                        if let Some(session) = app.core.session.meta.as_ref().map(|m| m.id.clone())
                        {
                            app.clone_session(session, None, false, None, None, cx);
                        }
                    });
                }
                "branch_latest" => {
                    self.app.update(cx, |app, cx| app.branch_from_latest(cx));
                }
                "sessions" => self.open_sessions(window, cx),
                "model_picker" => self.open_model_picker(None, window, cx),
                "cycle_mode" => self.app.update(cx, |app, cx| app.cycle_mode(cx)),
                "cycle_effort" => self.app.update(cx, |app, cx| app.cycle_effort(cx)),
                "voice" => {
                    self.focus_composer(window, cx);
                    self.toggle_voice_input(crate::voice::VoiceTrigger::Button, cx);
                }
                "context" => self.open_context_view(window, cx),
                "compact" => self.app.update(cx, |app, cx| app.compact_now(cx)),
                "clear" => self.app.update(cx, |app, cx| app.clear_context(cx)),
                "settings" => self.open_settings(SettingsTab::Appearance, window, cx),
                "usage" => self.open_usage_view(window, cx),
                "prompt_history" => self.open_prompt_history(window, cx),
                "toggle_beginner_mode" => {
                    let next = !self.app.read(cx).is_beginner_mode();
                    self.app.update(cx, |app, cx| {
                        app.update_setting(
                            "ui.beginner_mode",
                            pled_harness_config::toml::Value::Boolean(next),
                            cx,
                        );
                    });
                }
                super::root_remote::CONNECT_REMOTE => self.open_connect_remote(cx),
                "report_bug" => self.open_bug_report_dialog(None, window, cx),
                "send_feedback" => self.open_feedback_dialog(None, window, cx),
                "shortcuts" => self.open_shortcuts(window, cx),
                "toggle_sidebar" => self.toggle_sidebar_inner(window, cx),
                "toggle_rail" => self.toggle_rail_inner(cx),
                "switch_theme" => {
                    let next_name = match cx.theme().mode {
                        ThemeMode::Dark => "graphite",
                        ThemeMode::Light => "pled-light",
                    };
                    self.app.update(cx, |app, cx| {
                        app.update_setting(
                            "gui.theme",
                            pled_harness_config::toml::Value::String(next_name.to_owned()),
                            cx,
                        );
                    });
                }
                "stop" => self.app.update(cx, |app, cx| app.interrupt(cx)),
                _ => {}
            }
            return;
        }
        if id.starts_with('/') {
            self.app.update(cx, |app, cx| {
                app.submit_prompt(id.to_owned(), Vec::new(), false, cx);
            });
            return;
        }
        if let Some(route_raw) = id.strip_prefix("model:")
            && let Some((provider, model)) = route_raw.split_once('/')
        {
            let route = ModelRoute::new(provider, model);
            self.app.update(cx, |app, cx| {
                app.apply_model_selection(route, None, ModelUseFor::Session, cx);
            });
            return;
        }
        if let Some(sess_id) = id.strip_prefix("session:") {
            if self.active_view != ActiveView::Chat {
                self.close_full_view(window, cx);
            }
            self.app.update(cx, |app, cx| {
                app.switch_session(SessionId::new(sess_id), cx)
            });
            return;
        }
        if let Some(tab_label) = id.strip_prefix("settings_tab:") {
            let tab = SettingsTab::ALL
                .into_iter()
                .find(|t| t.label() == tab_label)
                .unwrap_or(SettingsTab::Appearance);
            self.open_settings(tab, window, cx);
            return;
        }
        if let Some(file_path) = id.strip_prefix("file:") {
            self.composer.update(cx, |c, cx| {
                c.insert_text(&format!("@{file_path}"), cx);
            });
            self.focus_composer(window, cx);
        }
    }

    fn handle_selection_action(
        &mut self,
        action: SelectionAction,
        selection: &SelectionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SelectionAction::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(selection.text.clone()));
            }
            SelectionAction::CopyMarkdown => {
                let md = if selection.markdown.is_empty() {
                    selection.text.clone()
                } else {
                    selection.markdown.clone()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(md));
            }
            SelectionAction::Quote => {
                let quoted = selection.format_quote();
                self.composer.update(cx, |c, cx| c.insert_text(&quoted, cx));
                self.focus_composer(window, cx);
            }
            SelectionAction::Ask => {
                let seed = selection.format_ask_prompt();
                self.composer.update(cx, |c, cx| c.set_text(seed, cx));
                self.focus_composer(window, cx);
            }
            SelectionAction::Explain => {
                let prompt = selection.format_explain_prompt();
                self.app.update(cx, |app, cx| {
                    app.submit_prompt(prompt, Vec::new(), false, cx)
                });
            }
            SelectionAction::SearchProject => {
                let query = selection.search_query();
                self.open_palette(&query, window, cx);
            }
        }
    }

    pub(super) fn on_modifiers_changed(
        &mut self,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !ev.modifiers.alt && self.voice_key_down_at.is_some() {
            self.release_voice_hotkey(cx);
        }
        let (enabled, threshold_ms) = {
            let keys = &self.app.read(cx).core.config.keys;
            (
                keys.double_shift_enabled(),
                keys.double_shift_threshold_ms(),
            )
        };
        if !enabled {
            return;
        }
        if self
            .double_shift
            .on_modifiers_changed(ev.modifiers, Instant::now(), threshold_ms)
        {
            let blocked_by_modal = self.first_run.is_some()
                || self.report_dialog.is_some()
                || self.setup_dialog.is_some()
                || self.eviction_dialog.is_some()
                || self.cli_dialog.is_some()
                || self.session_menu.is_some()
                || self.message_jump.is_some()
                || self.transcript.read(cx).is_lightbox_open()
                || self.composer.read(cx).is_lightbox_open();
            if blocked_by_modal {
                return;
            }
            if self.overlay.is_none() {
                self.open_palette("", window, cx);
            } else if matches!(self.overlay, Some(ActiveOverlay::Palette(_))) {
                self.close_overlay(window, cx);
            }
        }
    }
}
