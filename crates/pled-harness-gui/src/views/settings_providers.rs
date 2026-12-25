//! Settings › Providers: the provider cards, grouped by vendor (connected vendors open, the rest
//! collapsed), plus the "add endpoint" / "share setup" actions.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{AuthState, ProviderAuthInfo, brand};

use crate::icons::{chevron_icon, provider_icon};
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText};

use super::external_cli_auth::render_settings_external_cli_card;
use super::provider_auth_logic::{classify_sign_in_mode, is_custom_config_provider};
use super::provider_groups::{
    VendorGroup, group_by_vendor, group_open, is_connected, row_rank, vendor_key,
};
use super::provider_proxy::{render_provider_proxy, render_provider_proxy_button};
use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::{ProviderRowAction, classify_provider_row};
use super::settings_provider_auth::{
    render_custom_provider_form, render_inline_api_key_editor, render_provider_row_actions,
};
use super::settings_provider_overrides::render_provider_overrides;
use super::settings_sections::section_heading;
use super::settings_share_setup::render_share_setup_dialog;

#[cfg(test)]
#[path = "settings_providers_tests.rs"]
mod tests;

struct ProviderRowData {
    /// Position in the whole list: keeps the buttons' element ids unique across groups.
    ix: usize,
    id: String,
    name: String,
    auth_kind: String,
    status: String,
    attention_reason: Option<String>,
    state: AuthState,
    action: ProviderRowAction,
    raw_info: Option<ProviderAuthInfo>,
    vendor: String,
}

impl ProviderRowData {
    fn connected(&self) -> bool {
        is_connected(self.action, &self.state)
    }
}

/// The cards, best-ranked first: daemon status plus configured endpoints it has not listed yet.
fn provider_rows(
    config: &pled_harness_types::Config,
    providers: &[ProviderAuthInfo],
) -> Vec<ProviderRowData> {
    let base_url = |id: &str| config.providers.get(id).map(|p| p.base_url.as_str());
    let mut rows: Vec<ProviderRowData> = providers
        .iter()
        .map(|p| {
            let action = classify_provider_row(p);
            let (status, attention_reason) = match (&p.state, action) {
                (_, ProviderRowAction::LocalNoSignIn) => {
                    let text = if p.detail.trim().is_empty() {
                        t!("settings-sections-provider-local-endpoint")
                    } else {
                        p.detail.clone()
                    };
                    (text, None)
                }
                (AuthState::Configured, _) => {
                    let active = p.active.as_deref().filter(|s| !s.is_empty());
                    let text = match active {
                        Some(active) => t!(
                            "settings-sections-provider-signed-in-active",
                            kind = &p.auth_kind,
                            active = active
                        ),
                        None => t!("settings-sections-provider-signed-in", kind = &p.auth_kind),
                    };
                    (text, None)
                }
                (AuthState::NeedsAttention { reason }, _) => (String::new(), Some(reason.clone())),
                // Signed out is what the grey dot and the "Sign in" button already say.
                (AuthState::NotConfigured, _) => (String::new(), None),
            };
            ProviderRowData {
                ix: 0,
                id: p.id.clone(),
                name: p.display_name.clone(),
                auth_kind: p.auth_kind.clone(),
                status,
                attention_reason,
                state: p.state.clone(),
                action,
                raw_info: Some(p.clone()),
                vendor: vendor_key(&p.id, base_url(&p.id)),
            }
        })
        .collect();

    {
        for (id, pcfg) in &config.providers {
            if rows.iter().any(|row| row.id == *id) {
                continue;
            }
            let has_key = pcfg.api_key.as_ref().is_some_and(|k| !k.is_empty())
                || pcfg.api_key_env.as_ref().is_some_and(|k| !k.is_empty());
            let state = if has_key || !pcfg.base_url.is_empty() {
                AuthState::Configured
            } else {
                AuthState::NotConfigured
            };
            let builtin = pled_harness_auth::LOGIN_PROVIDERS
                .iter()
                .find(|p| p.id == id);
            let auth_kind = if id == "opencode" {
                "free"
            } else {
                match builtin.map(|p| p.auth_kind) {
                    Some(pled_harness_auth::AuthKind::OAuth) => "oauth",
                    Some(pled_harness_auth::AuthKind::ApiKey) | None => "api_key",
                    Some(pled_harness_auth::AuthKind::Local) => "local",
                    Some(pled_harness_auth::AuthKind::ExternalCli) => "external_cli",
                }
            };
            let action = match auth_kind {
                "local" => ProviderRowAction::LocalNoSignIn,
                "external_cli" => ProviderRowAction::ExternalCli,
                _ if matches!(state, AuthState::Configured) => ProviderRowAction::SignedIn,
                _ => ProviderRowAction::SignedOut,
            };
            let status = if pcfg.base_url.is_empty() {
                t!("settings-sections-provider-configured")
            } else {
                format!("{} · {}", pcfg.effective_dialect().as_str(), pcfg.base_url)
            };
            rows.push(ProviderRowData {
                ix: 0,
                id: id.clone(),
                name: builtin.map_or_else(|| id.clone(), |p| p.display_name.to_owned()),
                auth_kind: auth_kind.to_owned(),
                status,
                attention_reason: None,
                state,
                action,
                raw_info: None,
                vendor: vendor_key(id, base_url(id)),
            });
        }
    }

    rows.sort_by_key(|r| row_rank(r.action, &r.state));
    for (ix, row) in rows.iter_mut().enumerate() {
        row.ix = ix;
    }
    rows
}

