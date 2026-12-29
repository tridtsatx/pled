//! Credential-independent provider privacy and individual model overrides.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, Window, div};
use pled_harness_i18n::t;
use pled_harness_types::ModelTier;

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText, SegmentedControl, SegmentedOption};

use super::provider_auth_logic::AuthSaveOutcome;
use super::provider_overrides_logic::{ProviderOverridesDraft, model_suggestions};
use super::settings::SettingsView;
use super::settings_logic::SettingsAction;

#[cfg(test)]
#[path = "settings_provider_overrides_tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct ProviderOverridesState {
    pub(super) open: Option<Editor>,
}

pub(super) struct Editor {
    draft: ProviderOverridesDraft,
    model_input: Entity<InlineInput>,
    submitting: bool,
    error: Option<String>,
}

impl ProviderOverridesState {
    pub(super) fn is_open_for(&self, provider: &str) -> bool {
        self.open
            .as_ref()
            .is_some_and(|e| e.draft.provider == provider)
    }

    pub(super) fn is_submitting(&self) -> bool {
        self.open.as_ref().is_some_and(|e| e.submitting)
    }

    pub(super) fn close(&mut self) {
        self.open = None;
    }
}

impl SettingsView {
    pub(super) fn open_provider_overrides(
        &mut self,
        provider: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_auth.state.is_submitting() || self.provider_overrides.is_submitting() {
            return;
        }
        self.close_provider_auth_form(window, cx);
        self.close_proxy_editor(cx);
        let weak = cx.weak_entity();
        let submit = weak.clone();
        let cancel = weak.clone();
        let model_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("settings-provider-overrides-model-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| this.select_override_model(text, cx));
                }
            })
            .on_submit(move |_text, _window, cx| {
                if let Some(view) = submit.upgrade() {
                    view.update(cx, |this, cx| this.save_provider_overrides(cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(view) = cancel.upgrade() {
                    view.update(cx, |this, cx| {
                        if !this.provider_overrides.is_submitting() {
                            this.provider_overrides.close();
                            this.restore_focus(window, cx);
                            cx.notify();
                        }
                    });
                }
            })
        });
        model_input.focus_handle(cx).focus(window, cx);
        self.provider_overrides.open = Some(Editor {
            draft: ProviderOverridesDraft::from_config(&provider, "", &self.config),
            model_input,
            submitting: false,
            error: None,
        });
        cx.notify();
    }

    fn select_override_model(&mut self, model: &str, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.provider_overrides.open else {
            return;
        };
        if editor.submitting {
            return;
        }
        let selected =
            ProviderOverridesDraft::from_config(&editor.draft.provider, model.trim(), &self.config);
        editor.draft.model = selected.model;
        editor.draft.tier = selected.tier;
        editor.draft.model_zdr = selected.model_zdr;
        editor.error = None;
        cx.notify();
    }

    fn save_provider_overrides(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.provider_overrides.open else {
            return;
        };
        if editor.submitting {
            return;
        }
        editor.submitting = true;
        editor.error = None;
        let draft = editor.draft.clone();
        self.emit_action(SettingsAction::SaveProviderOverrides(draft), cx);
        cx.notify();
    }

    fn reset_provider_overrides(&mut self, manual_zdr: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.provider_overrides.open {
            if editor.submitting {
                return;
            }
            if manual_zdr {
                editor.draft.zdr = None;
                editor.draft.model_zdr = None;
            }
            editor.draft.tier = None;
        }
        self.save_provider_overrides(cx);
    }

    pub(super) fn apply_overrides_save_outcome(
        &mut self,
        outcome: &AuthSaveOutcome,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.provider_overrides.open else {
            return;
        };
        let provider = match outcome {
            AuthSaveOutcome::Saved { provider } | AuthSaveOutcome::Failed { provider, .. } => {
                provider
            }
        };
        if !editor.submitting || editor.draft.provider != *provider {
            return;
        }
        match outcome {
            AuthSaveOutcome::Saved { .. } => self.provider_overrides.close(),
            AuthSaveOutcome::Failed { message, .. } => {
                editor.submitting = false;
                editor.error = Some(message.clone());
            }
        }
        cx.notify();
    }
}

fn zdr_options() -> Vec<SegmentedOption<Option<bool>>> {
    vec![
        SegmentedOption::new(None, t!("settings-provider-overrides-auto")),
        SegmentedOption::new(Some(true), t!("settings-provider-overrides-zdr-yes")),
        SegmentedOption::new(Some(false), t!("settings-provider-overrides-zdr-no")),
    ]
}

/// Renders the compact `"Model & privacy…"` trigger button for the card header action bar.
pub(super) fn render_provider_overrides_button(
    view: &SettingsView,
    ix: usize,
    provider: &str,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    if view.provider_overrides.is_open_for(provider) {
        return None;
    }
    let provider = provider.to_owned();
    Some(
        Button::new(
            ("settings-overrides-open", ix),
            t!("settings-provider-overrides-open"),
        )
        .ghost()
        .small()
        .disabled(
            view.provider_auth.state.is_submitting() || view.provider_overrides.is_submitting(),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_provider_overrides(provider.clone(), window, cx);
        }))
        .into_any_element(),
    )
}

