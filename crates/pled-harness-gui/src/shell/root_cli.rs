//! The shell's side of the `pled` terminal command offer (macOS app bundle only).

use gpui::{AppContext as _, Context, Window};

use crate::app::gui_prefs::load_cli_offered;
use crate::cli_install::{self, CliStatus};
use crate::embed::Hosting;

use super::cli_dialog::{CliDialog, CliDialogEvent};
use super::layout::ActiveView;
use super::root::Shell;

impl Shell {
    /// Decides once per run whether to offer the command: standalone app, started from a bundle,
    /// never offered before, nothing there yet. Waits until the app is settled (a model is
    /// configured and a session is up), so the card never covers the first-run screen; a person
    /// who skips onboarding is offered it on a later start.
    pub(super) fn maybe_offer_cli(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cli_offer_checked || !matches!(self.hosting, Hosting::Standalone) {
            return;
        }
        let app = self.app.read(cx);
        if app.awaiting_model() || app.core.session.meta.is_none() {
            return;
        }
        self.cli_offer_checked = true;
        let Some(bin) = cli_install::current_bundle_binary() else {
            return;
        };
        let offered = load_cli_offered(&app.core.paths);
        let status: CliStatus = cli_install::status(&bin);
        if !cli_install::should_offer(offered, &status) {
            return;
        }
        // Remembered when the card opens: closing it any way is "Not now", Settings has the rest.
        app.persist_cli_offered();
        self.open_cli_dialog(bin, window, cx);
    }

    fn open_cli_dialog(
        &mut self,
        bin: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cli_prior_focus = window.focused(cx);
        let take_focus = self.may_move_focus(window, cx);
        let dialog = cx.new(|cx| CliDialog::new(bin, take_focus, window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |this, _, ev: &CliDialogEvent, window, cx| match ev {
                CliDialogEvent::Close => this.close_cli_dialog(window, cx),
            },
        );
        self.cli_dialog = Some(dialog);
        self.cli_sub = Some(sub);
        cx.notify();
    }

    pub(super) fn close_cli_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cli_dialog = None;
        self.cli_sub = None;
        if let Some(handle) = self.cli_prior_focus.take() {
            window.focus(&handle, cx);
        } else if self.active_view == ActiveView::Chat && self.first_run.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }
}
