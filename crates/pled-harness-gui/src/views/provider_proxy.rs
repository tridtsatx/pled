//! Per-provider proxy control in Settings › Providers: a compact summary line
//! (`Proxy: inherit (env)`) that opens an inherit / direct / custom editor.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, Window, div};
use pled_harness_i18n::t;
use pled_harness_net::{ProxySetting, ProxyUrl};
use pled_harness_types::{Config, ProviderConfig};

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText, SegmentedControl, SegmentedOption};

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;

/// How a provider reaches its endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyMode {
    /// No `proxy` key: the global `[provider] proxy`, else the environment.
    Inherit,
    /// `proxy = "none"`: always direct, environment ignored.
    Direct,
    /// `proxy = "<url>"`.
    Custom,
}

impl ProxyMode {
    pub fn label(self) -> String {
        match self {
            Self::Inherit => t!("settings-proxy-mode-inherit"),
            Self::Direct => t!("settings-proxy-mode-direct"),
            Self::Custom => t!("settings-proxy-mode-custom"),
        }
    }
}

/// The mode a stored `proxy` value selects.
pub fn proxy_mode_of(raw: Option<&str>) -> ProxyMode {
    match raw.map(str::trim) {
        None => ProxyMode::Inherit,
        Some(value) if value.eq_ignore_ascii_case("none") => ProxyMode::Direct,
        Some(_) => ProxyMode::Custom,
    }
}

/// The value to store for `mode`: `None` removes the key (inherit).
pub fn proxy_value_for(mode: ProxyMode, url: &str) -> Result<Option<String>, String> {
    match mode {
        ProxyMode::Inherit => Ok(None),
        ProxyMode::Direct => Ok(Some("none".to_owned())),
        ProxyMode::Custom => {
            let url = url.trim();
            match ProxySetting::parse(Some(url)).map_err(|e| e.to_string())? {
                ProxySetting::Explicit(_) => Ok(Some(url.to_owned())),
                ProxySetting::Inherit | ProxySetting::Disabled => {
                    Err(t!("settings-proxy-error-url-required"))
                }
            }
        }
    }
}

/// Compact effective state: `Proxy: inherit (env)`, `Proxy: direct`, `Proxy: socks5://host:1080`.
pub fn proxy_summary(raw: Option<&str>, global: Option<&str>) -> String {
    match proxy_mode_of(raw) {
        ProxyMode::Direct => t!("settings-proxy-summary-direct"),
        ProxyMode::Custom => t!(
            "settings-proxy-summary-custom",
            proxy = display_proxy(raw.unwrap_or_default())
        ),
        ProxyMode::Inherit => match global.map(str::trim).filter(|g| !g.is_empty()) {
            None => t!("settings-proxy-summary-inherit-env"),
            Some(g) if g.eq_ignore_ascii_case("none") => {
                t!("settings-proxy-summary-inherit-direct")
            }
            Some(g) => t!(
                "settings-proxy-summary-inherit-proxy",
                proxy = display_proxy(g)
            ),
        },
    }
}

/// Whether the card spells the proxy out: only when it is not the default (inherit, with no
/// global `[provider] proxy` set); the default hides behind the card's small "Proxy…" button.
pub fn proxy_line_visible(raw: Option<&str>, global: Option<&str>) -> bool {
    proxy_mode_of(raw) != ProxyMode::Inherit || global.is_some_and(|g| !g.trim().is_empty())
}

/// A proxy URL with its password hidden; unparsable values are shown as `invalid`.
fn display_proxy(raw: &str) -> String {
    let Ok(url) = ProxyUrl::parse(raw) else {
        return t!("settings-proxy-invalid");
    };
    let auth = match (&url.username, &url.password) {
        (Some(user), Some(_)) => format!("{user}:***@"),
        (Some(user), None) => format!("{user}@"),
        (None, Some(_)) => "***@".to_owned(),
        (None, None) => String::new(),
    };
    let port = url.port.map(|p| format!(":{p}")).unwrap_or_default();
    format!("{}://{auth}{}{port}", url.scheme, url.host)
}

/// Dotted key to remove when switching `provider` back to inherit: the whole
/// `[providers.<id>]` table when `proxy` was all it held (a builtin provider's
/// overlay), else just its `proxy` key.
pub fn proxy_reset_key(provider: &str, cfg: Option<&ProviderConfig>) -> String {
    let only_proxy = cfg.is_some_and(|cfg| {
        let mut without = cfg.clone();
        without.proxy = None;
        without == ProviderConfig::default()
    });
    if only_proxy {
        format!("providers.{provider}")
    } else {
        format!("providers.{provider}.proxy")
    }
}

/// The open proxy editor (at most one at a time).
#[derive(Default)]
pub(super) struct ProxyEditorState {
    open: Option<ProxyEditor>,
}

impl ProxyEditorState {
    /// The editor is open on `provider`.
    pub(super) fn is_open_for(&self, provider: &str) -> bool {
        self.open.as_ref().is_some_and(|e| e.provider == provider)
    }
}

struct ProxyEditor {
    provider: String,
    mode: ProxyMode,
    url: Entity<InlineInput>,
    error: Option<String>,
}

fn stored_proxy<'a>(config: &'a Config, provider: &str) -> Option<&'a str> {
    config
        .providers
        .get(provider)
        .and_then(|p| p.proxy.as_deref())
}

