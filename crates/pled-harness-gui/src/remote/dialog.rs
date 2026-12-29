//! The "Connect to a remote Pled Harness" window: connect to a paired host, or pair with a new
//! one using the code `pled remote pair` (or Settings › Remote) printed on it. Once connected
//! it closes and a main window for the host opens.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    ScrollHandle, SharedString, Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    px, size,
};
use pled_harness_i18n::{key, t};
use tokio::runtime::Handle;

use crate::GuiOptions;
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{Button, Scrollbar};

use super::{DEFAULT_NAME, RemoteHost, default_device_name, paired_names};

/// Opens the dialog. `template` is what the host's window starts from (this computer's client
/// paths and configuration; its `remote` is set on connect); `preset` names the host to pair
/// (`pled --remote <name>`); `error` is shown from the start.
pub(crate) fn open(template: GuiOptions, runtime: Handle, error: Option<String>, cx: &mut App) {
    crate::embed::init_app(&template.config, None, cx);
    let bounds = Bounds::centered(None, size(px(560.0), px(560.0)), cx);
    crate::open_window::open(
        cx,
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(t!("shell-remote-dialog-title").into()),
                ..Default::default()
            }),
            app_id: Some(crate::window_title::APP_ID.to_owned()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| ConnectDialog::new(template, runtime, error, window, cx)),
        crate::standalone::opened,
    )
    .detach();
}

