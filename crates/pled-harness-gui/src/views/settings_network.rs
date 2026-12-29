//! Settings › Network custom sections: the resolver in use and the last
//! measurement (top), then the trusted / custom resolver lists and the hosts
//! switched to HTTP/1.1 (below the registry rows).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, Window, div, px};
use pled_harness_config::toml;
use pled_harness_i18n::{key, t};
use pled_harness_types::{CustomDnsServer, DnsMode, TRUSTED_DNS, parse_dns_url};

use crate::icons::alert_triangle_icon;
use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText, Switch};

use super::network_logic::{
    DNS_CUSTOM_KEY, DNS_DISABLED_KEY, candidate_detail, candidate_dimmed, custom_value,
    disabled_value, measured_line, pick_line, toggle_trusted, validate_custom_entry,
};
use super::settings::SettingsView;
use super::settings_logic::{SettingsAction, SettingsEvent};
use super::settings_sections::section_heading;

/// Network page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct NetworkPageState {
    /// `Request::NetworkStatus` was sent by this view (once per view).
    status_requested: bool,
    form: Option<CustomDnsForm>,
}

struct CustomDnsForm {
    name: Entity<InlineInput>,
    url: Entity<InlineInput>,
    ips: Entity<InlineInput>,
    error: Option<String>,
}

impl SettingsView {
    /// Asks the daemon for the network status when none has arrived yet.
    pub(super) fn request_network_status_once(&mut self, cx: &mut Context<Self>) {
        if self.network.status_requested || self.input.network_status.is_some() {
            return;
        }
        self.network.status_requested = true;
        self.emit_action(SettingsAction::NetworkRefresh, cx);
    }

    fn write_list(
        &mut self,
        key: &'static str,
        value: Option<toml::Value>,
        cx: &mut Context<Self>,
    ) {
        match value {
            Some(value) => cx.emit(SettingsEvent::Changed { key, value }),
            None => cx.emit(SettingsEvent::Reset { key }),
        }
        cx.notify();
    }

    fn set_trusted_enabled(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        let next = toggle_trusted(&self.config.network.dns.disabled, id, enabled);
        let value = disabled_value(&next);
        self.config.network.dns.disabled = next;
        self.write_list(DNS_DISABLED_KEY, value, cx);
    }

    fn remove_custom_dns(&mut self, index: usize, cx: &mut Context<Self>) {
        let custom = &mut self.config.network.dns.custom;
        if index >= custom.len() {
            return;
        }
        custom.remove(index);
        let value = custom_value(custom);
        self.write_list(DNS_CUSTOM_KEY, value, cx);
    }