fn render_provider_card(
    row: ProviderRowData,
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let ix = row.ix;
    let focus_id = row.id.clone();
    let focus_target = SettingsFocusTarget::Dynamic(DynamicRowTarget::Provider(focus_id));
    if row.action == ProviderRowAction::ExternalCli
        && let Some(info) = &row.raw_info
    {
        let card = render_settings_external_cli_card(
            ix,
            info,
            view.copied_cli_provider.as_deref(),
            theme,
            cx,
        );
        return decorate_focus_target(card, focus_target, view, theme, cx);
    }
    let dot_color = match row.state {
        AuthState::Configured => theme.green,
        AuthState::NeedsAttention { .. } => theme.yellow,
        AuthState::NotConfigured => theme.fg_faint,
    };
    let sign_in_mode = classify_sign_in_mode(&row.auth_kind, &row.id);
    let is_custom_config = is_custom_config_provider(&row.id, &view.config.providers);
    let inline_editor = if view.provider_auth.state.is_api_key_open_for(&row.id) {
        render_inline_api_key_editor(view, theme, cx)
    } else {
        None
    };

    let action_el = render_provider_row_actions(
        ix,
        row.action,
        sign_in_mode,
        is_custom_config,
        row.auth_kind.clone(),
        row.id.clone(),
        row.name.clone(),
        row.id.clone(),
        row.name.clone(),
        theme,
        cx,
    );
    let proxy_button = render_provider_proxy_button(view, ix, &row.id, cx);

    let status_el: Option<AnyElement> = if let Some(reason) = row.attention_reason {
        Some(
            ErrorText::new(("settings-prov-err", ix), &reason)
                .prefix(format!(
                    "{} · ",
                    t!("settings-sections-provider-needs-attention")
                ))
                .color(theme.yellow)
                .text_size(theme.font_sizes.fs_12)
                .into_any_element(),
        )
    } else if row.status.is_empty() {
        None
    } else {
        Some(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .truncate()
                .child(row.status)
                .into_any_element(),
        )
    };

    let brand = brand::icon_key(
        &row.id,
        view.config
            .providers
            .get(&row.id)
            .map(|p| p.base_url.as_str()),
    );
    let card = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .min_h(px(44.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .rounded(theme.radii.sm)
        .bg(theme.surface)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s12)
                .child(
                    div()
                        .size(px(7.0))
                        .rounded_full()
                        .bg(dot_color)
                        .flex_shrink_0(),
                )
                .child(provider_icon(brand, theme.fg_dim, px(15.0)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_13)
                                .text_color(theme.fg_strong)
                                .truncate()
                                .child(row.name),
                        )
                        .children(status_el),
                )
                .children(proxy_button)
                .child(action_el),
        )
        .children(inline_editor)
        .children(render_provider_proxy(view, ix, &row.id, theme, cx))
        .when(
            row.action != ProviderRowAction::ExternalCli && row.id != "custom",
            |card| {
                card.child(render_provider_overrides(
                    view,
                    ix,
                    &row.id,
                    row.auth_kind == "api_key",
                    theme,
                    cx,
                ))
            },
        )
        .into_any_element();

    decorate_focus_target(card, focus_target, view, theme, cx)
}

