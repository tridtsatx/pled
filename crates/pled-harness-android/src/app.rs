//! The root view: multi-host routing, single active daemon link, deep-link confirmation gating,
//! screen switching, and messages coming in from the net thread.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::AppLifecyclePhase;
use gpui::{
    App, BackGestureEvent, BackGesturePhase, Context, FocusHandle, MouseButton, Rgba, SharedString,
    Task, Window, WindowOptions, div, prelude::*, px,
};
use pled_harness_client::{Client, ClientEvent};
use pled_harness_remote_client::hosts::DEFAULT_NAME;
use pled_harness_types::{Attach, Event, LoginStage};

use crate::conn::Conn;
use crate::hosts::{
    HostEntry, LOCAL_SHIZUKU_ID, LOCAL_TERMUX_ID, build_host_list, host_dir, host_identity_path,
    migrate_legacy_identity, next_remote_host_id, parse_pending_deep_link,
};
use crate::net::{Messages, Net, NetMsg};
use crate::phone::{BackendProbe, Phone};
use crate::ui::chat_view::ChatView;
use crate::ui::pair::PairForm;
use crate::ui::sessions::SessionsView;
use crate::ui::settings::SettingsView;
use crate::ui::text_field::{self, FieldEvent};
use crate::ui::theme;

/// How many messages from the net thread one frame folds in before it paints.
const BATCH: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Pair,
    Sessions,
    Chat,
}

pub struct Root {
    pub(crate) net: Net,
    pub(crate) state_dir: PathBuf,
    pub(crate) focus: FocusHandle,
    background: bool,
    suspended: bool,
    snapshot_pending: bool,
    snapshot_again: bool,
    _lifecycle: gpui::Subscription,
    pub(crate) probe: BackendProbe,
    pub(crate) hosts: Vec<HostEntry>,
    pub(crate) active_host_id: String,
    pub(crate) client: Option<Arc<Client>>,
    pub(crate) conn: Conn,
    pub(crate) screen: Screen,
    pub(crate) pair: PairForm,
    pub(crate) sessions: SessionsView,
    pub(crate) chat: ChatView,
    pub(crate) settings: SettingsView,
    /// Which open-session request the chat screen waits for.
    pub(crate) attach_token: u64,
    _pump: Task<()>,
}

