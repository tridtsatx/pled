//! The root view: the link to the computer, which screen shows, and the messages coming in from
//! the net thread.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::AppLifecyclePhase;
use gpui::{
    App, BackGestureEvent, BackGesturePhase, Context, FocusHandle, MouseButton, Rgba, SharedString,
    Task, Window, WindowOptions, div, prelude::*, px,
};
use pled_harness_client::{Client, ClientEvent};
use pled_harness_types::Attach;

use crate::conn::Conn;
use crate::net::{Messages, Net, NetMsg};
use crate::phone::Phone;
use crate::ui::chat_view::ChatView;
use crate::ui::pair::PairForm;
use crate::ui::sessions::SessionsView;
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
    pub(crate) client: Option<Arc<Client>>,
    pub(crate) conn: Conn,
    pub(crate) screen: Screen,
    pub(crate) pair: PairForm,
    pub(crate) sessions: SessionsView,
    pub(crate) chat: ChatView,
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
        let chat = ChatView::new(cx);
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
        let mut root = Self {
            net,
            state_dir,
            focus: cx.focus_handle(),
            background: false,
            suspended: false,
            snapshot_pending: false,
            snapshot_again: false,
            _lifecycle: lifecycle,
            client: None,
            conn: Conn::Connecting,
            screen: Screen::Pair,
            pair,
            sessions: SessionsView::default(),
            chat,
            attach_token: 0,
            _pump: pump,
        };
        // Opening and migrating the identity belongs on the net thread, not the UI.
        match pled_harness_remote_client::identity_path(&root.state_dir).try_exists() {
            Ok(true) => {
                root.screen = Screen::Sessions;
                root.sessions.loading = true;
                root.reconnect(cx);
            }
            Ok(false) => {}
            Err(error) => {
                root.pair.error = Some(pled_harness_i18n::t!(
                    "shell-remote-pairing-unusable",
                    error = error.to_string()
                ))
            }
        }
        root
    }

    fn lifecycle(&mut self, phase: AppLifecyclePhase, cx: &mut Context<Self>) {
        match phase {
            AppLifecyclePhase::Background => {
                self.background = true;
                self.suspend_if_idle();
            }
            AppLifecyclePhase::Active => {
                self.background = false;
                if self.suspended {
                    self.suspended = false;
                    self.reconnect(cx);
                }
            }
            AppLifecyclePhase::Disconnected => self.suspend(),
            AppLifecyclePhase::Foreground | AppLifecyclePhase::Inactive => {}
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

    /// Dials the relay with the saved identity.
    pub(crate) fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.conn = Conn::Connecting;
        self.net.connect(self.state_dir.clone());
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
                    self.linked(client);
                }
                Err(error) => {
                    self.pair.busy = false;
                    // Pairing saves the identity before the first hello, so a computer that then
                    // fails the hello (another protocol) is paired all the same: its list, with
                    // Retry and Unpair, is the place for it, not a pairing form for a spent code.
                    let saved = pled_harness_remote_client::identity_path(&self.state_dir).exists();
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
                // The session cannot go on without a link: the list has the Retry.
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
                    }
                    Err(error) => self.sessions.error = Some(error),
                }
            }
            NetMsg::Attached { token, result } if token == self.attach_token => match result {
                Ok(snapshot) => {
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
                    // What the user typed goes back, so it is not lost.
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
                if self.chat.session == context.session && self.chat.refresh(snapshot) {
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
        // Only a screen with something to go back to claims the back gesture; on the others
        // the system's default (leave the app) applies.
        let claims_back =
            screen == Screen::Chat || (screen == Screen::Sessions && self.sessions.confirm_unpair);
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
                    if this.screen == Screen::Chat {
                        this.close_session(cx);
                    } else {
                        this.sessions.confirm_unpair = false;
                        cx.notify();
                    }
                }))
            })
            .child(match screen {
                Screen::Pair => self.render_pair(window, cx).into_any_element(),
                Screen::Sessions => self.render_sessions(window, cx).into_any_element(),
                Screen::Chat => self.render_chat(window, cx).into_any_element(),
            })
    }
}

/// Runs the app's window on `application` until it closes. `state_dir` is where the pairing
/// identity lives (the app's private files directory).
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
        // Opening a window is asynchronous: the task resolves once the platform has created it.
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
