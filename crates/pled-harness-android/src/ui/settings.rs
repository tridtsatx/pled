//! Host Settings / Onboarding sheet over existing daemon RPCs (§5.3):
//! - Providers & Auth (`ListAuth`, API key entry, OAuth `Login`/`CancelLogin` + browser launch)
//! - Models & Effort (`ListModels`, `RefreshModels`, `SetModel`, `SetEffort`)
//! - Permission Mode (`SetMode`: `build` / `auto` / `plan` — never silently bypasses)

use std::collections::BTreeMap;

use gpui::{Autocapitalize, Context, Entity, Window, div, prelude::*, px};
use pled_harness_types::{
    AuthState, Effort, LoginStage, Mode, ModelInfo, ModelRoute, ProviderAuthInfo,
};

use crate::app::Root;

use super::text_field::{FieldConfig, TextField, field};
use super::theme;
use super::widgets::{Tone, button, card, dot, label};

pub struct SettingsView {
    pub open: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub auth_providers: Vec<ProviderAuthInfo>,
    pub models: Vec<ModelInfo>,
    pub login_stages: BTreeMap<String, LoginStage>,
    pub active_login_provider: Option<String>,
    pub last_login_url: Option<(String, String)>,
    pub selected_provider: Option<String>,
    pub api_key_input: Entity<TextField>,
    pub current_mode: Mode,
    pub current_model: Option<ModelRoute>,
    pub current_effort: Effort,
}

impl SettingsView {
    pub fn new(cx: &mut Context<Root>) -> Self {
        let api_key_input = field(
            FieldConfig {
                placeholder: "sk-… / API key",
                wrap: false,
                max_lines: 1,
                newlines: false,
                autocorrect: false,
                capitalize: Autocapitalize::None,
            },
            cx,
        );
        Self {
            open: false,
            loading: false,
            error: None,
            notice: None,
            auth_providers: Vec::new(),
            models: Vec::new(),
            login_stages: BTreeMap::new(),
            active_login_provider: None,
            last_login_url: None,
            selected_provider: None,
            api_key_input,
            current_mode: Mode::Build,
            current_model: None,
            current_effort: Effort::Medium,
        }
    }

    pub fn clear_host_data(&mut self) {
        self.open = false;
        self.loading = false;
        self.error = None;
        self.notice = None;
        self.auth_providers.clear();
        self.models.clear();
        self.login_stages.clear();
        self.active_login_provider = None;
        self.last_login_url = None;
        self.selected_provider = None;
        self.current_mode = Mode::Build;
        self.current_model = None;
        self.current_effort = Effort::Medium;
    }

    pub fn upsert_auth(&mut self, updated: ProviderAuthInfo) {
        if let Some(slot) = self
            .auth_providers
            .iter_mut()
            .find(|item| item.id == updated.id)
        {
            *slot = updated;
        } else {
            self.auth_providers.push(updated);
        }
    }
}