struct ConnectDialog {
    template: GuiOptions,
    runtime: Handle,
    /// Hosts with a saved identity, sorted.
    paired: Vec<String>,
    code: Entity<InlineInput>,
    name: Entity<InlineInput>,
    device: Entity<InlineInput>,
    error: Option<SharedString>,
    /// The pairing under way; dropping it drops its result.
    pairing: Option<Task<()>>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl Focusable for ConnectDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ConnectDialog {
    fn new(
        template: GuiOptions,
        runtime: Handle,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let paths = template.client.paths.clone();
        let (paired, list_error) = match paired_names(&paths) {
            Ok(names) => (names, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        };
        // The host asked for, else `default` unless that one is taken.
        let preset = match &template.remote {
            Some(host) => host.name().to_owned(),
            None if paired.iter().any(|name| name == DEFAULT_NAME) => String::new(),
            None => DEFAULT_NAME.to_owned(),
        };
        let weak = cx.weak_entity();
        let field = |placeholder: &'static str,
                     text: String,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            let (submit, cancel) = (weak.clone(), weak.clone());
            cx.new(|cx| {
                let mut input = InlineInput::localized(placeholder, cx)
                    .on_submit(move |_, window, cx| {
                        if let Some(this) = submit.upgrade() {
                            this.update(cx, |this, cx| this.pair(window, cx));
                        }
                    })
                    .on_cancel(move |window, _cx| {
                        if cancel.upgrade().is_some() {
                            window.remove_window();
                        }
                    });
                input.set_text(text, window, cx);
                input
            })
        };
        // A `pled://pair/…` link opened on this computer arrives with its code; the user still
        // presses Pair (a link alone must not pair this computer with whoever made it).
        let code = field(
            key!("shell-remote-field-code-placeholder"),
            template.pair_code.clone().unwrap_or_default(),
            window,
            cx,
        );
        let name = field(
            key!("shell-remote-field-name-placeholder"),
            preset,
            window,
            cx,
        );
        let device = field(
            key!("shell-remote-field-device-placeholder"),
            default_device_name(),
            window,
            cx,
        );
        let code_focus = code.focus_handle(cx);
        code_focus.focus(window, cx);
        Self {
            template,
            runtime,
            paired,
            code,
            name,
            device,
            error: error.or(list_error).map(SharedString::from),
            pairing: None,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Hands over to a main window for `host` and closes the dialog.
    fn open_host(&mut self, host: RemoteHost, window: &mut Window, cx: &mut Context<Self>) {
        let mut options = self.template.clone();
        options.remote = Some(host);
        // The code is spent; the host's window must not carry it.
        options.pair_code = None;
        crate::standalone::open_main_window(options, self.runtime.clone(), cx);
        window.remove_window();
    }

    fn connect(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match RemoteHost::new(&self.template.client.paths, name) {
            Ok(host) => self.open_host(host, window, cx),
            Err(error) => self.fail(error.to_string(), cx),
        }
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    /// Pairs with the code typed in, under the name typed in, then opens the host's window.
    fn pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pairing.is_some() {
            return;
        }
        let code = self.code.read(cx).text().trim().to_owned();
        let name = self.name.read(cx).text().trim().to_owned();
        let device = self.device.read(cx).text().trim().to_owned();
        if code.is_empty() {
            return self.fail(t!("shell-remote-error-empty-code"), cx);
        }
        if device.is_empty() {
            return self.fail(t!("shell-remote-error-empty-device"), cx);
        }
        let host = match RemoteHost::new(&self.template.client.paths, &name) {
            Ok(host) => host,
            Err(error) => return self.fail(error.to_string(), cx),
        };
        // Pairing again would leave the old identity behind as a device the host still lists.
        if self.paired.contains(&name) {
            return self.fail(t!("shell-remote-error-already-paired", name = &name), cx);
        }
        self.error = None;
        let app_version = self.template.app_version.clone();
        let paired_host = host.clone();
        // ponytail: the paired link is closed and the host's window dials again with the saved
        // identity (one extra relay handshake, once per pairing); handing the live client over
        // would need a second way into the daemon bridge.
        let joined = self.runtime.spawn(async move {
            let (client, events) = paired_host
                .pair(&code, &device, &app_version)
                .await
                .map_err(|error| error.to_string())?;
            drop(events);
            client.close().await;
            Ok::<(), String>(())
        });
        self.pairing = Some(cx.spawn_in(window, async move |this, cx| {
            let result = joined.await.unwrap_or_else(|error| {
                Err(t!(
                    "shell-remote-error-pair-task",
                    error = error.to_string()
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.pairing = None;
                match result {
                    Ok(()) => this.open_host(host, window, cx),
                    Err(error) => this.fail(error, cx),
                }
            });
        }));
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            window.remove_window();
            cx.stop_propagation();
        }
    }
}

fn label(text: impl Into<SharedString>, theme: &Theme) -> impl IntoElement {
    div()
        .text_size(theme.font_sizes.fs_12)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_dim)
        .child(text.into())
}

fn labelled(
    text: impl Into<SharedString>,
    input: &Entity<InlineInput>,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(label(text, theme))
        .child(input.clone())
        .into_any_element()
}

impl Render for ConnectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let busy = self.pairing.is_some();
        let note = |text: String| {
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(text)
        };

        let paired: Vec<AnyElement> = self
            .paired
            .iter()
            .enumerate()
            .map(|(ix, name)| {
                let name = name.clone();
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py(theme.spacing.s4)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_13)
                            .text_color(theme.fg_strong)
                            .child(name.clone()),
                    )
                    .child(
                        Button::new(("connect-remote", ix), t!("shell-remote-button-connect"))
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.connect(&name, window, cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .id("connect-remote-dialog")
            .key_context("ConnectRemoteDialog")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .bg(theme.bg)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .id("connect-remote-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .p(theme.spacing.s24)
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s16)
                            .child(
                                div()
                                    .text_size(theme.font_sizes.fs_16)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(t!("shell-remote-dialog-title")),
                            )
                            .child(note(t!("shell-remote-dialog-intro")))
                            .when(!self.paired.is_empty(), |this| {
                                this.child(label(t!("shell-remote-paired-hosts"), &theme))
                                    .child(div().flex().flex_col().children(paired))
                            })
                            .child(label(t!("shell-remote-pair-new-host"), &theme))
                            .child(note(t!("shell-remote-pair-instructions")))
                            .child(labelled(t!("shell-remote-label-code"), &self.code, &theme))
                            .child(labelled(
                                t!("shell-remote-label-host-name"),
                                &self.name,
                                &theme,
                            ))
                            .child(labelled(
                                t!("shell-remote-label-device-name"),
                                &self.device,
                                &theme,
                            ))
                            .when_some(self.error.clone(), |this, error| {
                                this.child(
                                    div()
                                        .text_size(theme.font_sizes.fs_13)
                                        .text_color(theme.red)
                                        .child(error),
                                )
                            })
                            .child(
                                div().flex().flex_row().justify_end().child(
                                    Button::new(
                                        "pair-remote",
                                        if busy {
                                            t!("shell-remote-button-pairing")
                                        } else {
                                            t!("shell-remote-button-pair")
                                        },
                                    )
                                    .primary()
                                    .disabled(busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.pair(window, cx)),
                                    ),
                                ),
                            ),
                    ),
            )
            .child(Scrollbar::vertical(
                "connect-remote-scrollbar",
                self.scroll.clone(),
            ))
    }
}
