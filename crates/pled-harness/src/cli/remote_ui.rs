//! `pled --remote [NAME]`: drive the Pled Harness on another machine through the relay.
//! The desktop app uses the saved identity or opens the connect dialog. No local daemon starts.

use std::path::PathBuf;

use pled_harness_config::Paths;
use pled_harness_types::{Attach, Config, SessionId};

/// What `--remote` takes from the command line.
pub(super) struct RemoteArgs {
    /// `--remote NAME`; `None` for a bare `--remote` (the only paired host, or a new one).
    pub(super) name: Option<String>,
    /// `-s ID`: a session on the host.
    pub(super) session: Option<String>,
    pub(super) prompt: Option<String>,
    /// Prefill the connect dialog when launched through a `pled://pair/1/…` link.
    pub(super) pair_code: Option<String>,
}

/// The attach a remote UI starts with: a session id resumes it, otherwise the host's
/// newest session opens (`Attach::Latest`, resolved against the host's own list).
fn remote_attach(session: Option<String>) -> Attach {
    match session {
        Some(id) => Attach::Resume {
            session: SessionId::new(id),
        },
        // This computer's folder means nothing on the host.
        None => Attach::Latest {
            cwd: PathBuf::from("/"),
        },
    }
}

pub(super) fn gui_options(
    args: RemoteArgs,
    paths: Paths,
    config: Config,
) -> anyhow::Result<pled_harness_gui::GuiOptions> {
    let host = pled_harness_gui::remote::choose(&paths, args.name.as_deref())?;
    let cwd = PathBuf::from("/");
    let attach = remote_attach(args.session);
    let mut client =
        pled_harness_client::ClientOptions::new(paths, pled_harness_config::APP_VERSION);
    client.spawn_daemon = false;
    client.replace_outdated_daemon = false;
    Ok(pled_harness_gui::GuiOptions {
        client,
        config,
        attach,
        attach_overrides: Vec::new(),
        initial_prompt: args.prompt,
        cwd,
        app_version: pled_harness_config::APP_VERSION.to_owned(),
        remote: Some(host),
        pair_code: args.pair_code,
    })
}

#[cfg(test)]
#[path = "remote_ui_tests.rs"]
mod remote_ui_tests;
