//! Step 1 of [`super::FirstRunView`]: connect a model provider (optional): one "Add provider"
//! button that opens the provider picker.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use pled_harness_i18n::t;

use crate::theme::Theme;
use crate::widgets::Button;

use super::external_cli_auth::{classify_external_cli_row, render_first_run_external_cli_list};
use super::first_run::{
    FirstRunEvent, FirstRunFocusId, FirstRunProviderOption, FirstRunSelectedProvider, FirstRunView,
    focus_stop_wrap,
};
use super::first_run_provider_auth::render_first_run_auth_form;
use super::first_run_steps::render_step_row;
use super::provider_auth_logic::{
    FREE_PROVIDER_ID, FREE_PROVIDER_NAME, SignInMode, classify_sign_in_mode,
};

fn activate_option(
    view: &mut FirstRunView,
    opt: FirstRunProviderOption,
    window: &mut Window,
    cx: &mut Context<FirstRunView>,
) {
    let mode = if opt.is_custom_endpoint {
        SignInMode::CustomForm
    } else {
        classify_sign_in_mode(&opt.auth_kind, &opt.id)
    };
    match mode {
        SignInMode::CustomForm => view.open_custom_provider_form(window, cx),
        SignInMode::ApiKeyInline => {
            view.open_api_key_input(opt.id, opt.display_name.to_string(), window, cx);
        }
        SignInMode::OAuth => cx.emit(FirstRunEvent::ConnectProvider(opt.id)),
        SignInMode::FreeProvider => {
            view.input.selected_provider = Some(FirstRunSelectedProvider {
                id: FREE_PROVIDER_ID.to_owned(),
                name: FREE_PROVIDER_NAME.into(),
                available_models: None,
            });
            cx.emit(FirstRunEvent::UseFreeModels);
            cx.notify();
        }
        SignInMode::ExternalCli | SignInMode::None => {}
    }
}

/// Activates the always-visible option at `ix`.
pub(super) fn activate_first_run_option(
    view: &mut FirstRunView,
    ix: usize,
    window: &mut Window,
    cx: &mut Context<FirstRunView>,
) {
    if let Some(opt) = view.input.provider_options.get(ix).cloned() {
        activate_option(view, opt, window, cx);
    }
}

/// Activates the option at `ix` of the "More providers" list.
pub(super) fn activate_more_provider_option(
    view: &mut FirstRunView,
    ix: usize,
    window: &mut Window,
    cx: &mut Context<FirstRunView>,
) {
    if let Some(opt) = view.input.more_provider_options.get(ix).cloned() {
        activate_option(view, opt, window, cx);
    }
}

impl FirstRunView {
    pub(super) fn toggle_more_providers(&mut self, cx: &mut Context<Self>) {
        self.providers_expanded = !self.providers_expanded;
        cx.notify();
    }

    pub(super) fn toggle_provider_picker(&mut self, cx: &mut Context<Self>) {
        self.provider_picker_open = !self.provider_picker_open;
        cx.notify();
    }

    /// "Change" on the connected provider: forget it and open the picker to pick another.
    pub(super) fn change_provider(&mut self, cx: &mut Context<Self>) {
        self.input.selected_provider = None;
        self.provider_picker_open = true;
        cx.emit(FirstRunEvent::ChangeProvider);
        cx.notify();
    }
}

