//! The list of recent sessions, host switcher, Termux/Shizuku cards, cwd picker, search,
//! clone/rename/archive actions, and safe multi-host Unpair.

use std::path::PathBuf;

use gpui::{
    Autocapitalize, ClipboardItem, Context, Entity, SharedString, Window, div, prelude::*, px,
};
use pled_harness_types::{
    Attach, SESSION_SEARCH_MIN_CHARS, SessionId, SessionMeta, SessionSearchHit, time::now_ms,
};

use crate::app::{Root, Screen};
use crate::format::{relative_time, short_path};
use crate::hosts::{
    BadgeTone, DEFAULT_TERMUX_PORT, HostKind, LOCAL_SHIZUKU_ID, LOCAL_TERMUX_ID,
    TERMUX_FALLBACK_COMMAND, TERMUX_PHANTOM_PROCESS_HINT, default_cwd, filter_sessions,
    remove_host_identity, safety_badge,
};
use crate::pairing;

use super::text_field::{FieldConfig, TextField, field};
use super::theme;
use super::widgets::{Tone, button, card, dot, label};

pub struct SessionsView {
    pub items: Vec<SessionMeta>,
    pub search_hits: Option<Vec<SessionSearchHit>>,
    pub searching: bool,
    pub search_input: Entity<TextField>,
    pub cwd_input: Entity<TextField>,
    pub cwd_initialized_for_host: Option<String>,
    pub renaming: Option<SessionId>,
    pub rename_input: Entity<TextField>,
    pub loading: bool,
    pub error: Option<String>,
    pub backend_busy: bool,
    pub backend_error: Option<String>,
    /// "Unpair" was tapped and waits for its confirmation.
    pub confirm_unpair: bool,
}

impl SessionsView {
    pub fn new(cx: &mut Context<Root>) -> Self {
        let search_input = field(
            FieldConfig {
                placeholder: "Search sessions…",
                wrap: false,
                max_lines: 1,
                newlines: false,
                autocorrect: false,
                capitalize: Autocapitalize::None,
            },
            cx,
        );
        let cwd_input = field(
            FieldConfig {
                placeholder: "Working folder (cwd)",
                wrap: false,
                max_lines: 1,
                newlines: false,
                autocorrect: false,
                capitalize: Autocapitalize::None,
            },
            cx,
        );
        let rename_input = field(
            FieldConfig {
                placeholder: "Session name",
                wrap: false,
                max_lines: 1,
                newlines: false,
                autocorrect: true,
                capitalize: Autocapitalize::Sentences,
            },
            cx,
        );
        Self {
            items: Vec::new(),
            search_hits: None,
            searching: false,
            search_input,
            cwd_input,
            cwd_initialized_for_host: None,
            renaming: None,
            rename_input,
            loading: false,
            error: None,
            backend_busy: false,
            backend_error: None,
            confirm_unpair: false,
        }
    }

    pub fn reset_for_host(&mut self) {
        self.items.clear();
        self.search_hits = None;
        self.searching = false;
        self.cwd_initialized_for_host = None;
        self.renaming = None;
        self.loading = false;
        self.error = None;
        self.backend_busy = false;
        self.backend_error = None;
        self.confirm_unpair = false;
    }
}

pub(crate) fn badge_color(tone: BadgeTone) -> gpui::Rgba {
    match tone {
        BadgeTone::Local => theme::green(),
        BadgeTone::Warning => theme::yellow(),
        BadgeTone::Danger => theme::red(),
        BadgeTone::Remote => theme::cyan(),
    }
}

impl Root {
    pub(crate) fn sync_default_cwd(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sessions.cwd_initialized_for_host.as_deref() == Some(self.active_host_id.as_str()) {
            return;
        }
        let kind = self
            .active_host()
            .map(|h| h.kind.clone())
            .unwrap_or(HostKind::RemotePc);
        let default = default_cwd(&kind, &self.sessions.items);
        if let Some(path) = default {
            let text = path.to_string_lossy().into_owned();
            self.sessions
                .cwd_input
                .update(cx, |input, cx| input.set_text(&text, window, cx));
            self.sessions.cwd_initialized_for_host = Some(self.active_host_id.clone());
        }
    }