    fn open_custom_dns_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.make_dns_field(key!("settings-network-field-name-placeholder"), cx);
        let url = self.make_dns_field(key!("settings-network-field-url-placeholder"), cx);
        let ips = self.make_dns_field(key!("settings-network-field-ips-placeholder"), cx);
        name.focus_handle(cx).focus(window, cx);
        self.network.form = Some(CustomDnsForm {
            name,
            url,
            ips,
            error: None,
        });
        cx.notify();
    }

    fn make_dns_field(
        &self,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> Entity<InlineInput> {
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        cx.new(|cx| {
            InlineInput::localized(placeholder, cx)
                .on_change(move |_text, _window, cx| {
                    if let Some(view) = weak_change.upgrade() {
                        view.update(cx, |this, cx| {
                            if let Some(form) = &mut this.network.form
                                && form.error.take().is_some()
                            {
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit(move |_text, _window, cx| {
                    if let Some(view) = weak_submit.upgrade() {
                        view.update(cx, |this, cx| this.submit_custom_dns_form(cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(view) = weak_cancel.upgrade() {
                        view.update(cx, |this, cx| {
                            this.close_custom_dns_form(cx);
                            this.restore_focus(window, cx);
                        });
                    }
                })
        })
    }

    pub(super) fn close_custom_dns_form(&mut self, cx: &mut Context<Self>) -> bool {
        if self.network.form.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn submit_custom_dns_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.network.form else {
            return;
        };
        let dns = &self.config.network.dns;
        let entry = validate_custom_entry(
            form.name.read(cx).text(),
            form.url.read(cx).text(),
            form.ips.read(cx).text(),
            &dns.custom,
            dns.encrypted_only,
        );
        match entry {
            Ok(entry) => {
                self.network.form = None;
                self.config.network.dns.custom.push(entry);
                let value = custom_value(&self.config.network.dns.custom);
                self.write_list(DNS_CUSTOM_KEY, value, cx);
            }
            Err(err) => {
                form.error = Some(err);
                cx.notify();
            }
        }
    }
}

pub(super) fn card(theme: &Theme) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s16)
        .bg(theme.surface)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .rounded(theme.radii.md)
}

pub(super) fn list_row(theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(theme.layout.row_h)
        .text_size(theme.font_sizes.fs_13)
}

pub(super) fn dim_mono(text: String, theme: &Theme) -> gpui::Div {
    div()
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .truncate()
        .child(text)
}

/// Resolver in use, fallback warning, Re-test, and the last measurement.
pub(super) fn render_network_status(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let status = view.input.network_status.as_deref();
    let now = chrono::Utc::now().timestamp();
    let (pick, measured) = match status {
        Some(s) => (pick_line(s), measured_line(s, now)),
        None => (
            t!("settings-network-status-not-loaded"),
            t!("settings-remote-not-loaded"),
        ),
    };
    let measuring = status.is_some_and(|s| s.measuring);
    let warning = status.and_then(|s| s.fallback_warning.clone());
    let candidates: Vec<AnyElement> = status
        .map(|s| s.candidates.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|c| {
            let dimmed = candidate_dimmed(c);
            list_row(theme)
                .flex_wrap()
                .child(
                    div()
                        .w(px(120.0))
                        .flex_shrink_0()
                        .truncate()
                        .text_color(if dimmed { theme.fg_dim } else { theme.fg })
                        .child(c.name.clone()),
                )
                .child(
                    div()
                        .w(px(48.0))
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(c.protocol.label()),
                )
                .child(
                    dim_mono(candidate_detail(c), theme)
                        .flex_1()
                        .min_w(px(140.0)),
                )
                .into_any_element()
        })
        .collect();

    card(theme)
        .child(section_heading(
            &t!("settings-network-resolver-title"),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s12)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_13)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_strong)
                                .truncate()
                                .child(pick),
                        )
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_dim)
                                .child(measured),
                        ),
                )
                .child(
                    Button::new(
                        "settings-network-retest",
                        t!("settings-network-button-retest"),
                    )
                    .small()
                    .disabled(measuring)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::NetworkRetest, cx);
                    })),
                ),
        )
        .when_some(warning, |this, warning| {
            this.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(theme.spacing.s8)
                    .p(theme.spacing.s8)
                    .rounded(theme.radii.sm)
                    .border(theme.borders.thin)
                    .border_color(theme.line_strong)
                    .bg(theme.surface_2)
                    .child(alert_triangle_icon(theme.yellow, px(14.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg)
                            .child(warning),
                    ),
            )
        })
        .when(!candidates.is_empty(), |this| {
            this.child(div().pt(theme.spacing.s4).child(section_heading(
                &t!("settings-network-measurement-title"),
                theme,
            )))
            .child(div().flex().flex_col().children(candidates))
        })
        .into_any_element()
}

