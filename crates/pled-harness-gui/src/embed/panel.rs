//! [`HarnessPanel`]: the whole Pled Harness UI as one GPUI view, for a host window or for its own.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, Subscription, Task, Window, WindowId, canvas, div,
};
use pled_harness_types::Config;
use tokio::runtime::Handle;

use crate::GuiOptions;
use crate::app::{AppModel, theme_mode_for_config};
use crate::shell::{KeymapProfile, Shell, register_keybindings};
use crate::theme::Theme;
use crate::{auto_copy, fonts, frame};

use super::attachment::Attachment;
use super::call::{HostCall, MAX_DEFERRED_CALLS};
use super::host::{EmbedHost, Hosting};
use super::options::{EmbedOptions, load_config};

/// Key context on the panel's root element (the shell inside has its own, `HarnessShell`).
pub const PANEL_KEY_CONTEXT: &str = "HarnessPanel";

/// The Pled Harness UI: sessions sidebar, conversation, composer and every overlay, laid out in the
/// bounds its parent gives it.
///
/// The standalone app shows one as the root of its window; an embedding host mounts one
/// wherever it likes ([`HarnessPanel::new`]). Overlays (model picker, menus, popovers) stay
/// inside the panel's bounds.
pub struct HarnessPanel {
    state: State,
    hosting: Hosting,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

enum State {
    /// `config.toml` is being read off the UI thread; nothing but the measuring element draws.
    Loading {
        /// Host calls made meanwhile, in order.
        deferred: Vec<HostCall>,
        _load: Task<()>,
    },
    Ready(Entity<Shell>),
}

impl HarnessPanel {
    /// A panel inside a host application. Constructing it connects to the daemon the options
    /// name (and starts one only if [`EmbedOptions::daemon`] allows); it does not take focus.
    ///
    /// Unless [`EmbedOptions::config`] is given the configuration is read off the UI thread and
    /// the panel is blank until it arrives; calls on the panel in the meantime are kept and run
    /// once it is ready.
    ///
    /// Shared app state (fonts, Pled Harness's theme, key bindings) is set up on the first panel and
    /// left alone by the next ones.
    pub fn new(
        mut options: EmbedOptions,
        host: Rc<dyn EmbedHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let keymap = options
            .register_keybindings
            .then_some(KeymapProfile::Embedded);
        let runtime = options.runtime.clone();
        let hosting = Hosting::Embedded(host);
        if let Some(config) = options.config.take() {
            let gui = options.into_gui_options(config);
            return Self::build(gui, runtime, hosting, keymap, window, cx);
        }
        let paths = options.paths.clone();
        let read = runtime.clone().spawn_blocking(move || load_config(&paths));
        let load = cx.spawn_in(window, {
            let hosting = hosting.clone();
            async move |this, cx| {
                let config = read.await.unwrap_or_else(|error| {
                    log::error!("pled: the configuration reader failed, using defaults: {error}");
                    Config::default()
                });
                // The panel is gone when the host dropped it meanwhile: nothing to finish.
                let _ = this.update_in(cx, |this, window, cx| {
                    let gui = options.into_gui_options(config);
                    this.finish_loading(gui, runtime, &hosting, keymap, window, cx);
                });
            }
        });
        Self::with_state(
            State::Loading {
                deferred: Vec::new(),
                _load: load,
            },
            hosting,
            window,
            cx,
        )
    }

    /// The panel of the standalone app, which owns its window.
    #[cfg(feature = "standalone")]
    pub(crate) fn standalone(
        options: GuiOptions,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            options,
            runtime,
            Hosting::Standalone,
            Some(KeymapProfile::Standalone),
            window,
            cx,
        )
    }

    fn build(
        options: GuiOptions,
        runtime: Handle,
        hosting: Hosting,
        keymap: Option<KeymapProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shell = Self::start_shell(options, runtime, &hosting, keymap, window, cx);
        Self::with_state(State::Ready(shell), hosting, window, cx)
    }

