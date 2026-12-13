//! The list of recent sessions, with New session and Unpair.

use gpui::{Context, SharedString, Window, div, prelude::*, px};
use pled_harness_types::{Attach, SessionId, SessionMeta, time::now_ms};

use crate::app::{Root, Screen};
use crate::format::{new_session_cwd, relative_time, short_path};

use super::theme;
use super::widgets::{Tone, button, card, dot};

#[derive(Default)]
pub struct SessionsView {
    pub items: Vec<SessionMeta>,
    pub loading: bool,
    pub error: Option<String>,
    /// "Unpair" was tapped and waits for its confirmation.
    pub confirm_unpair: bool,
}

impl Root {
    pub(crate) fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cwd) = new_session_cwd(&self.sessions.items) else {
            return;
        };
        let attach = Attach::New {
            cwd,
            model: None,
            effort: None,
            mode: None,
        };
        self.open_session(attach, "New session".to_string(), None, window, cx);
    }

    fn open_listed(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = self.sessions.items.get(ix) else {
            return;
        };
        let attach = Attach::Resume {
            session: meta.id.clone(),
        };
        let (title, id) = (meta.title(), meta.id.clone());
        self.open_session(attach, title, Some(id), window, cx);
    }

    /// Opens a session; the screen shows at once and fills when the daemon answers.
    fn open_session(
        &mut self,
        attach: Attach,
        title: String,
        session: Option<SessionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            self.sessions.error = Some("Not connected to your computer: tap Retry.".to_string());
            cx.notify();
            return;
        };
        self.attach_token += 1;
        let token = self.attach_token;
        self.chat.begin(title, token, session);
        self.chat
            .composer
            .update(cx, |composer, cx| composer.set_text("", window, cx));
        self.screen = Screen::Chat;
        self.net.phone.monitor(true);
        self.net.attach(client, token, attach);
        cx.notify();
    }

    /// Back to the session list.
    pub(crate) fn close_session(&mut self, cx: &mut Context<Self>) {
        self.net.phone.monitor(false);
        self.screen = Screen::Sessions;
        self.attach_token += 1;
        self.chat.close();
        if let Some(client) = self.client.clone() {
            self.net.detach(client.clone());
            self.net.list_sessions(client);
            self.sessions.loading = true;
        }
        cx.notify();
    }

    /// Delete the ciphertext before retiring its key. A failed unlink remains recoverable.
    fn unpair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let identity = pled_harness_remote_client::identity_path(&self.state_dir);
        if let Err(error) = std::fs::remove_file(&identity)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.sessions.error = Some(format!("Could not remove the pairing: {error}"));
            self.sessions.confirm_unpair = false;
            cx.notify();
            return;
        }
        self.disconnect();
        self.chat.close();
        self.sessions = SessionsView::default();
        self.pair.error = self.net.phone.clear_key().err();
        self.pair.busy = false;
        self.pair
            .code
            .update(cx, |code, cx| code.set_text("", window, cx));
        self.screen = Screen::Pair;
        cx.notify();
    }

    pub(crate) fn render_sessions(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (status, tone) = self.conn_label();
        let now = now_ms();
        let cwd = new_session_cwd(&self.sessions.items);
        let can_start = cwd.is_some() && self.client.is_some();
        let new_hint: SharedString = match &cwd {
            Some(cwd) => format!(
                "starts in {} (the folder of your latest session)",
                short_path(cwd)
            )
            .into(),
            None => "a new session needs a folder: open one on your computer first".into(),
        };

        let rows = self.sessions.items.iter().enumerate().map(|(ix, meta)| {
            let place = match &meta.git_branch {
                Some(branch) => format!("{} · {branch}", short_path(&meta.cwd)),
                None => short_path(&meta.cwd),
            };
            let detail = format!(
                "{} · {}",
                meta.model,
                relative_time(now, meta.updated_at_ms)
            );
            card()
                .id(("session", ix))
                .active(|style| style.bg(theme::raised()))
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_click(cx.listener(move |this, _, window, cx| this.open_listed(ix, window, cx)))
                .child(
                    div()
                        .line_clamp(2)
                        .text_color(theme::strong())
                        .child(meta.title()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::dim())
                        .child(place),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(theme::faint())
                        .child(detail),
                )
        });

        // A failed link has its error and Retry above; an empty list says nothing more.
        let empty = if self.sessions.items.is_empty() && self.conn.failure().is_none() {
            let text = if self.sessions.loading || self.conn.is_pending() {
                "Loading…"
            } else {
                "No sessions yet."
            };
            Some(div().py(px(24.)).text_color(theme::dim()).child(text))
        } else {
            None
        };

        // A dial may still be atomically migrating the identity on the net thread.
        let can_unpair = !matches!(self.conn, crate::conn::Conn::Connecting);
        let confirm = (can_unpair && self.sessions.confirm_unpair).then(|| {
            card()
                .border_color(theme::red())
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_color(theme::strong()).child(
                    "Forget this computer? You will need a new pairing code. It keeps \
                             listing this phone until you remove it in its Settings › Remote.",
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .child(
                            button("unpair-cancel", "Cancel", Tone::Secondary, true)
                                .flex_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sessions.confirm_unpair = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("unpair-yes", "Unpair", Tone::Danger, true)
                                .flex_1()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.unpair(window, cx);
                                })),
                        ),
                )
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(theme::GUTTER))
                    .pt(px(16.))
                    .pb(px(8.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .text_color(theme::strong())
                            .child("Sessions"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(dot(tone))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(theme::dim())
                                    .child(status),
                            ),
                    ),
            )
            .children(self.conn.failure().map(|error| {
                div()
                    .flex_none()
                    .px(px(theme::GUTTER))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(theme::red())
                            .child(error.to_owned()),
                    )
                    .child(div().text_size(px(12.)).text_color(theme::faint()).child(
                        "If your computer no longer lists this phone (it was removed in \
                                 Settings › Remote), unpair below and pair again.",
                    ))
                    .child(
                        button("retry", "Retry", Tone::Secondary, true)
                            .self_start()
                            .on_click(cx.listener(|this, _, _, cx| this.reconnect(cx))),
                    )
            }))
            .child(
                div()
                    .flex_none()
                    .px(px(theme::GUTTER))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        button("new-session", "New session", Tone::Primary, can_start)
                            .h(px(48.))
                            .when(can_start, |new| {
                                new.on_click(cx.listener(|this, _, window, cx| {
                                    this.new_session(window, cx);
                                }))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::faint())
                            .child(new_hint),
                    ),
            )
            .child(
                div()
                    .id("sessions-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(theme::GUTTER))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.sessions.error.clone().map(|error| {
                        div()
                            .text_size(px(14.))
                            .text_color(theme::red())
                            .child(error)
                    }))
                    .children(empty)
                    .children(rows),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(theme::GUTTER))
                    .py(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(confirm)
                    .when(can_unpair && !self.sessions.confirm_unpair, |footer| {
                        footer.child(
                            button("unpair", "Unpair this device", Tone::Quiet, true)
                                .self_start()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sessions.confirm_unpair = true;
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }
}
