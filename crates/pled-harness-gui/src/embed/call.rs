//! What a host asks of a panel, as data: a panel that is still reading its configuration holds
//! the calls and runs them in order once the shell exists.

use std::path::PathBuf;

use super::Attachment;

/// Upper bound on calls held while the panel is loading (it takes one disk read to be ready).
pub(crate) const MAX_DEFERRED_CALLS: usize = 32;

/// One method call on a [`HarnessPanel`](super::HarnessPanel).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostCall {
    /// [`HarnessPanel::add_attachment`](super::HarnessPanel::add_attachment).
    Attach(Attachment),
    /// [`HarnessPanel::submit_attachment`](super::HarnessPanel::submit_attachment).
    Submit {
        attachment: Attachment,
        message: String,
    },
    /// [`HarnessPanel::new_session`](super::HarnessPanel::new_session).
    NewSession,
    /// [`HarnessPanel::set_project_root`](super::HarnessPanel::set_project_root).
    ProjectRoot(PathBuf),
    /// [`HarnessPanel::open_settings`](super::HarnessPanel::open_settings).
    OpenSettings,
}