    pub(crate) fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.sessions.cwd_input.read(cx).text().trim().to_string();
        let cwd = if !typed.is_empty() {
            PathBuf::from(typed)
        } else {
            let kind = self
                .active_host()
                .map(|h| h.kind.clone())
                .unwrap_or(HostKind::RemotePc);
            let Some(path) = default_cwd(&kind, &self.sessions.items) else {
                self.sessions.error = Some("Enter a working folder (cwd) first.".to_string());
                cx.notify();
                return;
            };
            path
        };
        let attach = Attach::New {
            cwd,
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        };
        self.open_session(attach, "New session".to_string(), None, window, cx);
    }

    fn open_meta(&mut self, meta: &SessionMeta, window: &mut Window, cx: &mut Context<Self>) {
        let attach = Attach::Resume {
            session: meta.id.clone(),
        };
        self.open_session(attach, meta.title(), Some(meta.id.clone()), window, cx);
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
            self.sessions.error = Some("Not connected to this host: tap Retry.".to_string());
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

    pub(crate) fn run_session_search(&mut self, cx: &mut Context<Self>) {
        let query = self
            .sessions
            .search_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if query.is_empty() {
            self.sessions.search_hits = None;
            self.sessions.searching = false;
            cx.notify();
            return;
        }
        if query.chars().count() < SESSION_SEARCH_MIN_CHARS {
            self.sessions.search_hits = None;
            self.sessions.searching = false;
            cx.notify();
            return;
        }
        if let Some(client) = self.client.clone() {
            self.sessions.searching = true;
            self.net.search_sessions(client, query, 25);
        }
        cx.notify();
    }

    fn start_termux(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paired = self.active_host().is_some_and(|h| h.paired);
        self.sessions.backend_busy = true;
        self.sessions.backend_error = None;
        let rx = self
            .net
            .phone
            .launch_termux_daemon(DEFAULT_TERMUX_PORT, !paired);
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.ok();
            let _ = this.update(cx, |root, cx| {
                root.sessions.backend_busy = false;
                let Some(result) = result else {
                    root.sessions.backend_error =
                        Some("Termux RUN_COMMAND did not return a result.".to_string());
                    cx.notify();
                    return;
                };
                if !result.ok {
                    root.sessions.backend_error = result
                        .error
                        .or_else(|| {
                            (!result.stderr.trim().is_empty())
                                .then(|| result.stderr.trim().to_string())
                        })
                        .or_else(|| Some("Could not launch Termux daemon.".to_string()));
                    cx.notify();
                    return;
                }
                if let Some(raw_code) = result.pairing_code {
                    root.pair.target_host_id = Some(LOCAL_TERMUX_ID.to_owned());
                    root.start_pair(pairing::parse(&raw_code, (now_ms() / 1000) as i64), cx);
                } else {
                    root.reconnect(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn start_shizuku(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions.backend_busy = true;
        self.sessions.backend_error = None;
        let rx = self.net.phone.start_shizuku_daemon();
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.ok();
            let _ = this.update(cx, |root, cx| {
                root.sessions.backend_busy = false;
                let Some(result) = result else {
                    root.sessions.backend_error =
                        Some("Shizuku UserService did not respond.".to_string());
                    cx.notify();
                    return;
                };
                if let Some(uid) = result.uid {
                    root.probe.shizuku.uid = Some(uid);
                    root.refresh_hosts();
                }
                if !result.ok {
                    root.sessions.backend_error = result
                        .error
                        .or_else(|| Some("Could not start Shizuku daemon.".to_string()));
                    cx.notify();
                    return;
                }
                if let Some(raw_code) = result.pairing_code {
                    root.pair.target_host_id = Some(LOCAL_SHIZUKU_ID.to_owned());
                    root.start_pair(pairing::parse(&raw_code, (now_ms() / 1000) as i64), cx);
                } else {
                    root.reconnect(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Deletes only the active host's identity. Calls `DeviceVault.clear()` ONLY when zero
    /// paired hosts remain across `<state_dir>/remotes/`.
    fn unpair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let removed_id = self.active_host_id.clone();
        self.disconnect();
        self.chat.close();
        match remove_host_identity(&self.state_dir, &removed_id, self.net.phone.as_ref()) {
            Ok(remaining) => {
                self.sessions.reset_for_host();
                self.settings.clear_host_data();
                self.refresh_hosts();
                self.pair.busy = false;
                self.pair.error = None;
                self.pair
                    .code
                    .update(cx, |code, cx| code.set_text("", window, cx));
                if remaining == 0 && self.hosts.is_empty() {
                    self.screen = Screen::Pair;
                } else if let Some(next_id) = self.hosts.first().map(|h| h.id.clone()) {
                    self.switch_host(next_id, cx);
                } else {
                    self.screen = Screen::Pair;
                }
            }
            Err(error) => {
                self.sessions.error = Some(error);
                self.sessions.confirm_unpair = false;
            }
        }
        cx.notify();
    }

    pub(crate) fn render_sessions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.sessions.cwd_initialized_for_host.as_deref() != Some(self.active_host_id.as_str()) {
            self.sync_default_cwd(window, cx);
        }
        let (status, tone) = self.conn_label();
        let now = now_ms();
        let badge = safety_badge(self.active_host());
        let badge_col = badge_color(badge.tone);
        let active_is_termux = self.active_host_id == LOCAL_TERMUX_ID;
        let active_is_shizuku = self.active_host_id == LOCAL_SHIZUKU_ID;
        let active_paired = self.active_host().is_some_and(|h| h.paired);
        let connected = self.client.is_some();
        let cwd_text = self.sessions.cwd_input.read(cx).text().trim().to_string();
        let can_start = connected && !cwd_text.is_empty();
        let cwd_hint: SharedString = if !cwd_text.is_empty() {
            format!("starts in {}", short_path(&PathBuf::from(&cwd_text))).into()
        } else {
            "enter a folder (cwd) to start a session".into()
        };

        let host_chips = div()
            .id("host-switcher")
            .flex()
            .flex_none()
            .overflow_x_scroll()
            .px(px(theme::GUTTER))
            .pb(px(8.))
            .gap(px(8.))
            .children(self.hosts.iter().enumerate().map(|(ix, host)| {
                let id = host.id.clone();
                let is_active = host.id == self.active_host_id;
                let host_badge = safety_badge(Some(host));
                button(
                    ("host-chip", ix),
                    host_badge.label,
                    if is_active {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    },
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_host(id.clone(), cx);
                }))
            }))
            .child(
                button("connect-pc", "+ Connect PC", Tone::Quiet, true).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.open_connect_pc(cx);
                    },
                )),
            );

        let termux_card = (active_is_termux && (!active_paired || self.conn.failure().is_some()))
            .then(|| {
                let play_store = self.probe.termux.play_store;
                let installed = self.probe.termux.installed;
                let granted = self.probe.termux.run_command_granted;
                let busy = self.sessions.backend_busy;
                let backend_error = self.sessions.backend_error.clone();
                card()
                    .border_color(if play_store {
                        theme::yellow()
                    } else {
                        theme::line()
                    })
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().text_color(theme::strong()).child("Termux setup"))
                    .when(play_store, |c| {
                        c.child(div().text_size(px(13.)).text_color(theme::yellow()).child(
                            "Play Store Termux builds are outdated and may lack RUN_COMMAND \
                                     compatibility. Prefer the F-Droid or GitHub release.",
                        ))
                    })
                    .children(
                        backend_error.map(|err| {
                            div().text_size(px(13.)).text_color(theme::red()).child(err)
                        }),
                    )
                    .child(
                        div()
                            .p(px(10.))
                            .rounded(px(8.))
                            .bg(theme::bg())
                            .border_1()
                            .border_color(theme::line())
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(theme::fg())
                            .child(TERMUX_FALLBACK_COMMAND),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                button("termux-copy", "Copy command", Tone::Secondary, true)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            TERMUX_FALLBACK_COMMAND.to_string(),
                                        ));
                                    })),
                            )
                            .when(installed, |row| {
                                row.child(
                                    button("termux-open", "Open Termux", Tone::Secondary, true)
                                        .on_click(cx.listener(|this, _, _, _| {
                                            this.net.phone.open_termux();
                                        })),
                                )
                            })
                            .when(installed && !granted, |row| {
                                row.child(
                                    button("termux-perm", "Grant RUN_COMMAND", Tone::Primary, true)
                                        .on_click(cx.listener(|this, _, _, _| {
                                            this.net.phone.request_termux_permission();
                                        })),
                                )
                            })
                            .when(installed && granted, |row| {
                                row.child(
                                    button(
                                        "termux-start",
                                        if busy { "Starting…" } else { "Start Termux" },
                                        Tone::Primary,
                                        !busy,
                                    )
                                    .when(!busy, |btn| {
                                        btn.on_click(cx.listener(|this, _, window, cx| {
                                            this.start_termux(window, cx);
                                        }))
                                    }),
                                )
                            })
                            .child(
                                button("termux-pair", "Enter pairing code", Tone::Quiet, true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pair.target_host_id = Some(LOCAL_TERMUX_ID.to_owned());
                                        this.pair.error = None;
                                        this.screen = Screen::Pair;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::faint())
                            .child(TERMUX_PHANTOM_PROCESS_HINT),
                    )
            });

        let shizuku_card = (active_is_shizuku && (!active_paired || self.conn.failure().is_some()))
            .then(|| {
                let alive = self.probe.shizuku.alive;
                let granted = self.probe.shizuku.permission_granted;
                let busy = self.sessions.backend_busy;
                let backend_error = self.sessions.backend_error.clone();
                let uid_label = match self.probe.shizuku.uid {
                    Some(0) => "UID 0 (root)",
                    Some(2000) => "UID 2000 (shell)",
                    Some(_) => "UID active",
                    None => "UID unavailable",
                };
                card()
                    .border_color(if self.probe.shizuku.uid == Some(0) {
                        theme::red()
                    } else {
                        theme::yellow()
                    })
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(theme::strong())
                            .child(format!("Shizuku · {uid_label}")),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::dim())
                            .child(format!(
                                "Binder: {} · Permission: {} · Default cwd: /sdcard",
                                if alive { "alive" } else { "offline" },
                                if granted { "granted" } else { "not granted" },
                            )),
                    )
                    .children(
                        backend_error.map(|err| {
                            div().text_size(px(13.)).text_color(theme::red()).child(err)
                        }),
                    )
                    .child(
                        button(
                            "shizuku-start",
                            if busy { "Starting…" } else { "Start Shizuku" },
                            Tone::Primary,
                            !busy,
                        )
                        .self_start()
                        .when(!busy, |btn| {
                            btn.on_click(cx.listener(|this, _, window, cx| {
                                this.start_shizuku(window, cx);
                            }))
                        }),
                    )
            });

        let search_query = self
            .sessions
            .search_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let display_items: Vec<(SessionMeta, Option<String>)> =
            if let Some(hits) = &self.sessions.search_hits {
                hits.iter()
                    .map(|hit| (hit.meta.clone(), Some(hit.snippet.clone())))
                    .collect()
            } else {
                filter_sessions(&self.sessions.items, &search_query)
                    .into_iter()
                    .map(|meta| (meta.clone(), None))
                    .collect()
            };

        let renaming_id = self.sessions.renaming.clone();
        let rows = display_items
            .into_iter()
            .enumerate()
            .map(|(ix, (meta, snippet))| {
                let open_meta = meta.clone();
                let clone_id = meta.id.clone();
                let rename_id = meta.id.clone();
                let archive_id = meta.id.clone();
                let is_renaming = renaming_id.as_ref() == Some(&meta.id);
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
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .id(("session-open", ix))
                            .active(|style| style.bg(theme::raised()))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_meta(&open_meta, window, cx);
                            }))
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
                            .children(snippet.map(|s| {
                                div()
                                    .line_clamp(2)
                                    .text_size(px(12.))
                                    .text_color(theme::cyan())
                                    .child(s.replace(['\u{1}', '\u{2}'], ""))
                            }))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(theme::faint())
                                    .child(detail),
                            ),
                    )
                    .when(is_renaming, |c| {
                        let save_id = meta.id.clone();
                        c.child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(div().flex_1().child(self.sessions.rename_input.clone()))
                                .child(
                                    button("rename-save", "Save", Tone::Primary, connected).when(
                                        connected,
                                        |btn| {
                                            btn.on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(client) = this.client.clone() {
                                                    let name = this
                                                        .sessions
                                                        .rename_input
                                                        .read(cx)
                                                        .text()
                                                        .trim()
                                                        .to_string();
                                                    this.net.rename_session(
                                                        client,
                                                        save_id.clone(),
                                                        (!name.is_empty()).then_some(name),
                                                    );
                                                    this.sessions.renaming = None;
                                                    cx.notify();
                                                }
                                            }))
                                        },
                                    ),
                                ),
                        )
                    })
                    .when(connected && !is_renaming, |c| {
                        c.child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(
                                    button(("clone-session", ix), "Clone", Tone::Quiet, true)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(client) = this.client.clone() {
                                                this.net.clone_session(
                                                    client,
                                                    clone_id.clone(),
                                                    None,
                                                );
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    button(("rename-session", ix), "Rename", Tone::Quiet, true)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let current = this
                                                .sessions
                                                .items
                                                .iter()
                                                .find(|m| m.id == rename_id)
                                                .and_then(|m| m.name.clone())
                                                .unwrap_or_default();
                                            this.sessions.rename_input.update(cx, |input, cx| {
                                                input.set_text(&current, window, cx);
                                                input.focus(window, cx);
                                            });
                                            this.sessions.renaming = Some(rename_id.clone());
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button(("archive-session", ix), "Archive", Tone::Quiet, true)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(client) = this.client.clone() {
                                                this.net.archive_session(
                                                    client,
                                                    archive_id.clone(),
                                                    true,
                                                );
                                                cx.notify();
                                            }
                                        })),
                                ),
                        )
                    })
            });

        let empty = if self.sessions.items.is_empty()
            && self.conn.failure().is_none()
            && termux_card.is_none()
            && shizuku_card.is_none()
        {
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
        let can_unpair = active_paired && !matches!(self.conn, crate::conn::Conn::Connecting);
        let confirm = (can_unpair && self.sessions.confirm_unpair).then(|| {
            card()
                .border_color(theme::red())
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_color(theme::strong()).child(
                    "Forget this host? Only this host's pairing is removed; other paired hosts \
                     keep working.",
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
                    .gap(px(8.))
                    .px(px(theme::GUTTER))
                    .pt(px(16.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .text_color(theme::strong())
                                    .child("Sessions"),
                            )
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(999.))
                                    .border_1()
                                    .border_color(badge_col)
                                    .text_size(px(11.))
                                    .text_color(badge_col)
                                    .child(badge.label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(tone))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme::dim())
                                            .child(status),
                                    ),
                            )
                            .child(
                                button("open-settings", "Settings", Tone::Secondary, connected)
                                    .when(connected, |btn| {
                                        btn.on_click(cx.listener(|this, _, _, cx| {
                                            this.open_settings(cx);
                                        }))
                                    }),
                            ),
                    ),
            )
            .child(host_chips)
            .children(self.conn.failure().filter(|_| active_paired).map(|error| {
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
                    .gap(px(6.))
                    .child(label("New session folder (cwd)"))
                    .child(self.sessions.cwd_input.clone())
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
                            .child(cwd_hint),
                    ),
            )
            .when(connected, |col| {
                col.child(
                    div()
                        .flex_none()
                        .px(px(theme::GUTTER))
                        .pb(px(8.))
                        .flex()
                        .gap(px(8.))
                        .child(div().flex_1().child(self.sessions.search_input.clone()))
                        .child(
                            button(
                                "search-sessions",
                                if self.sessions.searching {
                                    "…"
                                } else {
                                    "Search"
                                },
                                Tone::Secondary,
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_session_search(cx);
                            })),
                        ),
                )
            })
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
                    .children(termux_card)
                    .children(shizuku_card)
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
                            button("unpair", "Unpair this host", Tone::Quiet, true)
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
