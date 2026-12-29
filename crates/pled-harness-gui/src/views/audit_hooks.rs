//! Test-only state helpers for `crate::visual_audit::views_tests`.

use std::path::PathBuf;

use gpui::{Context, Window};

use crate::cli_install::CliStatus;

use super::{FirstRunView, SettingsView};

impl SettingsView {
    pub(crate) fn audit_open_api_key(
        &mut self,
        provider_id: &str,
        provider_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_api_key_input(provider_id.to_owned(), provider_name.to_owned(), window, cx);
    }

    pub(crate) fn audit_open_custom_provider(
        &mut self,
        editing_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_custom_provider_form(editing_id.map(str::to_owned), window, cx);
    }

    pub(crate) fn audit_open_provider_overrides(
        &mut self,
        provider_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_provider_overrides(provider_id.to_owned(), window, cx);
    }

    pub(crate) fn audit_open_share_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_share_setup(window, cx);
    }

    pub(crate) fn audit_set_privacy_what_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.privacy.what_open = open;
        cx.notify();
    }

    pub(crate) fn audit_set_cli_mock(
        &mut self,
        bin: PathBuf,
        status: CliStatus,
        offer_user: bool,
        show_path_line: bool,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.cli.requested = true;
        self.cli.bin = Some(bin);
        self.cli.status = Some(status);
        self.cli.offer_user = offer_user;
        self.cli.show_path_line = show_path_line;
        self.cli.message = message;
        cx.notify();
    }

    pub(crate) fn audit_scroll_main_to(&mut self, y: f32, cx: &mut Context<Self>) {
        self.main_scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(y)));
        cx.notify();
    }
}

impl FirstRunView {
    pub(crate) fn audit_open_api_key(
        &mut self,
        provider_id: &str,
        provider_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_api_key_input(provider_id.to_owned(), provider_name.to_owned(), window, cx);
    }

    pub(crate) fn audit_open_custom_provider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_custom_provider_form(window, cx);
    }

    pub(crate) fn audit_set_providers_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.providers_expanded = expanded;
        cx.notify();
    }

    pub(crate) fn audit_set_provider_picker_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.provider_picker_open = open;
        cx.notify();
    }

    pub(crate) fn audit_set_telemetry_details_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.telemetry_details_open = open;
        cx.notify();
    }
}
