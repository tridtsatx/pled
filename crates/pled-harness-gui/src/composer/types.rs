//! Public contract types for [`super::Composer`]: events, image payloads, slash
//! command descriptors, and `@` file completion sources.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use pled_harness_i18n::t;

use pled_harness_app::at_complete::{AtCandidate, complete_at_path};
use pled_harness_app::commands::{SlashCommand, all_commands, is_skill};
use pled_harness_app::file_index::FileIndex;

use super::wheel::WheelStep;

use crate::format::format_slash_description;

/// Key context assigned to the [`super::Composer`] input container.
pub const COMPOSER_KEY_CONTEXT: &str = "Composer";

/// Added to the composer's key context while it holds text: keys that scroll the transcript
/// when the composer is empty (`Ctrl+Home`) are the editor's then.
pub const COMPOSER_FILLED_CONTEXT: &str = "ComposerFilled";

/// An image attached to a submitted message (pasted from clipboard or dropped as a file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerImage {
    pub bytes: Arc<[u8]>,
    pub mime: String,
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    /// Upload store hash when this image is already uploaded to the daemon (a recalled queued message).
    pub uploaded: Option<String>,
}

impl ComposerImage {
    /// Converts a GPUI clipboard [`gpui::Image`] into a [`ComposerImage`].
    pub fn from_gpui_image(image: &gpui::Image, name: Option<String>) -> Self {
        Self {
            bytes: Arc::from(image.bytes.as_slice()),
            mime: image.format.mime_type().to_owned(),
            name,
            path: None,
            uploaded: None,
        }
    }

    /// Builds a GPUI [`gpui::Image`] handle suitable for `img(Arc<gpui::Image>)` thumbnails
    /// and lightbox previews, if `self.mime` is a supported GPUI image format.
    pub fn to_gpui_image(&self) -> Option<Arc<gpui::Image>> {
        let format = gpui::ImageFormat::from_mime_type(&self.mime)?;
        Some(Arc::new(gpui::Image::from_bytes(
            format,
            self.bytes.to_vec(),
        )))
    }
}

/// A file or folder attached to a submitted message: the daemon gets a reference to it, never
/// its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerFile {
    /// Where it is on this computer; `None` for one that is only on the remote host (a queued
    /// message taken back into the draft after its files were sent).
    pub path: Option<PathBuf>,
    pub name: String,
    pub size_bytes: Option<u64>,
    pub is_dir: bool,
    /// The hash it was uploaded to the remote host under, when that already happened.
    pub uploaded: Option<String>,
    /// Inline UTF-8 bytes for an auto-wrapped large paste (`AttachmentKind::PastedText`).
    /// Uploaded via `Client::upload_bytes` for both local and remote daemons.
    pub inline_bytes: Option<Arc<[u8]>>,
}

/// Events emitted by [`super::Composer`] via `gpui::EventEmitter`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    Submit {
        text: String,
        images: Vec<ComposerImage>,
        files: Vec<ComposerFile>,
        steer: bool,
    },
    /// `Ctrl+Enter` or "Send now" while busy: deliver immediately to the daemon
    /// without interrupting the running tool call (picked up at the next step).
    SendNow {
        text: String,
        images: Vec<ComposerImage>,
        files: Vec<ComposerFile>,
    },
    /// "Send now" on the queued strip (or `Ctrl+Enter` on an empty draft while busy):
    /// pop the oldest queued message and deliver it immediately to the daemon.
    SendQueuedNow,
    /// Double `Ctrl+Enter` while busy: interrupt the active turn so the steered message runs now.
    InterruptAndRunNow,
    /// A dropped `.toml` file looks like a Pled setup bundle (never attach it to chat).
    SetupFileDropped(PathBuf),
    /// A dropped or pasted path was not attached; the host says why.
    AttachRejected(AttachRejection),
    Stop,
    /// Up on a blank draft: the host should take the newest not-yet-delivered
    /// queued message out of its prompt queue and hand it back through
    /// [`super::Composer::restore_queued_message`].
    RecallQueued,
    ModeCycle,
    /// The wheel turned over the permission-mode chip (never steps into Bypass; the host decides).
    ModeWheel(WheelStep),
    OpenModelPicker,
    OpenEffortMenu,
    /// The wheel turned over the effort chip: one step along the model's levels.
    EffortWheel(WheelStep),
    /// The `@` file popup opened or closed. The host builds the project file index while it
    /// is open (the index is walked on demand only) and lets go of it when it closes.
    MentionPopup {
        open: bool,
    },
    /// Mic button or palette action toggled voice recording.
    VoiceToggle,
    /// Right-click on the mic button opened its device & settings menu.
    VoiceMenu {
        anchor: gpui::Bounds<gpui::Pixels>,
    },
    /// User clicked Done while recording.
    VoiceFinish,
    /// User clicked Cancel while recording.
    VoiceCancel,
}