impl SettingsView {
    fn open_proxy_editor(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let raw = stored_proxy(&self.config, &provider);
        let mode = proxy_mode_of(raw);
        let seed = match mode {
            ProxyMode::Custom => raw.unwrap_or_default().trim().to_owned(),
            ProxyMode::Inherit | ProxyMode::Direct => String::new(),
        };
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let url = cx.new(|cx| {
            let mut input = InlineInput::new("socks5h://127.0.0.1:1080", cx)
                .on_change(move |_text, _window, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            if let Some(editor) = &mut this.proxy_editor.open
                                && editor.error.take().is_some()
                            {
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit(move |_text, _window, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.save_proxy_editor(cx));
                    }
                })
                .on_cancel(move |_window, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| this.close_proxy_editor(cx));
                    }
                });
            if !seed.is_empty() {
                input.set_text(seed, window, cx);
            }
            input
        });
        if mode == ProxyMode::Custom {
            url.focus_handle(cx).focus(window, cx);
        }
        self.proxy_editor.open = Some(ProxyEditor {
            provider,
            mode,
            url,
            error: None,
        });
        cx.notify();
    }

    fn close_proxy_editor(&mut self, cx: &mut Context<Self>) {
        if self.proxy_editor.open.take().is_some() {
            cx.notify();
        }
    }

    fn set_proxy_mode(&mut self, mode: ProxyMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.proxy_editor.open {
            editor.mode = mode;
            editor.error = None;
            if mode == ProxyMode::Custom {
                editor.url.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    fn save_proxy_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.proxy_editor.open else {
            return;
        };
        let url = editor.url.read(cx).text().to_owned();
        let value = match proxy_value_for(editor.mode, &url) {
            Ok(value) => value,
            Err(err) => {
                editor.error = Some(err);
                cx.notify();
                return;
            }
        };
        let provider = editor.provider.clone();
        self.proxy_editor.open = None;
        let reset_key = proxy_reset_key(&provider, self.config.providers.get(&provider));
        match &value {
            Some(v) => {
                self.config
                    .providers
                    .entry(provider.clone())
                    .or_default()
                    .proxy = Some(v.clone());
            }
            None => {
                if reset_key.ends_with(".proxy") {
                    if let Some(cfg) = self.config.providers.get_mut(&provider) {
                        cfg.proxy = None;
                    }
                } else {
                    self.config.providers.remove(&provider);
                }
            }
        }
        cx.notify();
        self.emit_action(SettingsAction::SetProviderProxy { provider, value }, cx);
    }
}

/// The small "Proxy…" button of a card whose proxy is the default (no line, no editor open).
pub(super) fn render_provider_proxy_button(
    view: &SettingsView,
    ix: usize,
    provider: &str,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let raw = stored_proxy(&view.config, provider);
    if proxy_line_visible(raw, view.config.provider.proxy.as_deref())
        || view.proxy_editor.is_open_for(provider)
    {
        return None;
    }
    let provider = provider.to_owned();
    Some(
        Button::new(
            ("settings-proxy-edit", ix),
            t!("settings-proxy-button-edit"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_proxy_editor(provider.clone(), window, cx);
        }))
        .into_any_element(),
    )
}

/// The proxy line (and editor when open) of one provider card; `None` while the proxy is the
/// default and not being edited (see [`render_provider_proxy_button`]).
pub(super) fn render_provider_proxy(
    view: &SettingsView,
    ix: usize,
    provider: &str,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let raw = stored_proxy(&view.config, provider);
    let global = view.config.provider.proxy.as_deref();
    if !proxy_line_visible(raw, global) && !view.proxy_editor.is_open_for(provider) {
        return None;
    }
    let summary = proxy_summary(raw, global);
    let editor = view
        .proxy_editor
        .open
        .as_ref()
        .filter(|e| e.provider == provider);

    let provider_owned = provider.to_owned();
    let line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .truncate()
                .child(summary),
        )
        .when(editor.is_none(), |this| {
            this.child(
                Button::new(
                    ("settings-proxy-edit", ix),
                    t!("settings-proxy-button-edit"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_proxy_editor(provider_owned.clone(), window, cx);
                })),
            )
        });

    let Some(editor) = editor else {
        return Some(line.into_any_element());
    };

    let options = [ProxyMode::Inherit, ProxyMode::Direct, ProxyMode::Custom]
        .into_iter()
        .map(|m| SegmentedOption::new(m, m.label()))
        .collect();
    let error = editor.error.clone();

    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .pt(theme.spacing.s6)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .child(line)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .child(
                        SegmentedControl::new(("settings-proxy-mode", ix), options, editor.mode)
                            .on_change(cx.listener(|this, mode: &ProxyMode, window, cx| {
                                this.set_proxy_mode(*mode, window, cx);
                            })),
                    )
                    .when(editor.mode == ProxyMode::Custom, |this| {
                        this.child(div().flex_1().min_w_0().child(editor.url.clone()))
                    })
                    .when(editor.mode != ProxyMode::Custom, |this| {
                        this.child(div().flex_1())
                    })
                    .child(
                        Button::new(
                            ("settings-proxy-save", ix),
                            t!("settings-proxy-button-save"),
                        )
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.save_proxy_editor(cx);
                        })),
                    )
                    .child(
                        Button::new(
                            ("settings-proxy-cancel", ix),
                            t!("settings-proxy-button-cancel"),
                        )
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.close_proxy_editor(cx);
                        })),
                    ),
            )
            .when_some(error, |this, err| {
                this.child(
                    ErrorText::new(("settings-proxy-err", ix), &err)
                        .color(theme.red)
                        .text_size(theme.font_sizes.fs_11),
                )
            })
            .into_any_element(),
    )
}