impl Root {
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.open = true;
        self.settings.error = None;
        self.settings.notice = None;
        if let Some(model) = &self.chat.model {
            self.settings.current_mode = model.meta().mode;
            self.settings.current_model = Some(model.meta().model.clone());
            self.settings.current_effort = model.meta().effort;
            if !model.models().is_empty() {
                self.settings.models = model.models().to_vec();
            }
        }
        if let Some(client) = self.client.clone() {
            self.settings.loading = true;
            self.net.list_auth(client.clone());
            self.net.list_models(client);
        }
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.open = false;
        cx.notify();
    }

    fn save_api_key(&mut self, provider_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = self
            .settings
            .api_key_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if key.is_empty() {
            self.settings.error = Some("Enter an API key first.".to_string());
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else {
            self.settings.error = Some("Not connected to a host.".to_string());
            cx.notify();
            return;
        };
        self.settings.error = None;
        self.settings.notice = Some(format!("Saving API key for {provider_id}…"));
        self.settings
            .api_key_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.net.set_api_key(client, provider_id, key);
        cx.notify();
    }

    fn start_login(&mut self, provider_id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            self.settings.error = Some("Not connected to a host.".to_string());
            cx.notify();
            return;
        };
        self.settings.error = None;
        self.settings.active_login_provider = Some(provider_id.clone());
        self.net.login(client, provider_id);
        cx.notify();
    }

    fn cancel_login(&mut self, provider_id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.settings.active_login_provider = None;
        self.net.cancel_login(client, provider_id);
        cx.notify();
    }

    pub(crate) fn render_settings_sheet(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let connected = self.client.is_some();
        let active_mode = self.settings.current_mode;
        let active_model = self.settings.current_model.clone();
        let active_effort = self.settings.current_effort;
        let selected_provider = self.settings.selected_provider.clone();
        let last_login_url = self.settings.last_login_url.clone();

        let mode_row = div().flex().gap(px(8.)).children(
            [Mode::Build, Mode::Auto, Mode::Plan]
                .into_iter()
                .enumerate()
                .map(|(ix, mode)| {
                    let is_active = active_mode == mode;
                    button(
                        ("mode", ix),
                        mode.label(),
                        if is_active {
                            Tone::Primary
                        } else {
                            Tone::Secondary
                        },
                        connected,
                    )
                    .flex_1()
                    .when(connected, |btn| {
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(client) = this.client.clone() {
                                this.settings.current_mode = mode;
                                this.net.set_mode(client, mode);
                                cx.notify();
                            }
                        }))
                    })
                }),
        );

        let effort_levels = active_model
            .as_ref()
            .and_then(|route| self.settings.models.iter().find(|m| &m.route == route))
            .and_then(|info| info.supported_efforts.clone())
            .filter(|levels| !levels.is_empty())
            .unwrap_or_else(|| Effort::ALL.to_vec());

        let effort_row = div().flex().flex_wrap().gap(px(6.)).children(
            effort_levels.into_iter().enumerate().map(|(ix, effort)| {
                let is_active = active_effort == effort;
                button(
                    ("effort", ix),
                    effort.as_str(),
                    if is_active {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    },
                    connected,
                )
                .when(connected, |btn| {
                    btn.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(client) = this.client.clone() {
                            this.settings.current_effort = effort;
                            this.net.set_effort(client, effort);
                            cx.notify();
                        }
                    }))
                })
            }),
        );

        let provider_cards =
            self.settings
                .auth_providers
                .iter()
                .enumerate()
                .map(|(ix, provider)| {
                    let id = provider.id.clone();
                    let id_login = id.clone();
                    let id_cancel = id.clone();
                    let id_pick = id.clone();
                    let (state_label, state_color) = match &provider.state {
                        AuthState::Configured => ("configured", theme::green()),
                        AuthState::NeedsAttention { .. } => ("needs attention", theme::yellow()),
                        AuthState::NotConfigured => ("not configured", theme::dim()),
                    };
                    let is_logging_in = self.settings.active_login_provider.as_deref()
                        == Some(provider.id.as_str());
                    let stage_note = self
                        .settings
                        .login_stages
                        .get(&provider.id)
                        .map(login_stage_text);
                    let is_selected = selected_provider.as_deref() == Some(provider.id.as_str());
                    card()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(dot(state_color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_color(theme::strong())
                                        .child(provider.display_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(state_color)
                                        .child(state_label),
                                ),
                        )
                        .when(!provider.detail.is_empty(), |c| {
                            c.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme::dim())
                                    .child(provider.detail.clone()),
                            )
                        })
                        .children(stage_note.map(|text| {
                            div()
                                .text_size(px(12.))
                                .text_color(theme::cyan())
                                .child(text)
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .when(provider.auth_kind == "oauth", |row| {
                                    row.child(if is_logging_in {
                                        button(
                                            ("cancel-login", ix),
                                            "Cancel login",
                                            Tone::Danger,
                                            connected,
                                        )
                                        .when(
                                            connected,
                                            |btn| {
                                                btn.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.cancel_login(id_cancel.clone(), cx);
                                                }))
                                            },
                                        )
                                    } else {
                                        button(
                                            ("login", ix),
                                            "Sign in (OAuth)",
                                            Tone::Primary,
                                            connected,
                                        )
                                        .when(
                                            connected,
                                            |btn| {
                                                btn.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.start_login(id_login.clone(), cx);
                                                }))
                                            },
                                        )
                                    })
                                })
                                .child(
                                    button(
                                        ("pick-key", ix),
                                        if is_selected {
                                            "Hide key input"
                                        } else {
                                            "API key"
                                        },
                                        Tone::Secondary,
                                        connected,
                                    )
                                    .when(connected, |btn| {
                                        btn.on_click(cx.listener(move |this, _, _, cx| {
                                            if this.settings.selected_provider.as_deref()
                                                == Some(id_pick.as_str())
                                            {
                                                this.settings.selected_provider = None;
                                            } else {
                                                this.settings.selected_provider =
                                                    Some(id_pick.clone());
                                            }
                                            cx.notify();
                                        }))
                                    }),
                                ),
                        )
                        .when(is_selected, |c| {
                            let save_id = id.clone();
                            c.child(self.settings.api_key_input.clone()).child(
                                button("save-api-key", "Save key", Tone::Primary, connected)
                                    .self_start()
                                    .when(connected, |btn| {
                                        btn.on_click(cx.listener(move |this, _, window, cx| {
                                            this.save_api_key(save_id.clone(), window, cx);
                                        }))
                                    }),
                            )
                        })
                });

        let model_rows = self
            .settings
            .models
            .iter()
            .take(40)
            .enumerate()
            .map(|(ix, info)| {
                let route = info.route.clone();
                let is_active = active_model.as_ref() == Some(&route);
                button(
                    ("pick-model", ix),
                    format!("{} ({})", info.display_name, info.route.provider),
                    if is_active {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    },
                    connected,
                )
                .justify_start()
                .when(connected, |btn| {
                    btn.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(client) = this.client.clone() {
                            this.settings.current_model = Some(route.clone());
                            this.net.set_model(client, route.clone());
                            cx.notify();
                        }
                    }))
                })
            });

        div()
            .id("settings-sheet")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::bg())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(theme::GUTTER))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(theme::line())
                    .child(
                        div()
                            .text_size(px(20.))
                            .text_color(theme::strong())
                            .child("Host settings"),
                    )
                    .child(
                        button("settings-close", "Done", Tone::Secondary, true)
                            .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx))),
                    ),
            )
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(theme::GUTTER))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .children(self.settings.error.clone().map(|error| {
                        div()
                            .text_size(px(13.))
                            .text_color(theme::red())
                            .child(error)
                    }))
                    .children(self.settings.notice.clone().map(|notice| {
                        div()
                            .text_size(px(13.))
                            .text_color(theme::green())
                            .child(notice)
                    }))
                    .children(last_login_url.map(|(provider, url)| {
                        card()
                            .border_color(theme::cyan())
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(theme::strong())
                                    .child(format!("Complete OAuth sign-in for {provider}")),
                            )
                            .child(
                                button("oauth-open-browser", "Open browser", Tone::Primary, true)
                                    .self_start()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.net.phone.open_browser(&url) {
                                            this.settings.error = Some(
                                                "Could not open browser for OAuth URL.".into(),
                                            );
                                        }
                                        cx.notify();
                                    })),
                            )
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label("Permission mode (build / auto / plan)"))
                            .child(mode_row)
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme::faint())
                                    .child("Bypass mode is never enabled silently from mobile."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(label("Models"))
                                    .child(
                                        button("refresh-models", "Refresh", Tone::Quiet, connected)
                                            .when(connected, |btn| {
                                                btn.on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(client) = this.client.clone() {
                                                        this.net.refresh_models(client);
                                                        cx.notify();
                                                    }
                                                }))
                                            }),
                                    ),
                            )
                            .child(effort_row)
                            .children(model_rows),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label("Providers & auth"))
                            .when(
                                self.settings.loading && self.settings.auth_providers.is_empty(),
                                |c| {
                                    c.child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(theme::dim())
                                            .child("Loading…"),
                                    )
                                },
                            )
                            .children(provider_cards),
                    ),
            )
    }
}

fn login_stage_text(stage: &LoginStage) -> String {
    match stage {
        LoginStage::OpenUrl { opened: true, .. } => {
            "Browser opened. Finish sign-in to complete authentication.".to_string()
        }
        LoginStage::OpenUrl { opened: false, .. } => {
            "Tap Open browser above to finish sign-in.".to_string()
        }
        LoginStage::Waiting => "Waiting for OAuth callback…".to_string(),
        LoginStage::Exchanging => "Exchanging authorization code…".to_string(),
        LoginStage::Done { label } => format!("Signed in as {label}"),
        LoginStage::Failed { message } => format!("Login failed: {message}"),
    }
}