/// Renders the expanded inline model/privacy overrides editor when open for `provider`.
pub(super) fn render_provider_overrides_editor(
    view: &SettingsView,
    ix: usize,
    provider: &str,
    manual_zdr: bool,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let editor = view
        .provider_overrides
        .open
        .as_ref()
        .filter(|e| e.draft.provider == provider)?;
    let disabled = editor.submitting;
    let suggestions = model_suggestions(
        &view.config,
        &view.input.models,
        provider,
        &editor.draft.model,
    );
    let suggestions: Vec<_> = suggestions
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let id = id.to_owned();
            Button::new(("settings-overrides-model-suggestion", index), id.clone())
                .ghost()
                .small()
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let input = this
                        .provider_overrides
                        .open
                        .as_ref()
                        .map(|e| e.model_input.clone());
                    if let Some(input) = input {
                        input.update(cx, |input, cx| input.set_text(id.clone(), window, cx));
                        this.select_override_model(&id, cx);
                    }
                }))
                .into_any_element()
        })
        .collect();
    let mut tier_options = vec![SegmentedOption::new(
        None,
        t!("settings-provider-overrides-auto"),
    )];
    tier_options.extend(ModelTier::ALL.into_iter().map(|tier| {
        let label = match tier {
            ModelTier::Frontier => t!("overlay-models-tier-frontier"),
            ModelTier::Standard => t!("overlay-models-tier-standard"),
            ModelTier::Flash => t!("overlay-models-tier-flash"),
            ModelTier::Nano => t!("overlay-models-tier-nano"),
        };
        SegmentedOption::new(Some(tier), label)
    }));
    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .pt(theme.spacing.s6)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .when(manual_zdr, |el| {
                el.child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-provider-overrides-provider-zdr")),
                )
                .child(
                    SegmentedControl::new(
                        ("settings-overrides-provider-zdr", ix),
                        zdr_options(),
                        editor.draft.zdr,
                    )
                    .disabled(disabled)
                    .on_change(cx.listener(
                        |this, value: &Option<bool>, _, cx| {
                            if let Some(editor) = &mut this.provider_overrides.open {
                                editor.draft.zdr = *value;
                            }
                            cx.notify();
                        },
                    )),
                )
            })
            .child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-provider-overrides-model")),
            )
            .child(editor.model_input.clone())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(theme.spacing.s4)
                    .children(suggestions),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-provider-overrides-tier")),
            )
            .child(
                div()
                    .id(("settings-overrides-tier-scroll", ix))
                    .w_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(
                        SegmentedControl::new(
                            ("settings-overrides-tier", ix),
                            tier_options,
                            editor.draft.tier,
                        )
                        .disabled(disabled || editor.draft.model.is_empty())
                        .on_change(cx.listener(
                            |this, tier: &Option<ModelTier>, _, cx| {
                                if let Some(editor) = &mut this.provider_overrides.open {
                                    editor.draft.tier = *tier;
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .when(manual_zdr, |el| {
                el.child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-provider-overrides-model-zdr")),
                )
                .child(
                    SegmentedControl::new(
                        ("settings-overrides-model-zdr", ix),
                        zdr_options(),
                        editor.draft.model_zdr,
                    )
                    .disabled(disabled || editor.draft.model.is_empty())
                    .on_change(cx.listener(
                        |this, value: &Option<bool>, _, cx| {
                            if let Some(editor) = &mut this.provider_overrides.open {
                                editor.draft.model_zdr = *value;
                            }
                            cx.notify();
                        },
                    )),
                )
            })
            .when(!manual_zdr, |el| {
                el.child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-provider-overrides-fixed-policy")),
                )
            })
            .child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-provider-overrides-policy-hint")),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-provider-overrides-save-hint")),
            )
            .when_some(editor.error.clone(), |el, error| {
                el.child(
                    ErrorText::new(("settings-overrides-error", ix), &error)
                        .color(theme.red)
                        .text_size(theme.font_sizes.fs_11),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(theme.spacing.s6)
                    .child(
                        Button::new(
                            ("settings-overrides-save", ix),
                            t!("settings-provider-auth-button-save"),
                        )
                        .primary()
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, _, cx| this.save_provider_overrides(cx))),
                    )
                    .child(
                        Button::new(
                            ("settings-overrides-reset", ix),
                            t!("settings-provider-overrides-reset"),
                        )
                        .ghost()
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reset_provider_overrides(manual_zdr, cx);
                        })),
                    )
                    .child(
                        Button::new(
                            ("settings-overrides-cancel", ix),
                            t!("settings-provider-auth-button-cancel"),
                        )
                        .ghost()
                        .small()
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.provider_overrides.close();
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element(),
    )
}