    fn start_shell(
        options: GuiOptions,
        runtime: Handle,
        hosting: &Hosting,
        keymap: Option<KeymapProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Shell> {
        init_app(&options.config, keymap, cx);
        let app = cx.new(|_| AppModel::from_options(options, runtime));
        app.update(cx, |model, cx| model.start_theme(cx));
        cx.new(|cx| Shell::new(app, hosting.clone(), window, cx))
    }

    fn with_state(
        state: State,
        hosting: Hosting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let window_id = window.window_handle().window_id();
        let subscriptions = vec![
            // The host focuses the panel; the composer is where typing belongs.
            cx.on_focus(&focus_handle, window, |this, window, cx| {
                if let State::Ready(shell) = &this.state {
                    shell.update(cx, |shell, cx| shell.take_focus(window, cx));
                }
            }),
            cx.on_release(move |_, cx| frame::clear(window_id, cx)),
        ];
        Self {
            state,
            hosting,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    /// The configuration is in: build the shell and run what the host asked meanwhile.
    fn finish_loading(
        &mut self,
        options: GuiOptions,
        runtime: Handle,
        hosting: &Hosting,
        keymap: Option<KeymapProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = Self::start_shell(options, runtime, hosting, keymap, window, cx);
        let State::Loading { deferred, .. } =
            std::mem::replace(&mut self.state, State::Ready(shell.clone()))
        else {
            return;
        };
        // The host may have focused the panel before there was a composer to take it.
        if self.focus_handle.is_focused(window) {
            shell.update(cx, |shell, cx| shell.take_focus(window, cx));
        }
        for call in deferred {
            shell.update(cx, |shell, cx| shell.host_call(call, window, cx));
        }
        cx.notify();
    }

    fn call(&mut self, call: HostCall, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.state {
            State::Ready(shell) => shell.update(cx, |shell, cx| shell.host_call(call, window, cx)),
            State::Loading { deferred, .. } if deferred.len() < MAX_DEFERRED_CALLS => {
                deferred.push(call);
            }
            State::Loading { .. } => {
                log::warn!("pled: the panel is still loading; a host call was dropped");
            }
        }
    }

    /// Adds `attachment` to the composer (a file chip, or the selection written into the draft).
    pub fn add_attachment(
        &mut self,
        attachment: Attachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.call(HostCall::Attach(attachment), window, cx);
    }

    /// Sends `attachment` (with `message` as the instruction around it) now, apart from the
    /// draft, which stays as it is: a host action such as "review this diff".
    ///
    /// An [`Attachment::Path`] is attached as a structured file or folder (`UserMessage.files`;
    /// an image goes as an image), leaving `message` untouched; an [`Attachment::Selection`]
    /// goes as `message` followed by the fenced block. While the agent is working the message
    /// waits in the same queue as one the user types then, and shows as a chip above the
    /// composer. A `message` that starts with `/` or `!` is a slash command or a shell line,
    /// as it would be typed. Not connected, or still onboarding: a toast says it was not sent.
    pub fn submit_attachment(
        &mut self,
        attachment: Attachment,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.call(
            HostCall::Submit {
                attachment,
                message,
            },
            window,
            cx,
        );
    }

    /// Starts a new session in the panel's project (what the standalone "new session" does: an
    /// empty session already open there is reused instead of piling up blank ones).
    pub fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call(HostCall::NewSession, window, cx);
    }

    /// The host's project root changed: sessions open in `root` from now on (the latest one
    /// there is attached, or a new one started) and `new_session` starts there. The panel, its
    /// sidebar and its other sessions stay; nothing happens when `root` is the current one.
    pub fn set_project_root(
        &mut self,
        root: impl Into<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.call(HostCall::ProjectRoot(root.into()), window, cx);
    }

    /// Opens Pled Harness's settings (through [`EmbedHost::open_settings`], or the shell's own
    /// settings view when standalone).
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call(HostCall::OpenSettings, window, cx);
    }

    /// The shell, once the configuration is in.
    #[cfg(test)]
    pub(crate) fn shell(&self) -> Option<&Entity<Shell>> {
        match &self.state {
            State::Ready(shell) => Some(shell),
            State::Loading { .. } => None,
        }
    }
}

/// Per-app state every panel needs, each part idempotent: a second panel changes nothing.
pub(crate) fn init_app(config: &Config, keymap: Option<KeymapProfile>, cx: &mut App) {
    fonts::register(cx);
    Theme::init(theme_mode_for_config(config), cx);
    auto_copy::set(config.ui.auto_copy, cx);
    if let Some(profile) = keymap {
        register_keybindings(profile, cx);
    }
}

impl Focusable for HarnessPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for HarnessPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("pled-panel")
            .key_context(PANEL_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_hidden();
        let State::Ready(shell) = &self.state else {
            // Reading the configuration: only the measuring element, so the bounds are known
            // by the time the shell joins.
            return root.child(measuring_element(window.window_handle().window_id()));
        };
        if matches!(self.hosting, Hosting::Standalone) {
            // The window is the frame: nothing to measure.
            return root.child(shell.clone());
        }
        // Embedded: the shell lays itself out by the bounds measured here (see `frame`). Until
        // they are known nothing but the measuring element is drawn, so the shell never flashes
        // in a layout made for the whole window.
        let measured = frame::is_measured(window.window_handle().window_id(), cx);
        root.child(measuring_element(window.window_handle().window_id()))
            .when(measured, |root| root.child(shell.clone()))
    }
}

/// An element that records the panel's bounds for the shell (see `frame`).
fn measuring_element(window_id: WindowId) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            if frame::set(window_id, bounds, cx) {
                // `Window::refresh` does nothing while a frame is being drawn, and the shell
                // only joins the frame once the bounds are known: ask for the next one, which
                // redraws this panel, or it stays blank until some input arrives.
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod panel_tests;