/// Something inside the group needs it open: an open editor, or a search jump landing on a card.
fn group_forced_open(group: &VendorGroup<ProviderRowData>, view: &SettingsView) -> bool {
    group.items.iter().any(|row| {
        let target = SettingsFocusTarget::Dynamic(DynamicRowTarget::Provider(row.id.clone()));
        view.provider_auth.state.is_api_key_open_for(&row.id)
            || view.proxy_editor.is_open_for(&row.id)
            || view.provider_overrides.is_open_for(&row.id)
            || view.is_target_highlighted(&target)
            || view.is_target_pending_scroll(&target)
    })
}

/// A vendor with several entries: a header (click or Enter/Space toggles) over its cards.
fn render_vendor_group(
    group: VendorGroup<ProviderRowData>,
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let toggled = view.provider_groups_toggled.contains(&group.key);
    let open = group_open(group.connected, toggled, group_forced_open(&group, view));
    // A branded group's key is an icon key; an unbranded one is a provider id with no icon.
    let vendor = brand::vendor_name(&group.key);
    let name = vendor.map_or_else(|| group.items[0].name.clone(), str::to_owned);
    let brand_key = vendor.map(|_| group.key.as_str());
    let summary = t!(
        "settings-providers-group-connected",
        connected = group.connected,
        total = group.items.len()
    );
    let summary_color = if group.connected > 0 {
        theme.green
    } else {
        theme.fg_dim
    };
    let key = group.key.clone();
    let focus_ring = theme.focus_ring_shadow();
    let header = div()
        .id(("settings-prov-group", group.items[0].ix))
        .focusable()
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s8)
        .py(theme.spacing.s6)
        .rounded(theme.radii.sm)
        .hover(|s| s.bg(theme.surface))
        .focus_visible(|s| s.shadow(vec![focus_ring]))
        .on_click(cx.listener(move |this, _, _window, cx| {
            this.toggle_provider_group(&key, cx);
        }))
        .child(chevron_icon(open, theme.fg_dim, px(14.0)))
        .child(provider_icon(brand_key, theme.fg_dim, px(15.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(name),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_12)
                .text_color(summary_color)
                .child(summary),
        );

    let cards: Vec<AnyElement> = if open {
        group
            .items
            .into_iter()
            .map(|row| render_provider_card(row, view, theme, cx))
            .collect()
    } else {
        Vec::new()
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(header)
        .when(!cards.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s4)
                    .pl(theme.spacing.s16)
                    .children(cards),
            )
        })
        .into_any_element()
}

pub(super) fn render_providers_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let groups = group_by_vendor(
        provider_rows(&view.config, &view.input.providers),
        |row| row.vendor.clone(),
        ProviderRowData::connected,
    );
    let items: Vec<AnyElement> = groups
        .into_iter()
        .map(|mut group| {
            // A vendor with a single entry needs no header.
            if group.items.len() == 1 {
                let row = group.items.remove(0);
                render_provider_card(row, view, theme, cx)
            } else {
                render_vendor_group(group, view, theme, cx)
            }
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme.spacing.s6)
        .child(section_heading(
            &t!("settings-sections-providers-heading"),
            theme,
        ))
        .when(items.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-sections-providers-empty")),
            )
        })
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .children(items),
        )
        .child(
            div()
                .pt(theme.spacing.s4)
                .flex()
                .flex_row()
                .gap(theme.spacing.s6)
                .child(
                    Button::new(
                        "settings-add-custom-provider",
                        t!("settings-sections-providers-button-add-endpoint"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_custom_provider_form(None, window, cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-import-setup",
                        t!("settings-sections-providers-button-import"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(
                            super::settings_logic::SettingsAction::ImportSetupFile,
                            cx,
                        );
                    })),
                )
                .child(
                    Button::new(
                        "settings-share-setup",
                        t!("settings-sections-providers-button-share"),
                    )
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_share_setup(window, cx);
                    })),
                ),
        )
        .children(render_custom_provider_form(view, theme, cx))
        .children(render_share_setup_dialog(view, theme, cx))
        .into_any_element()
}

impl SettingsView {
    /// Flips whether the vendor group `key` shows its cards (against its connected-based default).
    pub(super) fn toggle_provider_group(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.provider_groups_toggled.remove(key) {
            self.provider_groups_toggled.insert(key.to_owned());
        }
        cx.notify();
    }
}