/// Buttons of the provider list: the visible options, then (expanded) the rest, with the
/// "More providers" toggle just before the custom-endpoint entry, which stays last.
fn render_provider_buttons(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> Vec<AnyElement> {
    let options = view.input.provider_options.clone();
    let more = view.input.more_provider_options.clone();
    let expanded = view.providers_expanded;
    let mut buttons = Vec::with_capacity(options.len() + more.len() + 1);
    let mut toggle_placed = more.is_empty();

    for (ix, opt) in options.into_iter().enumerate() {
        if opt.is_custom_endpoint && !toggle_placed {
            buttons.extend(render_more_section(view, more.clone(), expanded, theme, cx));
            toggle_placed = true;
        }
        let mut btn = Button::new(("fr-provider", ix), opt.label);
        if opt.is_custom_endpoint {
            btn = btn.ghost();
        }
        let el = btn
            .on_click(cx.listener(move |this, _, window, cx| {
                activate_first_run_option(this, ix, window, cx);
            }))
            .into_any_element();
        buttons.push(focus_stop_wrap(
            FirstRunFocusId::ProviderOption(ix),
            view,
            theme.radii.md,
            theme,
            cx,
            el,
        ));
    }
    if !toggle_placed {
        buttons.extend(render_more_section(view, more, expanded, theme, cx));
    }
    buttons
}

fn render_more_section(
    view: &mut FirstRunView,
    more: Vec<FirstRunProviderOption>,
    expanded: bool,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(more.len() + 1);
    let count = more.len();
    if expanded {
        for (ix, opt) in more.into_iter().enumerate() {
            let el = Button::new(("fr-provider-more", ix), opt.label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    activate_more_provider_option(this, ix, window, cx);
                }))
                .into_any_element();
            out.push(focus_stop_wrap(
                FirstRunFocusId::MoreProviderOption(ix),
                view,
                theme.radii.md,
                theme,
                cx,
                el,
            ));
        }
    }
    let label = if expanded {
        t!("settings-first-run-provider-fewer-button")
    } else {
        t!("settings-first-run-provider-more-button", count = count)
    };
    let toggle = Button::new("fr-more-providers", label)
        .ghost()
        .on_click(cx.listener(|this, _, _window, cx| this.toggle_more_providers(cx)))
        .into_any_element();
    out.push(focus_stop_wrap(
        FirstRunFocusId::MoreProviders,
        view,
        theme.radii.md,
        theme,
        cx,
        toggle,
    ));
    out
}

fn dim_text(text: impl Into<gpui::SharedString>, theme: &Theme) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_13)
        .text_color(theme.fg_dim)
        .child(text.into())
}

pub(super) fn render_provider_step(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> AnyElement {
    let done = view.input.selected_provider.is_some();
    let title = div()
        .text_size(theme.font_sizes.fs_13)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_strong)
        .child(t!("settings-first-run-provider-title"))
        .into_any_element();

    let body = if let Some(provider) = view.input.selected_provider.clone() {
        let base_status = if provider.id == FREE_PROVIDER_ID {
            t!(
                "settings-first-run-provider-status-using",
                provider = &*provider.name
            )
        } else if let Some(ext) = view
            .input
            .external_cli_providers
            .iter()
            .find(|p| p.id == provider.id)
        {
            let pres = classify_external_cli_row(ext);
            t!(
                "settings-first-run-provider-status-external-cli",
                provider = &*provider.name,
                via = &pres.via_label,
                status = &pres.status_text
            )
        } else {
            t!(
                "settings-first-run-provider-status-signed-in",
                provider = &*provider.name
            )
        };
        let status_line = match provider.available_models {
            Some(count) => format!(
                "{base_status} {}",
                t!(
                    "settings-first-run-provider-models-available",
                    count = count
                )
            ),
            None => base_status,
        };
        let change_btn = Button::new(
            "fr-change-provider",
            t!("settings-first-run-provider-change-button"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(|this, _, _window, cx| this.change_provider(cx)))
        .into_any_element();
        let change_el = focus_stop_wrap(
            FirstRunFocusId::ProviderChange,
            view,
            theme.radii.md,
            theme,
            cx,
            change_btn,
        );
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s12)
            .child(div().flex_1().min_w_0().child(dim_text(status_line, theme)))
            .child(div().flex_shrink_0().child(change_el))
            .into_any_element()
    } else {
        let open = view.provider_picker_open;
        let label = if open {
            t!("settings-first-run-provider-hide-button")
        } else {
            t!("settings-first-run-provider-add-button")
        };
        let mut add_btn = Button::new("fr-add-provider", label)
            .on_click(cx.listener(|this, _, _window, cx| this.toggle_provider_picker(cx)));
        if open {
            add_btn = add_btn.ghost();
        }
        let add_el = focus_stop_wrap(
            FirstRunFocusId::ProviderAdd,
            view,
            theme.radii.md,
            theme,
            cx,
            add_btn.into_any_element(),
        );
        let mut col = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.s8)
            .child(dim_text(
                t!("settings-first-run-provider-privacy-note"),
                theme,
            ))
            .child(add_el);
        if open {
            let buttons = render_provider_buttons(view, theme, cx);
            let external_cli_list = render_first_run_external_cli_list(
                &view.input.external_cli_providers,
                view.copied_cli_provider.as_deref(),
                theme,
                cx,
            );
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .children(buttons),
            );
            col = col.children(external_cli_list);
        }
        // The key / custom-endpoint form belongs to a picker choice, so it follows the picker.
        col.children(render_first_run_auth_form(view, theme, cx))
            .into_any_element()
    };

    render_step_row(done, true, false, title, body, theme)
}