/// Why a path did not become a chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachRejection {
    /// A folder in a remote window: only files can be sent to a host.
    Folder { name: String },
    /// A file over what a host takes as an upload.
    TooLarge { name: String },
    /// The files of the message together would be over what a host takes for one message
    /// (it keeps the newest uploads only, so more would push out earlier files of the same
    /// message).
    TotalTooLarge { name: String },
    /// Not readable here (gone, no permission, not a file).
    Unreadable { name: String },
}

impl AttachRejection {
    /// The sentence a toast says.
    pub fn message(&self) -> String {
        match self {
            Self::Folder { name } => t!("composer-attach-rejected-folder", name = name),
            Self::TooLarge { name } => t!(
                "composer-attach-rejected-large",
                name = name,
                mib = pled_harness_types::MAX_UPLOAD_BYTES / (1024 * 1024)
            ),
            Self::TotalTooLarge { name } => t!(
                "composer-attach-rejected-total",
                name = name,
                mib = pled_harness_types::MAX_UPLOAD_MESSAGE_BYTES / (1024 * 1024)
            ),
            Self::Unreadable { name } => t!("composer-attach-rejected-missing", name = name),
        }
    }
}

/// A slash command or skill item displayed in the `/` popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerCommand {
    pub name: String,
    pub usage: String,
    pub help: String,
    pub is_skill: bool,
}

impl ComposerCommand {
    /// Adapts a `pled_harness_app::commands::SlashCommand` into a [`ComposerCommand`].
    pub fn from_slash_command(cmd: &SlashCommand, is_skill: bool) -> Self {
        Self {
            name: cmd.name.as_ref().to_owned(),
            usage: cmd.usage.as_ref().to_owned(),
            help: format_slash_description(
                cmd.name.as_ref(),
                cmd.help.as_ref(),
                cmd.arg_hint.as_ref(),
                is_skill,
            ),
            is_skill,
        }
    }

    /// Builds the full command + skill list from `pled_harness_app::commands::all_commands()`.
    pub fn from_app_commands() -> Vec<Self> {
        all_commands()
            .iter()
            .map(|cmd| Self::from_slash_command(cmd, is_skill(&cmd.name)))
            .collect()
    }
}

impl From<&SlashCommand> for ComposerCommand {
    fn from(cmd: &SlashCommand) -> Self {
        Self::from_slash_command(cmd, is_skill(&cmd.name))
    }
}

/// Closure returning `@` completion candidates for a query string.
pub type FileCandidatesProvider = Rc<dyn Fn(&str) -> Vec<AtCandidate>>;

/// Source supplying `@` file completion candidates to [`super::Composer`].
#[derive(Clone)]
pub enum FileCandidates {
    /// Precomputed candidate list (e.g. from an async scan or static test fixture).
    List(Vec<AtCandidate>),
    /// Shared project [`FileIndex`] queried via `pled_harness_app::at_complete::complete_at_path`.
    Index(Arc<FileIndex>),
    /// Custom query closure `(query) -> Vec<AtCandidate>`.
    Provider(FileCandidatesProvider),
    /// The project index has not been walked yet; the popup says so instead of "no match".
    Indexing,
}

impl Default for FileCandidates {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

impl FileCandidates {
    /// Creates a closure-backed candidate source.
    pub fn provider(f: impl Fn(&str) -> Vec<AtCandidate> + 'static) -> Self {
        Self::Provider(Rc::new(f))
    }

    /// Queries the underlying candidate source for `query`.
    pub fn query(&self, query: &str) -> (Vec<AtCandidate>, bool) {
        match self {
            Self::List(list) => (list.clone(), true),
            Self::Index(index) => (complete_at_path(query, index), false),
            Self::Provider(provider) => (provider(query), false),
            Self::Indexing => (Vec::new(), true),
        }
    }

    /// `true` until the project file index is available.
    pub fn is_indexing(&self) -> bool {
        matches!(self, Self::Indexing)
    }
}

impl From<Vec<AtCandidate>> for FileCandidates {
    fn from(list: Vec<AtCandidate>) -> Self {
        Self::List(list)
    }
}

impl From<Arc<FileIndex>> for FileCandidates {
    fn from(index: Arc<FileIndex>) -> Self {
        Self::Index(index)
    }
}

impl From<Option<Arc<FileIndex>>> for FileCandidates {
    fn from(index: Option<Arc<FileIndex>>) -> Self {
        match index {
            Some(idx) => Self::Index(idx),
            None => Self::Indexing,
        }
    }
}

impl From<FileIndex> for FileCandidates {
    fn from(index: FileIndex) -> Self {
        Self::Index(Arc::new(index))
    }
}

impl From<FileCandidatesProvider> for FileCandidates {
    fn from(provider: FileCandidatesProvider) -> Self {
        Self::Provider(provider)
    }
}
