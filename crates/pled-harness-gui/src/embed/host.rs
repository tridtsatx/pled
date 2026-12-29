//! What a host application provides to an embedded panel: the callbacks of [`EmbedHost`], and
//! the parsing of the file references the panel hands back to it.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{App, Entity, Window};
use pled_harness_config::registry::SettingsTab;

use crate::app::AppModel;
use crate::files::links::{file_position, windows_path};

/// A file the panel asks the host to open: `line` is 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTarget {
    pub path: PathBuf,
    pub line: Option<u32>,
}

/// A request to show Pled Harness's settings, handed to [`EmbedHost::open_settings`].
///
/// The host either shows settings its own way, or lets Pled Harness do it with
/// [`open_in_harness_window`](Self::open_in_harness_window).
pub struct SettingsRequest {
    app: Entity<AppModel>,
    /// The settings page being asked for.
    pub tab: SettingsTab,
    /// Optional dotted registry key to highlight/focus on open (e.g. `"voice.model"`).
    pub focus_key: Option<&'static str>,
}

impl SettingsRequest {
    pub(crate) fn new(app: Entity<AppModel>, tab: SettingsTab) -> Self {
        Self {
            app,
            tab,
            focus_key: None,
        }
    }

    pub(crate) fn with_focus_key(mut self, key: &'static str) -> Self {
        self.focus_key = Some(key);
        self
    }

    /// Opens Pled Harness's own settings window on the requested page, or brings the one that is open
    /// for this panel to the front.
    pub fn open_in_harness_window(self, cx: &mut App) {
        super::settings_window::open_at(self.app, self.tab, self.focus_key, cx);
    }
}

/// The host application's side of an embedded [`HarnessPanel`](super::HarnessPanel).
///
/// Every method has a default, so a host implements only what it wants to own. All of them run
/// on the GPUI main thread.
pub trait EmbedHost: 'static {
    /// The panel asks to open a file (a link in the conversation that points at one). The
    /// default hands the file to the system.
    fn open_file(&self, target: FileTarget, _window: &mut Window, cx: &mut App) {
        cx.open_with_system(&target.path);
    }

    /// The panel asks for its settings. The default opens Pled Harness's own settings window.
    fn open_settings(&self, request: SettingsRequest, _window: &mut Window, cx: &mut App) {
        request.open_in_harness_window(cx);
    }
}

/// The host that keeps every default.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultHost;

impl EmbedHost for DefaultHost {}

/// Who shows a [`Shell`](crate::shell::Shell).
#[derive(Clone)]
pub(crate) enum Hosting {
    /// The `pled` app: its own window, settings inside the shell, application-level keys.
    /// Only the `standalone` feature constructs it; the shell still has to tell it apart.
    #[cfg_attr(not(feature = "standalone"), allow(dead_code))]
    Standalone,
    /// A panel inside a host application.
    Embedded(Rc<dyn EmbedHost>),
}

impl Hosting {
    /// The host, when embedded.
    pub(crate) fn host(&self) -> Option<&Rc<dyn EmbedHost>> {
        match self {
            Self::Standalone => None,
            Self::Embedded(host) => Some(host),
        }
    }
}

/// The file a link in the conversation points at, if it points at one: a `file://` URL or a
/// path (absolute, or relative to `cwd`) that exists; each with an optional `:line`, `:line:col`
/// or `#L<line>` suffix. Web links and anything else are `None`.
pub(crate) fn file_link(url: &str, cwd: &Path) -> Option<FileTarget> {
    let url = url.trim();
    let (path, line) = file_position(url)?;
    let windows = windows_path(&path);
    let explicit = url.starts_with("file://")
        || (windows && url.starts_with(pled_harness_types::FILE_LINK_PREFIX));
    let path = if windows {
        PathBuf::from(pled_harness_types::model_to_native(&path, true))
    } else if url.starts_with("file://") {
        PathBuf::from(path)
    } else {
        pled_harness_types::resolve_model_path(cwd, &path, cfg!(windows))
    };
    // Explicit file URLs are already targets. A plain path must name an existing file.
    if !explicit && !path.exists() {
        return None;
    }
    Some(FileTarget { path, line })
}

/// `path:12`, `path:12:3`, `path#L12` and `path#L12-20` split into the path and its first line.
pub(crate) fn split_line(text: &str) -> (&str, Option<u32>) {
    if let Some((path, anchor)) = text.rsplit_once("#L") {
        let first = anchor.split(['-', ':', 'C']).next().unwrap_or_default();
        if let Ok(line) = first.parse() {
            return (path, Some(line));
        }
    }
    let mut path = text;
    let mut numbers = Vec::new();
    // Up to two trailing `:<digits>` (line, then column).
    // A Windows drive (`/C:`) is not a line suffix: one letter before the colon.
    let drive = |head: &str| head.len() == 1 && head.as_bytes()[0].is_ascii_alphabetic();
    while numbers.len() < 2
        && let Some((head, tail)) = path.rsplit_once(':')
        && !tail.is_empty()
        && tail.bytes().all(|byte| byte.is_ascii_digit())
        && !drive(head)
    {
        numbers.push(tail.parse().ok());
        path = head;
    }
    (path, numbers.last().copied().flatten())
}

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
