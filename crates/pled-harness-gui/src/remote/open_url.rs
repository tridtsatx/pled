//! A `pled://` link the OS hands to the running app (macOS: Apple Events, GPUI's open-URLs
//! callback). Only pairing links lead anywhere: they open the connect dialog with the code
//! filled in; anything else shows why in the dialog's error line.

use gpui::App;
use pled_harness_remote_client::hosts::new_host;
use pled_harness_remote_client::open_url::pairing_code;
use tokio::runtime::Handle;

use crate::GuiOptions;

/// What the connect dialog starts from for `url`: a window template whose `remote` is a free
/// host name and whose `pair_code` is the link's code. The error is the sentence to show.
pub(crate) fn dialog_template(opts: &GuiOptions, url: &str) -> Result<GuiOptions, String> {
    let code = pairing_code(url).map_err(|error| error.to_string())?;
    let host = new_host(&opts.client.paths).map_err(|error| error.to_string())?;
    let mut template = opts.clone();
    template.remote = Some(host);
    template.pair_code = Some(code);
    Ok(template)
}

/// Opens the connect dialog for the first link of `urls` (the OS sends one per click).
pub(crate) fn handle(opts: &GuiOptions, runtime: &Handle, urls: Vec<String>, cx: &mut App) {
    let Some(url) = urls.first() else {
        return;
    };
    match dialog_template(opts, url) {
        Ok(template) => super::dialog::open(template, runtime.clone(), None, cx),
        Err(error) => {
            log::warn!("a pled:// link was refused: {error}");
            let mut template = opts.clone();
            template.pair_code = None;
            super::dialog::open(template, runtime.clone(), Some(error), cx);
        }
    }
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;
