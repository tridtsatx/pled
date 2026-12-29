//! Inline masked API-key editor and custom OpenAI-compatible provider form for [`FirstRunView`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, Window, div, px};
use pled_harness_i18n::{key, t};

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText};

use super::first_run::{FirstRunEvent, FirstRunFocusId, FirstRunView, focus_stop_wrap};
use super::provider_auth_logic::{
    AuthSaveOutcome, ProviderAuthFormState, validate_api_key_input, validate_custom_provider_form,
};

/// Holds the active provider-auth form state and `InlineInput` entities for onboarding Step 1.
#[derive(Default)]
pub(super) struct FirstRunProviderAuth {
    pub(super) state: ProviderAuthFormState,
    api_key_input: Option<Entity<InlineInput>>,
    custom_id_input: Option<Entity<InlineInput>>,
    custom_url_input: Option<Entity<InlineInput>>,
    custom_key_input: Option<Entity<InlineInput>>,
    custom_model_input: Option<Entity<InlineInput>>,
}

impl FirstRunProviderAuth {
    fn clear_entities(&mut self, window: &Window, cx: &mut Context<FirstRunView>) {
        for slot in [
            &mut self.api_key_input,
            &mut self.custom_id_input,
            &mut self.custom_url_input,
            &mut self.custom_key_input,
            &mut self.custom_model_input,
        ] {
            if let Some(entity) = slot.take() {
                entity.update(cx, |input, cx| input.clear(window, cx));
            }
        }
    }
}

impl FirstRunView {
    /// Opens the inline masked API-key input for `provider_id` in onboarding Step 1.
    pub(super) fn open_api_key_input(
        &mut self,
        provider_id: String,
        provider_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_auth.clear_entities(window, cx);
        self.provider_auth
            .state
            .open_api_key(provider_id, provider_name);

        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let input = cx.new(|cx| {
            InlineInput::localized(key!("settings-provider-auth-api-key-placeholder"), cx)
                .masked(true)
                .on_change(move |_text, _window, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            if this.provider_auth.state.clear_error() {
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit(move |_text, _window, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.submit_api_key_input(cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| {
                            this.close_provider_auth_form(window, cx);
                            window.focus(&this.focus_handle(cx), cx);
                        });
                    }
                })
        });
        input.focus_handle(cx).focus(window, cx);
        self.provider_auth.api_key_input = Some(input);
        cx.notify();
    }

    /// Opens the inline custom OpenAI-compatible provider form in onboarding Step 1.
    pub(super) fn open_custom_provider_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_auth.clear_entities(window, cx);
        self.provider_auth.state.open_custom(None);

        let id_input = self.make_custom_field(
            key!("settings-provider-auth-custom-id-placeholder"),
            false,
            cx,
        );
        let url_input = self.make_custom_field(
            key!("settings-provider-auth-custom-url-placeholder"),
            false,
            cx,
        );
        let key_input =
            self.make_custom_field(key!("settings-provider-auth-api-key-placeholder"), true, cx);
        let model_input = self.make_custom_field(
            key!("settings-provider-auth-custom-model-placeholder"),
            false,
            cx,
        );