/// Trusted and custom resolver lists, plus the HTTP/1.1-only hosts.
pub(super) fn render_network_lists(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let dns = &view.config.network.dns;
    let trusted_hint = match dns.mode {
        DnsMode::Auto => t!("settings-network-trusted-hint-auto"),
        DnsMode::System | DnsMode::Custom => t!("settings-network-trusted-hint-other"),
    };

    let trusted = TRUSTED_DNS.iter().enumerate().map(|(ix, t)| {
        let enabled = dns.trusted_enabled(t.id);
        let id = t.id;
        let weak = cx.weak_entity();
        list_row(theme)
            .flex_wrap()
            .child(
                div()
                    .w(px(140.0))
                    .flex_shrink_0()
                    .truncate()
                    .text_color(theme.fg)
                    .child(t.name),
            )
            .child(dim_mono(t.dot.to_owned(), theme).flex_1().min_w(px(120.0)))
            .child(
                Switch::new(("settings-dns-trusted", ix), enabled).on_change(
                    move |next, _window, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |this, cx| this.set_trusted_enabled(id, next, cx));
                        }
                    },
                ),
            )
    });

    let custom = dns.custom.iter().enumerate().map(|(ix, server)| {
        let plain_skipped = dns.encrypted_only
            && parse_dns_url(&server.url).is_ok_and(|e| !e.protocol.is_encrypted());
        let detail = custom_detail(server, plain_skipped);
        list_row(theme)
            .flex_wrap()
            .child(
                div()
                    .w(px(140.0))
                    .flex_shrink_0()
                    .truncate()
                    .text_color(theme.fg)
                    .child(server.name.clone()),
            )
            .child(dim_mono(detail, theme).flex_1().min_w(px(120.0)))
            .child(
                Button::new(
                    ("settings-dns-custom-remove", ix),
                    t!("settings-network-button-remove"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.remove_custom_dns(ix, cx);
                })),
            )
    });

    let http1 = view
        .input
        .network_status
        .as_deref()
        .map(|s| s.http1_hosts.clone())
        .unwrap_or_default();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s24)
        .child(
            card(theme)
                .child(section_heading(
                    &t!("settings-network-trusted-title"),
                    theme,
                ))
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(trusted_hint),
                )
                .child(div().flex().flex_col().children(trusted)),
        )
        .child(
            card(theme)
                .child(section_heading(&t!("settings-network-custom-title"), theme))
                .when(dns.custom.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .child(t!("settings-network-custom-empty")),
                    )
                })
                .child(div().flex().flex_col().children(custom))
                .child(render_custom_form(view, theme, cx)),
        )
        .when(!http1.is_empty(), |this| {
            this.child(
                card(theme)
                    .child(section_heading(&t!("settings-network-http1-title"), theme))
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .child(t!("settings-network-http1-hint")),
                    )
                    .children(http1.into_iter().map(|host| dim_mono(host, theme))),
            )
        })
        .into_any_element()
}

fn custom_detail(server: &CustomDnsServer, plain_skipped: bool) -> String {
    let mut detail = server.url.clone();
    if !server.ips.is_empty() {
        detail.push_str(&format!(" · {}", server.ips.join(", ")));
    }
    if plain_skipped {
        detail.push_str(" · ");
        detail.push_str(&t!("settings-network-custom-skipped"));
    }
    detail
}

fn render_custom_form(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let Some(form) = &view.network.form else {
        return div()
            .child(
                Button::new(
                    "settings-dns-custom-add",
                    t!("settings-network-button-add-resolver"),
                )
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_custom_dns_form(window, cx);
                })),
            )
            .into_any_element();
    };
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .pt(theme.spacing.s8)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .child(form.name.clone())
        .child(form.url.clone())
        .child(form.ips.clone())
        .child(
            div()
                .flex()
                .flex_row()
                .gap(theme.spacing.s6)
                .child(
                    Button::new(
                        "settings-dns-custom-save",
                        t!("settings-network-button-add"),
                    )
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.submit_custom_dns_form(cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-dns-custom-cancel",
                        t!("settings-network-button-cancel"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_custom_dns_form(cx);
                        this.restore_focus(window, cx);
                    })),
                ),
        )
        .when_some(form.error.clone(), |this, err| {
            this.child(
                ErrorText::new("settings-dns-custom-err", &err)
                    .color(theme.red)
                    .text_size(theme.font_sizes.fs_11),
            )
        })
        .into_any_element()
}
