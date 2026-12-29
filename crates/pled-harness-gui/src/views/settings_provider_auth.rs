//! Inline masked API-key editor and custom OpenAI-compatible provider form for [`SettingsView`].

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, Window, div, px};
use pled_harness_i18n::{key, t};

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText};

use super::provider_auth_logic::{
    AuthSaveOutcome, ProviderAuthFormState, SignInMode, validate_api_key_input,
    validate_custom_provider_edit,
};
use super::settings::SettingsView;
use super::settings_logic::{ProviderRowAction, SettingsAction};

/// Holds the active provider-auth form state and its lazily created `InlineInput` entities.
#[derive(Default)]
pub(super) struct ProviderAuthInputs {
    pub(super) state: ProviderAuthFormState,
    api_key_input: Option<Entity<InlineInput>>,
    custom_id_input: Option<Entity<InlineInput>>,
    custom_url_input: Option<Entity<InlineInput>>,
    custom_key_input: Option<Entity<InlineInput>>,
    custom_model_input: Option<Entity<InlineInput>>,
}

impl ProviderAuthInputs {
    fn clear_entities(&mut self, window: &Window, cx: &mut Context<SettingsView>) {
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

impl SettingsView {
    /// Opens the inline masked API-key input inside the row for `provider_id`.
    pub(super) fn open_api_key_input(
        &mut self,
        provider_id: String,
        provider_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_overrides.is_submitting() || self.provider_auth.state.is_submitting() {
            return;
        }
        self.provider_overrides.close();
        self.close_proxy_editor(cx);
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
                            this.restore_focus(window, cx);
                        });
                    }
                })
        });
        input.focus_handle(cx).focus(window, cx);
        self.provider_auth.api_key_input = Some(input);
        cx.notify();
    }

    /// Opens the small custom OpenAI-compatible provider form (optionally pre-filled for `editing_id`).
    pub(super) fn open_custom_provider_form(
        &mut self,
        editing_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_overrides.is_submitting() || self.provider_auth.state.is_submitting() {
            return;
        }
        self.provider_overrides.close();
        self.close_proxy_editor(cx);
        self.provider_auth.clear_entities(window, cx);

        let existing = editing_id
            .as_deref()
            .and_then(|id| self.config.providers.get(id));
        let seed_id = editing_id.clone().unwrap_or_default();
        let seed_url = existing.map(|c| c.base_url.clone()).unwrap_or_default();
        let seed_model = existing
            .and_then(|c| c.default_model.clone())
            .unwrap_or_default();

        self.provider_auth.state.open_custom(editing_id);

        let id_input = self.make_custom_field(
            key!("settings-provider-auth-custom-id-placeholder"),
            &seed_id,
            false,
            window,
            cx,
        );
        let url_input = self.make_custom_field(
            key!("settings-provider-auth-custom-url-placeholder"),
            &seed_url,
            false,
            window,
            cx,
        );
        let key_input = self.make_custom_field(
            key!("settings-provider-auth-api-key-placeholder"),
            "",
            true,
            window,
            cx,
        );
        let model_input = self.make_custom_field(
            key!("settings-provider-auth-custom-model-placeholder"),
            &seed_model,
            false,
            window,
            cx,
        );

        if seed_id.is_empty() {
            id_input.focus_handle(cx).focus(window, cx);
        } else {
            key_input.focus_handle(cx).focus(window, cx);
        }

        self.provider_auth.custom_id_input = Some(id_input);
        self.provider_auth.custom_url_input = Some(url_input);
        self.provider_auth.custom_key_input = Some(key_input);
        self.provider_auth.custom_model_input = Some(model_input);
        cx.notify();
    }

    fn make_custom_field(
        &self,
        placeholder: &'static str,
        initial: &str,
        masked: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let initial = initial.to_owned();
        cx.new(|cx| {
            let mut input = InlineInput::localized(placeholder, cx)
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
                            this.restore_focus(window, cx);
                        });
                    }
                });
            if !initial.is_empty() {
                input.set_text(initial, window, cx);
            }
            input
        })
    }

    /// Closes any open inline API-key or custom-provider form and clears its secret inputs.
    pub(super) fn close_provider_auth_form(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.provider_auth.state.is_open() {
            return;
        }
        self.provider_auth.clear_entities(window, cx);
        self.provider_auth.state.close();
        cx.notify();
    }

    /// Applies an async daemon save outcome (closing on success, showing inline error on failure).
    pub fn apply_auth_save_outcome(
        &mut self,
        outcome: &AuthSaveOutcome,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_overrides_save_outcome(outcome, cx);
        if self.provider_auth.state.apply_save_outcome(outcome) {
            if !self.provider_auth.state.is_open() {
                self.provider_auth.clear_entities(window, cx);
            }
            cx.notify();
        }
    }

    fn read_field(&self, slot: &Option<Entity<InlineInput>>, cx: &Context<Self>) -> String {
        slot.as_ref()
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default()
    }

    pub(super) fn submit_api_key_input(&mut self, cx: &mut Context<Self>) {
        let ProviderAuthFormState::ApiKey(form) = &self.provider_auth.state else {
            return;
        };
        let provider = form.provider_id.clone();
        let raw_key = self.read_field(&self.provider_auth.api_key_input, cx);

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
        self.emit_action(SettingsAction::SaveApiKey { provider, key }, cx);
    }

    pub(super) fn submit_custom_provider_form(&mut self, cx: &mut Context<Self>) {
        let ProviderAuthFormState::Custom(form) = &self.provider_auth.state else {
            return;
        };
        let editing_id = form.editing_id.clone();
        let is_new = editing_id.is_none();
        let raw_id = self.read_field(&self.provider_auth.custom_id_input, cx);
        let raw_url = self.read_field(&self.provider_auth.custom_url_input, cx);
        let raw_key = self.read_field(&self.provider_auth.custom_key_input, cx);
        let raw_model = self.read_field(&self.provider_auth.custom_model_input, cx);

        if is_new && self.config.providers.contains_key(raw_id.trim()) {
            self.provider_auth
                .state
                .set_error(t!("settings-provider-error-existing-id"));
            cx.notify();
            return;
        }
        let draft = match validate_custom_provider_edit(
            editing_id.as_deref(),
            &raw_id,
            &raw_url,
            &raw_key,
            &raw_model,
        ) {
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
        self.emit_action(SettingsAction::SaveCustomProvider { draft, is_new }, cx);
    }
}

