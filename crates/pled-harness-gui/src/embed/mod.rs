//! Embedding Pled Harness's GUI in another GPUI application.
//!
//! [`HarnessPanel`] is an ordinary GPUI view (`Render` + `Focusable`): the sessions sidebar, the
//! conversation, the composer and every overlay, laid out inside whatever bounds the host gives
//! it. The standalone `pled` window shows the very same view, so there is one implementation.
//!
//! ```ignore
//! let options = EmbedOptions::new(paths, tokio_handle, project_root);
//! let panel = cx.new(|cx| HarnessPanel::new(options, Rc::new(MyHost), window, cx));
//! // Render `panel` like any view; focus it with `window.focus(&panel.focus_handle(cx), cx)`.
//! panel.update(cx, |panel, cx| {
//!     panel.add_attachment(Attachment::Path(path), window, cx);
//!     panel.new_session(window, cx); // the host's "+" button
//!     panel.set_project_root(new_root, window, cx); // the host's first worktree changed
//! });
//! ```
//!
//! What the host must know:
//!
//! - **Build** with `default-features = false` so the platform backends (and their
//!   `no-system-fonts`) stay the host's choice; the `standalone` feature is for the `pled` app.
//! - **Runtime**: [`EmbedOptions::runtime`] is the host's Tokio runtime (`gpui_tokio`); the panel
//!   starts none of its own and installs no logger or panic hook.
//! - **Daemon**: [`DaemonPolicy::ConnectOnly`] (the default) never launches a process;
//!   [`DaemonPolicy::Spawn`] starts the given binary (with the given `PLED_HOME`, so it works
//!   in the state the panel reads) only when nothing answers on the socket. A running daemon
//!   is never stopped or replaced.
//! - **Shared state**: Pled Harness's theme and zoom are its own GPUI globals (`pled_harness_gui::theme`),
//!   its fonts are added once and only for families the app lacks, its key bindings are added
//!   once, scoped to its key contexts (`HarnessPanel`, `HarnessShell`, ...); Ctrl+Q and
//!   other application-level keys are not bound. The actions live in the `pled_harness_gui` namespace,
//!   so a host that turns [`EmbedOptions::register_keybindings`] off can bind them itself.
//! - **Icons** travel with the elements; no asset source is needed.
//! - **Loading**: unless [`EmbedOptions::config`] is given, `config.toml` is read on the runtime's
//!   blocking pool; until it is in, the panel draws nothing but its measuring element. Calls made
//!   on the panel meanwhile (attachments, `new_session`, `set_project_root`) are kept (a few
//!   dozen at most) and run in order as soon as it is ready.
//! - **Focus** is never taken by the panel on its own; focusing [`HarnessPanel::focus_handle`]
//!   puts the caret in the composer.
//! - **Settings** open through [`EmbedHost::open_settings`]; by default in Pled Harness's own window.

mod attachment;
mod call;
mod host;
mod options;
mod panel;
pub(crate) mod settings_window;

pub use attachment::{Attachment, MAX_SELECTION_BYTES};
pub(crate) use attachment::{block_in, submission};
pub(crate) use call::HostCall;
pub use host::{DefaultHost, EmbedHost, FileTarget, SettingsRequest};
pub(crate) use host::{Hosting, file_link, percent_decode, split_line};
pub use options::{DaemonPolicy, EmbedOptions};
#[cfg(feature = "standalone")]
pub(crate) use panel::init_app;
pub use panel::{HarnessPanel, PANEL_KEY_CONTEXT};