        id_input.focus_handle(cx).focus(window, cx);
        self.provider_auth.custom_id_input = Some(id_input);
        self.provider_auth.custom_url_input = Some(url_input);
        self.provider_auth.custom_key_input = Some(key_input);
        self.provider_auth.custom_model_input = Some(model_input);
        cx.notify();
    }

    fn make_custom_field(
        &self,
        placeholder: &'static str,
        masked: bool,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        cx.new(|cx| {
            InlineInput::localized(placeholder, cx)
                .masked(masked)
                .on_change(move |_text, _window, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            if this.provider_auth.state.clear_error() {
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit(move |_text, _window, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.submit_custom_provider_form(cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| {
                            this.close_provider_auth_form(window, cx);
                            window.focus(&this.focus_handle(cx), cx);
                        });
                    }
                })
        })
    }

    pub(super) fn close_provider_auth_form(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.provider_auth.state.is_open() {
            return;
        }
        self.provider_auth.clear_entities(window, cx);
        self.provider_auth.state.close();
        cx.notify();
    }

    /// Applies an async daemon save outcome to the onboarding provider form.
    pub fn apply_auth_save_outcome(
        &mut self,
        outcome: &AuthSaveOutcome,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_auth.state.apply_save_outcome(outcome) {
            if !self.provider_auth.state.is_open() {
                self.provider_auth.clear_entities(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn submit_api_key_input(&mut self, cx: &mut Context<Self>) {
        let ProviderAuthFormState::ApiKey(form) = &self.provider_auth.state else {
            return;
        };
        let provider = form.provider_id.clone();
        let raw_key = self
            .provider_auth
            .api_key_input
            .as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default();

        let key = match validate_api_key_input(&raw_key) {
            Ok(k) => k,
            Err(err) => {
                self.provider_auth.state.set_error(err.to_string());
                cx.notify();
                return;
            }
        };

        if !self.provider_auth.state.begin_submit(None) {
            return;
        }
        cx.notify();
        cx.emit(FirstRunEvent::SaveApiKey { provider, key });
    }

    pub(super) fn submit_custom_provider_form(&mut self, cx: &mut Context<Self>) {
        if !self.provider_auth.state.is_custom_open() {
            return;
        }
        let raw_id = self
            .provider_auth
            .custom_id_input
            .as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default();
        let raw_url = self
            .provider_auth
            .custom_url_input
            .as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default();
        let raw_key = self
            .provider_auth
            .custom_key_input
            .as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default();
        let raw_model = self
            .provider_auth
            .custom_model_input
            .as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default();

        let draft = match validate_custom_provider_form(&raw_id, &raw_url, &raw_key, &raw_model) {
            Ok(d) => d,
            Err(err) => {
                self.provider_auth.state.set_error(err.to_string());
                cx.notify();
                return;
            }
        };

        if !self
            .provider_auth
            .state
            .begin_submit(Some(draft.id.clone()))
        {
            return;
        }
        cx.notify();
        cx.emit(FirstRunEvent::SaveCustomProvider {
            draft,
            is_new: true,
        });
    }
}

pub(super) fn render_first_run_auth_form(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> Option<AnyElement> {
    match &view.provider_auth.state {
        ProviderAuthFormState::Closed => None,
        ProviderAuthFormState::ApiKey(form) => {
            let input = view.provider_auth.api_key_input.clone()?;
            let submitting = form.submitting;
            let error = form.error.clone();
            let save_label = if submitting {
                t!("settings-provider-auth-button-validating")
            } else {
                t!("settings-provider-auth-button-save")
            };
            let heading = t!(
                "settings-first-run-auth-api-key-heading",
                provider = &form.provider_name
            );
            let save_raw = Button::new("fr-apikey-save", save_label)
                .primary()
                .small()
                .disabled(submitting)
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.submit_api_key_input(cx);
                }))
                .into_any_element();
            let save_btn = if submitting {
                save_raw
            } else {
                focus_stop_wrap(
                    FirstRunFocusId::ApiKeySave,
                    view,
                    theme.radii.md,
                    theme,
                    cx,
                    save_raw,
                )
            };
            let cancel_btn = focus_stop_wrap(
                FirstRunFocusId::ApiKeyCancel,
                view,
                theme.radii.md,
                theme,
                cx,
                Button::new(
                    "fr-apikey-cancel",
                    t!("settings-provider-auth-button-cancel"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_provider_auth_form(window, cx);
                }))
                .into_any_element(),
            );

            Some(
                div()
                    .w_full()
                    .max_w(px(460.0))
                    .mt(theme.spacing.s4)
                    .p(theme.spacing.s12)
                    .bg(theme.surface)
                    .border(theme.borders.thin)
                    .border_color(theme.line_strong)
                    .rounded(theme.radii.sm)
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s6)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(heading),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(div().flex_1().min_w(px(180.0)).child(input))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(theme.spacing.s6)
                                    .child(save_btn)
                                    .child(cancel_btn),
                            ),
                    )
                    .when_some(error, |this, err| {
                        this.child(
                            ErrorText::new("fr-apikey-err", &err)
                                .color(theme.red)
                                .text_size(theme.font_sizes.fs_11),
                        )
                    })
                    .into_any_element(),
            )
        }
        ProviderAuthFormState::Custom(form) => {
            let id_input = view.provider_auth.custom_id_input.clone()?;
            let url_input = view.provider_auth.custom_url_input.clone()?;
            let key_input = view.provider_auth.custom_key_input.clone()?;
            let model_input = view.provider_auth.custom_model_input.clone()?;
            let submitting = form.submitting;
            let error = form.error.clone();
            let save_label = if submitting {
                t!("settings-provider-auth-button-validating")
            } else {
                t!("settings-provider-auth-button-save")
            };
            let save_raw = Button::new("fr-custom-save", save_label)
                .primary()
                .small()
                .disabled(submitting)
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.submit_custom_provider_form(cx);
                }))
                .into_any_element();
            let save_btn = if submitting {
                save_raw
            } else {
                focus_stop_wrap(
                    FirstRunFocusId::CustomSave,
                    view,
                    theme.radii.md,
                    theme,
                    cx,
                    save_raw,
                )
            };
            let cancel_btn = focus_stop_wrap(
                FirstRunFocusId::CustomCancel,
                view,
                theme.radii.md,
                theme,
                cx,
                Button::new(
                    "fr-custom-cancel",
                    t!("settings-provider-auth-button-cancel"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_provider_auth_form(window, cx);
                }))
                .into_any_element(),
            );

            Some(
                div()
                    .w_full()
                    .max_w(px(460.0))
                    .mt(theme.spacing.s4)
                    .p(theme.spacing.s12)
                    .bg(theme.surface)
                    .border(theme.borders.thin)
                    .border_color(theme.line_strong)
                    .rounded(theme.radii.sm)
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(t!("settings-provider-auth-custom-add-title")),
                    )
                    .child(field_row(
                        t!("settings-provider-auth-field-provider-id"),
                        id_input,
                        theme,
                    ))
                    .child(field_row(
                        t!("settings-provider-auth-field-base-url"),
                        url_input,
                        theme,
                    ))
                    .child(field_row(
                        t!("settings-provider-auth-field-api-key"),
                        key_input,
                        theme,
                    ))
                    .child(field_row(
                        t!("settings-provider-auth-field-default-model"),
                        model_input,
                        theme,
                    ))
                    .when_some(error, |this, err| {
                        this.child(
                            ErrorText::new("fr-custom-err", &err)
                                .color(theme.red)
                                .text_size(theme.font_sizes.fs_11),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(save_btn)
                            .child(cancel_btn),
                    )
                    .into_any_element(),
            )
        }
    }
}

fn field_row(label: String, input: Entity<InlineInput>, theme: &Theme) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(label),
        )
        .child(div().w_full().min_w_0().child(input))
        .into_any_element()
}