pub(super) fn render_inline_api_key_editor(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let ProviderAuthFormState::ApiKey(form) = &view.provider_auth.state else {
        return None;
    };
    let input = view.provider_auth.api_key_input.clone()?;
    let submitting = form.submitting;
    let error = form.error.clone();
    let save_label = save_button_label(submitting);

    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .pt(theme.spacing.s8)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .child(
                div()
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
                            .child(
                                Button::new("settings-apikey-save", save_label)
                                    .primary()
                                    .small()
                                    .disabled(submitting)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.submit_api_key_input(cx);
                                    })),
                            )
                            .child(
                                Button::new(
                                    "settings-apikey-cancel",
                                    t!("settings-provider-auth-button-cancel"),
                                )
                                .ghost()
                                .small()
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.close_provider_auth_form(window, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .when_some(error, |this, err| {
                this.child(
                    ErrorText::new("settings-apikey-err", &err)
                        .color(theme.red)
                        .text_size(theme.font_sizes.fs_11),
                )
            })
            .into_any_element(),
    )
}

pub(super) fn render_custom_provider_form(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let ProviderAuthFormState::Custom(form) = &view.provider_auth.state else {
        return None;
    };
    let id_input = view.provider_auth.custom_id_input.clone()?;
    let url_input = view.provider_auth.custom_url_input.clone()?;
    let key_input = view.provider_auth.custom_key_input.clone()?;
    let model_input = view.provider_auth.custom_model_input.clone()?;

    let title = match &form.editing_id {
        Some(id) => t!("settings-provider-auth-custom-edit-title", id = id),
        None => t!("settings-provider-auth-custom-add-title"),
    };
    let submitting = form.submitting;
    let error = form.error.clone();
    let save_label = save_button_label(submitting);

    Some(
        div()
            .w_full()
            .mt(theme.spacing.s6)
            .p(theme.spacing.s12)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.md)
            .bg(theme.surface)
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .child(title),
            )
            .child(form_field_row(
                t!("settings-provider-auth-field-provider-id"),
                id_input,
                theme,
            ))
            .child(form_field_row(
                t!("settings-provider-auth-field-base-url"),
                url_input,
                theme,
            ))
            .child(form_field_row(
                if form.editing_id.is_some() {
                    t!("settings-provider-auth-field-api-key-unchanged")
                } else {
                    t!("settings-provider-auth-field-api-key")
                },
                key_input,
                theme,
            ))
            .child(form_field_row(
                t!("settings-provider-auth-field-default-model"),
                model_input,
                theme,
            ))
            .when_some(error, |this, err| {
                this.child(
                    ErrorText::new("settings-custom-prov-err", &err)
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
                    .pt(theme.spacing.s4)
                    .child(
                        Button::new("settings-custom-prov-save", save_label)
                            .primary()
                            .small()
                            .disabled(submitting)
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.submit_custom_provider_form(cx);
                            })),
                    )
                    .child(
                        Button::new(
                            "settings-custom-prov-cancel",
                            t!("settings-provider-auth-button-cancel"),
                        )
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_provider_auth_form(window, cx);
                        })),
                    ),
            )
            .into_any_element(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_provider_row_actions(
    ix: usize,
    action: ProviderRowAction,
    sign_in_mode: SignInMode,
    is_custom_config: bool,
    auth_kind: String,
    id_edit: String,
    name_edit: String,
    id_auth: String,
    name_auth: String,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    match action {
        ProviderRowAction::ExternalCli => div().into_any_element(),
        ProviderRowAction::LocalNoSignIn => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(
                Button::new(
                    ("settings-prov-edit", ix),
                    t!("settings-provider-auth-button-edit"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.emit_action(SettingsAction::EditProvider(id_edit.clone()), cx);
                })),
            )
            .into_any_element(),
        ProviderRowAction::SignedIn => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(
                Button::new(
                    ("settings-prov-edit", ix),
                    t!("settings-provider-auth-button-edit"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if is_custom_config {
                        this.open_custom_provider_form(Some(id_edit.clone()), window, cx);
                    } else if auth_kind == "api_key" {
                        this.open_api_key_input(id_edit.clone(), name_edit.clone(), window, cx);
                    } else {
                        this.emit_action(SettingsAction::EditProvider(id_edit.clone()), cx);
                    }
                })),
            )
            .child(
                Button::new(
                    ("settings-prov-out", ix),
                    t!("settings-provider-auth-button-sign-out"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.emit_action(SettingsAction::SignOutProvider(id_auth.clone()), cx);
                })),
            )
            .into_any_element(),
        ProviderRowAction::SignedOut => {
            let label = if matches!(sign_in_mode, SignInMode::ApiKeyInline) {
                t!("settings-provider-auth-button-add-api-key")
            } else {
                t!("settings-provider-auth-button-sign-in")
            };
            Button::new(("settings-prov-in", ix), label)
                .primary()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| match sign_in_mode {
                    SignInMode::ApiKeyInline => {
                        this.open_api_key_input(id_auth.clone(), name_auth.clone(), window, cx)
                    }
                    SignInMode::CustomForm => this.open_custom_provider_form(None, window, cx),
                    SignInMode::OAuth => {
                        this.emit_action(SettingsAction::SignInProvider(id_auth.clone()), cx)
                    }
                    SignInMode::FreeProvider | SignInMode::ExternalCli | SignInMode::None => {}
                }))
                .into_any_element()
        }
    }
}

/// Label of the primary save button: "Save", or "Validating…" while a save is in flight.
fn save_button_label(submitting: bool) -> String {
    if submitting {
        t!("settings-provider-auth-button-validating")
    } else {
        t!("settings-provider-auth-button-save")
    }
}

fn form_field_row(label: String, input: Entity<InlineInput>, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(label),
        )
        .child(input)
        .into_any_element()
}
