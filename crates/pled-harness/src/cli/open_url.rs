//! `pled open-url <url>`: what the desktop runs when a `pled://` link is clicked (the Linux
//! desktop entry, the Windows protocol key). A pairing link is the remote flow of
//! `pled --remote` with the code already in hand; any other link is a usage error (exit 2,
//! see `main`).

use pled_harness_config::Paths;
use pled_harness_remote_client::hosts;
use pled_harness_remote_client::open_url::pairing_code;

use super::remote_ui::RemoteArgs;

/// The remote arguments `url` stands for: a host not paired yet (a link never lands on one
/// that is) and the link's code. The error is an `OpenUrlError` for a link that is not a
/// pairing link, so `main` can exit with the usage code.
pub(super) fn remote_args(url: &str, paths: &Paths) -> anyhow::Result<RemoteArgs> {
    let code = pairing_code(url)?;
    let host = hosts::new_host(paths)?;
    Ok(RemoteArgs {
        name: Some(host.name().to_owned()),
        session: None,
        prompt: None,
        force_tui: false,
        pair_code: Some(code),
    })
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;