impl Root {
    fn new(
        state_dir: PathBuf,
        net: Net,
        mut messages: Messages,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pair = PairForm::new(net.phone.scan_label(), cx);
        let sessions = SessionsView::new(cx);
        let chat = ChatView::new(cx);
        let settings = SettingsView::new(cx);
        cx.subscribe(&pair.code, |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.pair_now(cx);
            }
        })
        .detach();
        cx.subscribe(&pair.name, |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.pair_now(cx);
            }
        })
        .detach();
        cx.subscribe(&sessions.search_input, |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.run_session_search(cx);
            } else if this.sessions.search_input.read(cx).text().trim().is_empty() {
                this.sessions.search_hits = None;
                cx.notify();
            }
        })
        .detach();

        // The one task that hears the net thread: it sleeps until a message comes.
        let pump = cx.spawn_in(window, async move |this, cx| {
            let mut batch = Vec::with_capacity(16);
            while let Some(first) = messages.recv().await {
                batch.push(first);
                while batch.len() < BATCH
                    && let Ok(next) = messages.try_recv()
                {
                    batch.push(next);
                }
                let folded = this.update_in(cx, |root, window, cx| {
                    for (link, message) in batch.drain(..) {
                        if link == root.net.link {
                            root.on_net(message, window, cx);
                        }
                    }
                });
                if folded.is_err() {
                    break;
                }
            }
        });

        let weak = cx.weak_entity();
        let lifecycle = cx.on_app_lifecycle(move |phase, cx| {
            if let Some(root) = weak.upgrade() {
                root.update(cx, |root, cx| root.lifecycle(phase, cx));
            }
        });

        let migration_error = migrate_legacy_identity(&state_dir).err();
        let probe = net.phone.probe_backends();
        let hosts = build_host_list(&state_dir, &probe);
        let initial_host = hosts
            .iter()
            .find(|h| h.paired)
            .or_else(|| hosts.first())
            .map(|h| h.id.clone())
            .unwrap_or_else(|| DEFAULT_NAME.to_owned());

        let mut root = Self {
            net,
            state_dir,
            focus: cx.focus_handle(),
            background: false,
            suspended: false,
            snapshot_pending: false,
            snapshot_again: false,
            _lifecycle: lifecycle,
            probe,
            hosts,
            active_host_id: initial_host,
            client: None,
            conn: Conn::Failed(String::new()),
            screen: Screen::Pair,
            pair,
            sessions,
            chat,
            settings,
            attach_token: 0,
            _pump: pump,
        };
        if let Some(error) = migration_error {
            root.pair.error = Some(pled_harness_i18n::t!(
                "shell-remote-pairing-unusable",
                error = error.to_string()
            ));
        }

        // Check for an active host before consuming any deep link.
        if host_identity_path(&root.state_dir, &root.active_host_id).is_file() {
            root.screen = Screen::Sessions;
            root.sessions.loading = true;
            root.reconnect(cx);
        } else if root.active_host_id == LOCAL_TERMUX_ID || root.active_host_id == LOCAL_SHIZUKU_ID
        {
            root.screen = Screen::Sessions;
            root.conn = Conn::Failed("Not paired yet.".to_string());
        } else {
            root.screen = Screen::Pair;
        }
        root.poll_deep_link(cx);
        root
    }

    pub(crate) fn active_host(&self) -> Option<&HostEntry> {
        self.hosts.iter().find(|h| h.id == self.active_host_id)
    }

    pub(crate) fn refresh_hosts(&mut self) {
        self.probe = self.net.phone.probe_backends();
        self.hosts = build_host_list(&self.state_dir, &self.probe);
    }

    pub(crate) fn open_connect_pc(&mut self, cx: &mut Context<Self>) {
        self.pair.target_host_id = Some(next_remote_host_id(&self.state_dir));
        self.pair.error = None;
        self.pair.busy = false;
        self.screen = Screen::Pair;
        cx.notify();
    }

    /// Switches the active host, enforcing a single active connection by disconnecting first.
    pub(crate) fn switch_host(&mut self, host_id: String, cx: &mut Context<Self>) {
        if host_id == self.active_host_id
            && self.screen == Screen::Sessions
            && self.client.is_some()
        {
            return;
        }
        self.disconnect();
        self.chat.close();
        self.settings.clear_host_data();
        self.sessions.reset_for_host();
        self.active_host_id = host_id;
        self.screen = Screen::Sessions;
        self.refresh_hosts();

        if host_identity_path(&self.state_dir, &self.active_host_id).is_file() {
            self.sessions.loading = true;
            self.reconnect(cx);
        } else if self.active_host_id == LOCAL_TERMUX_ID || self.active_host_id == LOCAL_SHIZUKU_ID
        {
            self.conn = Conn::Failed("Not paired yet.".to_string());
        } else {
            self.pair.target_host_id = Some(self.active_host_id.clone());
            self.screen = Screen::Pair;
        }
        cx.notify();
    }

    /// Checks for a `pled://pair/...` URI captured in `onCreate` / `onNewIntent`.
    /// Confirmation-gated: stores the link and opens `Screen::Pair`, NEVER auto-pairs.
    pub(crate) fn poll_deep_link(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(raw) = self.net.phone.pending_deep_link() else {
            return false;
        };
        let Some(code) = parse_pending_deep_link(&raw) else {
            self.pair.error = Some("Ignoring invalid pairing link.".to_string());
            cx.notify();
            return false;
        };
        self.pair.pending_link = Some(code);
        self.pair.error = None;
        self.pair.busy = false;
        if self.pair.target_host_id.is_none() {
            self.pair.target_host_id = Some(next_remote_host_id(&self.state_dir));
        }
        self.screen = Screen::Pair;
        cx.notify();
        true
    }

    fn lifecycle(&mut self, phase: AppLifecyclePhase, cx: &mut Context<Self>) {
        match phase {
            AppLifecyclePhase::Background => {
                self.background = true;
                self.suspend_if_idle();
            }
            AppLifecyclePhase::Active | AppLifecyclePhase::Foreground => {
                self.background = false;
                self.refresh_hosts();
                if self.poll_deep_link(cx) {
                    return;
                }
                if self.suspended {
                    self.suspended = false;
                    if host_identity_path(&self.state_dir, &self.active_host_id).is_file() {
                        self.reconnect(cx);
                    }
                }
            }
            AppLifecyclePhase::Disconnected => self.suspend(),
            AppLifecyclePhase::Inactive => {}
        }
    }

    fn suspend_if_idle(&mut self) {
        // Finish a submitted action (including restoring refused text) before giving up
        // the connection. In the background only an actively monitored chat keeps it.
        if self.screen != Screen::Pair
            && self.net.submissions == 0
            && self.conn.failure().is_none()
            && (self.screen != Screen::Chat || !self.net.phone.monitoring())
        {
            self.suspend();
        }
    }

    fn suspend(&mut self) {
        self.disconnect();
        self.suspended = true;
    }

    pub(crate) fn disconnect(&mut self) {
        self.net.disconnect();
        self.client = None;
        self.snapshot_pending = false;
        self.snapshot_again = false;
    }

    /// Dials the active host with its saved identity under `<state_dir>/remotes/<id>/`.
    pub(crate) fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.conn = Conn::Connecting;
        let dir = host_dir(&self.state_dir, &self.active_host_id);
        self.net.connect(dir);
        cx.notify();
    }

    pub(crate) fn conn_label(&self) -> (SharedString, Rgba) {
        match &self.conn {
            Conn::Connecting => ("connecting…".into(), theme::yellow()),
            Conn::Connected => ("connected".into(), theme::green()),
            Conn::Reconnecting { attempt, .. } => {
                (format!("reconnecting… ({attempt})").into(), theme::yellow())
            }
            Conn::Offline { .. } => ("offline".into(), theme::red()),
            Conn::Failed(_) => ("not connected".into(), theme::red()),
        }
    }

    fn on_net(&mut self, message: NetMsg, window: &mut Window, cx: &mut Context<Self>) {
        let submitted = matches!(
            &message,
            NetMsg::Sent { .. }
                | NetMsg::QuestionAnswered { .. }
                | NetMsg::PermissionAnswered { .. }
                | NetMsg::Interrupted(_)
        );
        match message {
            NetMsg::Linked(result) => match result {
                Ok(client) => {
                    self.pair
                        .code
                        .update(cx, |code, cx| code.set_text("", window, cx));
                    self.refresh_hosts();
                    self.linked(client);
                }
                Err(error) => {
                    self.pair.busy = false;
                    // Pairing saves the identity before the first hello, so a host that then
                    // fails the hello (another protocol) is paired all the same.
                    let saved = host_identity_path(&self.state_dir, &self.active_host_id).exists();
                    if self.screen == Screen::Pair && !saved {
                        self.pair.error = Some(error);
                    } else {
                        self.chat.close();
                        self.screen = Screen::Sessions;
                        self.conn = Conn::Failed(error);
                        self.sessions.loading = false;
                    }
                }
            },
            NetMsg::Client(event) => self.on_client(event),
            NetMsg::CatchUp(context) => {
                if self.chat.session == context.session {
                    self.resync();
                }
            }
            NetMsg::LinkEnded => {
                self.disconnect();
                self.conn.ended();
                self.sessions.loading = false;
                if self.screen == Screen::Chat {
                    self.screen = Screen::Sessions;
                    self.chat.close();
                }
            }
            NetMsg::Sessions(result) => {
                self.sessions.loading = false;
                match result {
                    Ok(items) => {
                        self.sessions.items = items;
                        self.sessions.error = None;
                        self.sync_default_cwd(window, cx);
                    }
                    Err(error) => self.sessions.error = Some(error),
                }
            }
            NetMsg::SessionSearch { query: _, result } => {
                self.sessions.searching = false;
                match result {
                    Ok(hits) => {
                        self.sessions.search_hits = Some(hits);
                        self.sessions.error = None;
                    }
                    Err(error) => self.sessions.error = Some(error),
                }
            }
            NetMsg::SessionCloned(result)
            | NetMsg::SessionRenamed(result)
            | NetMsg::SessionArchived(result) => match result {
                Ok(_) => {
                    if let Some(client) = self.client.clone() {
                        self.net.list_sessions(client);
                    }
                }
                Err(error) => self.sessions.error = Some(error),
            },
            NetMsg::Attached { token, result } if token == self.attach_token => match result {
                Ok(snapshot) => {
                    self.settings.current_mode = snapshot.meta.mode;
                    self.settings.current_model = Some(snapshot.meta.model.clone());
                    self.settings.current_effort = snapshot.meta.effort;
                    if self.chat.loaded(snapshot) {
                        self.resync();
                    }
                }
                Err(error) => {
                    self.net.phone.monitor(false);
                    self.screen = Screen::Sessions;
                    self.chat.close();
                    self.sessions.error = Some(format!("Could not open the session: {error}"));
                }
            },
            NetMsg::Attached { .. } => {}
            NetMsg::Snapshot(result) => {
                self.snapshot_pending = false;
                match result {
                    Ok(snapshot) => self.snapshot_again |= self.chat.refresh(snapshot),
                    Err(error) => self.chat.banner = Some(error),
                }
                if std::mem::take(&mut self.snapshot_again) {
                    self.resync();
                }
            }
            NetMsg::History { session, result } => {
                if session == self.chat.session
                    && let Some(model) = &mut self.chat.model
                {
                    match result {
                        Ok((items, has_more)) => {
                            model.prepend_history(items, has_more);
                        }
                        Err(error) => {
                            model.set_loading_history(false);
                            self.chat.banner =
                                Some(format!("Could not load older messages: {error}"));
                        }
                    }
                }
            }
            NetMsg::Sent { text, result } => {
                if let Err(error) = result {
                    self.chat.banner = Some(format!("Not sent: {error}"));
                    let composer = self.chat.composer.clone();
                    if composer.read(cx).text().is_empty() {
                        composer.update(cx, |composer, cx| composer.set_text(&text, window, cx));
                    }
                }
            }
            NetMsg::PermissionAnswered { permission, result } => {
                if let Err(error) = result {
                    if let Some(model) = &mut self.chat.model {
                        model.set_answering(&permission, false);
                    }
                    self.chat.banner = Some(format!("The answer was not delivered: {error}"));
                }
            }
            NetMsg::QuestionAnswered {
                question,
                typed,
                result,
            } => {
                if let Err(error) = result {
                    if let Some(model) = &mut self.chat.model {
                        model.set_question_answering(&question, false);
                    }
                    self.chat.banner = Some(format!("The answer was not delivered: {error}"));
                    if let Some(text) = typed {
                        let composer = self.chat.composer.clone();
                        if composer.read(cx).text().is_empty() {
                            composer
                                .update(cx, |composer, cx| composer.set_text(&text, window, cx));
                            self.chat.typing = Some(question);
                        }
                    }
                }
            }
            NetMsg::AuthList(result) | NetMsg::ApiKeySaved(result) => {
                self.settings.loading = false;
                match result {
                    Ok(providers) => {
                        self.settings.auth_providers = providers;
                        self.settings.error = None;
                        self.settings.notice = None;
                    }
                    Err(error) => self.settings.error = Some(error),
                }
            }
            NetMsg::LoginStarted { provider, result } => {
                if let Err(error) = result {
                    self.settings.active_login_provider = None;
                    self.settings.error = Some(format!("Login failed for {provider}: {error}"));
                }
            }
            NetMsg::LoginCancelled { provider, result } => {
                self.settings.login_stages.remove(&provider);
                if let Err(error) = result {
                    self.settings.error = Some(error);
                }
            }
            NetMsg::ModelsList(result) => {
                self.settings.loading = false;
                match result {
                    Ok(models) => {
                        self.settings.models = models;
                        self.settings.error = None;
                    }
                    Err(error) => self.settings.error = Some(error),
                }
            }
            NetMsg::ModelSet(result) | NetMsg::EffortSet(result) | NetMsg::ModeSet(result) => {
                if let Err(error) = result {
                    self.settings.error = Some(error);
                } else {
                    self.settings.error = None;
                }
            }
            NetMsg::Interrupted(result) | NetMsg::Detached(result) => {
                if let Err(error) = result {
                    self.chat.banner = Some(error);
                }
            }
        }
        if submitted {
            self.net.submissions -= 1;
            if self.background {
                self.suspend_if_idle();
            }
        }
        self.chat.sync();
        cx.notify();
    }

    /// The client is up (paired or resumed).
    fn linked(&mut self, client: Arc<Client>) {
        self.pair.busy = false;
        self.pair.error = None;
        self.conn = Conn::Connected;
        self.client = Some(client.clone());
        if let Some(session) = self.chat.session.clone() {
            self.attach_token += 1;
            self.chat.model = None;
            self.net.phone.monitor(true);
            self.net
                .attach(client, self.attach_token, Attach::Resume { session });
        } else {
            self.screen = Screen::Sessions;
            self.sessions.loading = true;
            if self.background {
                self.suspend();
            } else {
                self.net.list_sessions(client);
            }
        }
    }

    fn on_client(&mut self, event: ClientEvent) {
        self.conn.on_client(&event);
        match event {
            ClientEvent::Connected { .. } => {
                if let (Screen::Sessions, Some(client)) = (self.screen, self.client.clone()) {
                    self.net.list_sessions(client);
                }
            }
            ClientEvent::Disconnected { .. } | ClientEvent::Reconnecting { .. } => {}
            ClientEvent::AttachFailed { reason, .. } => {
                self.chat.banner = Some(format!("The session did not come back: {reason}"));
            }
            ClientEvent::Snapshot { context, snapshot } => {
                if self.chat.session == context.session && self.chat.refresh(*snapshot) {
                    self.resync();
                }
            }
            ClientEvent::ResyncNeeded { context } => {
                if self.chat.session == context.session {
                    self.resync();
                }
            }
            ClientEvent::Event {
                context,
                seq,
                event,
            } => {
                match &event {
                    Event::ModelsUpdated { models } => {
                        self.settings.models = models.clone();
                    }
                    Event::LoginProgress { provider, stage } => {
                        if let LoginStage::OpenUrl { url, opened } = stage {
                            if !opened {
                                self.net.phone.open_browser(url);
                            }
                            self.settings.last_login_url = Some((provider.clone(), url.clone()));
                        }
                        if matches!(stage, LoginStage::Done { .. } | LoginStage::Failed { .. }) {
                            self.settings.active_login_provider = None;
                        }
                        self.settings
                            .login_stages
                            .insert(provider.clone(), stage.clone());
                    }
                    Event::AuthUpdated(info) => {
                        self.settings.upsert_auth(info.clone());
                    }
                    Event::SessionUpdated(meta) if self.chat.session.as_ref() == Some(&meta.id) => {
                        self.settings.current_mode = meta.mode;
                        self.settings.current_model = Some(meta.model.clone());
                        self.settings.current_effort = meta.effort;
                    }
                    _ => {}
                }
                if self.screen == Screen::Chat {
                    self.chat.event(context.session, seq, event);
                }
            }
        }
    }

    fn resync(&mut self) {
        if self.snapshot_pending {
            self.snapshot_again = true;
        } else if let Some(client) = self.client.clone() {
            self.snapshot_pending = true;
            self.net.snapshot(client);
        }
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pad = window.insets().effective();
        let screen = self.screen;
        let claims_back = self.settings.open
            || screen == Screen::Chat
            || (screen == Screen::Sessions && self.sessions.confirm_unpair);
        div()
            .id("root")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .pt(pad.top)
            .pb(pad.bottom)
            .pl(pad.left)
            .pr(pad.right)
            .bg(theme::bg())
            .text_color(theme::fg())
            .text_size(px(theme::BODY_SIZE))
            // A tap on the background closes the keyboard.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .when(claims_back, |root| {
                root.on_back_gesture(cx.listener(move |this, event: &BackGestureEvent, _, cx| {
                    if event.phase != BackGesturePhase::Committed {
                        return;
                    }
                    if this.settings.open {
                        this.close_settings(cx);
                    } else if this.screen == Screen::Chat {
                        this.close_session(cx);
                    } else {
                        this.sessions.confirm_unpair = false;
                        cx.notify();
                    }
                }))
            })
            .child(if self.settings.open {
                self.render_settings_sheet(window, cx).into_any_element()
            } else {
                match screen {
                    Screen::Pair => self.render_pair(window, cx).into_any_element(),
                    Screen::Sessions => self.render_sessions(window, cx).into_any_element(),
                    Screen::Chat => self.render_chat(window, cx).into_any_element(),
                }
            })
    }
}

/// Runs the app's window on `application` until it closes. `state_dir` is where the pairing
/// identities live (`internal_data_path()/remotes/<id>/remote-device.json`).
pub fn run(application: gpui::Application, state_dir: PathBuf, phone: Arc<dyn Phone>) {
    application.run(move |cx: &mut App| {
        text_field::bind_keys(cx);
        let (net, messages) = match Net::start(phone) {
            Ok(started) => started,
            Err(error) => {
                log::error!("could not start the net thread: {error}");
                cx.quit();
                return;
            }
        };
        let opening = cx.open_window(WindowOptions::default(), move |window, cx| {
            cx.new(|cx| Root::new(state_dir, net, messages, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                log::error!("failed to open the window: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
