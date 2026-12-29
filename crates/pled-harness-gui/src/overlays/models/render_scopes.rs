//! Scopes sidebar and responsive compact scope strip for [`super::ModelPicker`].

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, FontWeight, Stateful, div, px, transparent_black};
use pled_harness_i18n::t;

use crate::icons::{
    brand_icon, clock_icon, cloud_icon, layers_icon, plus_icon, server_icon, star_icon,
};
use crate::theme::Theme;

use super::logic::{CatalogSnapshot, ProviderEntry};
use super::picker::ModelPicker;
use super::render_chrome::chip_strip;
use super::types::ModelScope;

#[cfg(test)]
#[path = "render_scopes_tests.rs"]
mod render_scopes_tests;

/// The provider's brand icon; a server for local providers and a cloud for the rest
/// when it has none.
pub(super) fn provider_icon(
    provider: &ProviderEntry,
    color: gpui::Hsla,
    size: gpui::Pixels,
) -> AnyElement {
    match provider.icon {
        Some(key) => brand_icon(key, color, size),
        None if provider.is_local => server_icon(color, size).into_any_element(),
        None => cloud_icon(color, size).into_any_element(),
    }
}

/// Renders the left 200 px scopes sidebar (`Recent`, `Favourites`, `All models`, providers).
pub(super) fn render_scopes_sidebar(
    scope: &ModelScope,
    snapshot: &CatalogSnapshot,
    scroll: &gpui::ScrollHandle,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let icon_color = |active: bool| {
        if active {
            theme.fg_strong
        } else {
            theme.fg_dim
        }
    };
    let fixed_items = [
        (
            ModelScope::Recent,
            t!("overlay-models-scope-recent"),
            snapshot.recent_count,
            clock_icon(icon_color(*scope == ModelScope::Recent), px(15.0)).into_any_element(),
        ),
        (
            ModelScope::Favourites,
            t!("overlay-models-scope-favourites"),
            snapshot.favourites_count,
            star_icon(
                false,
                icon_color(*scope == ModelScope::Favourites),
                px(15.0),
            )
            .into_any_element(),
        ),
        (
            ModelScope::All,
            t!("overlay-models-scope-all"),
            snapshot.all_count,
            layers_icon(icon_color(*scope == ModelScope::All), px(15.0)).into_any_element(),
        ),
    ];

    let fixed_rows: Vec<_> = fixed_items
        .into_iter()
        .enumerate()
        .map(|(ix, (target, label, count, icon))| {
            let active = *scope == target;
            render_sidebar_item(
                ("mpx-scope-fixed", ix),
                icon,
                label,
                count.to_string(),
                theme.fg_faint,
                active,
                false,
                theme,
                cx.listener(move |this, _, _window, cx| this.set_scope(target.clone(), cx)),
            )
        })
        .collect();

    let provider_rows: Vec<_> = provider_list_items(&snapshot.providers)
        .into_iter()
        .enumerate()
        .map(|(ix, item)| match item {
            ProviderListItem::Provider(provider) => {
                let target = ModelScope::Provider(provider.id.clone());
                let active = *scope == target;
                let color = icon_color(active);
                let icon = provider_icon(provider, color, px(15.0));
                render_sidebar_item(
                    ("mpx-scope-prov", ix),
                    icon,
                    provider.display_name.clone(),
                    provider.model_count.to_string(),
                    theme.fg_faint,
                    active,
                    false,
                    theme,
                    cx.listener(move |this, _, _window, cx| this.set_scope(target.clone(), cx)),
                )
            }
            ProviderListItem::AddProvider => render_sidebar_item(
                ("mpx-scope-prov", ix),
                plus_icon(theme.fg_dim, px(15.0)).into_any_element(),
                t!("overlay-models-scope-add-provider"),
                String::new(),
                theme.fg_faint,
                false,
                true,
                theme,
                cx.listener(|this, _, _window, cx| this.emit_open_provider_settings(cx)),
            ),
        })
        .collect();

    div()
        .relative()
        .w(px(SCOPES_SIDEBAR_W_PX))
        .flex_shrink_0()
        .min_h_0()
        .overflow_hidden()
        .bg(theme.bg_side)
        .border_r(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .id("mpx-scopes-sidebar")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .on_scroll(crate::widgets::scrollbar::contain_scroll(scroll.clone()))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .px(theme.spacing.s8)
                        .py(theme.spacing.s12)
                        .children(fixed_rows)
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt(theme.spacing.s16)
                                .mb(theme.spacing.s4)
                                .px(theme.spacing.s8)
                                .text_size(theme.font_sizes.fs_12)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_dim)
                                .child(t!("overlay-models-scope-providers-heading")),
                        )
                        .children(provider_rows),
                ),
        )
        .child(crate::widgets::Scrollbar::vertical(
            "mpx-scopes-scrollbar",
            scroll.clone(),
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar_item(
    id: (&'static str, usize),
    icon: AnyElement,
    label: String,
    right_label: String,
    right_color: gpui::Hsla,
    active: bool,
    dimmed: bool,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    let text_color = if active {
        theme.fg_strong
    } else if dimmed {
        theme.fg_dim
    } else {
        theme.fg
    };

    div()
        .id(id)
        .cursor_pointer()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .h(theme.layout.row_h)
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .bg(if active {
            theme.sel
        } else {
            transparent_black()
        })
        .text_size(theme.font_sizes.fs_13)
        .text_color(text_color)
        .when(active, |this| this.font_weight(FontWeight::SEMIBOLD))
        .when(!active, |this| this.hover(|s| s.bg(theme.hover)))
        .on_click(on_click)
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(
            div()
                .flex_shrink_0()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(right_color)
                .child(right_label),
        )
}

/// Renders compact horizontal scope chips when the scopes sidebar does not fit: the fixed
/// scopes, the listed providers, then the "+ Add provider" chip — the same list (and order)
/// as the wide sidebar.
pub(super) fn render_narrow_scope_row(
    scope: &ModelScope,
    snapshot: &CatalogSnapshot,
    scroll: &gpui::ScrollHandle,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let chips: Vec<_> = compact_scope_items(snapshot)
        .into_iter()
        .enumerate()
        .map(|(ix, item)| {
            let chip = div()
                .id(("mpx-narrow-scope", ix))
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .h(px(24.0))
                .px(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .text_size(theme.font_sizes.fs_12);
            match item {
                CompactScopeItem::Scope {
                    scope: target,
                    label,
                } => {
                    let active = *scope == target;
                    let provider_meta = match &target {
                        ModelScope::Provider(pid) => {
                            snapshot.providers.iter().find(|p| &p.id == pid)
                        }
                        _ => None,
                    };
                    let icon_color = if active {
                        theme.accent_text
                    } else {
                        theme.fg_dim
                    };
                    let count = match &target {
                        ModelScope::Provider(pid) => snapshot
                            .rows
                            .iter()
                            .filter(|r| &r.model.route.provider == pid)
                            .count()
                            .into(),
                        ModelScope::All => Some(snapshot.rows.len()),
                        _ => None,
                    };
                    chip.border_color(if active {
                        theme.accent_line
                    } else {
                        theme.line_strong
                    })
                    .bg(if active {
                        theme.accent_soft
                    } else {
                        transparent_black()
                    })
                    .text_color(if active {
                        theme.accent_text
                    } else {
                        theme.fg_dim
                    })
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(!active, |this| this.hover(|s| s.bg(theme.hover)))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.set_scope(target.clone(), cx);
                    }))
                    .children(provider_meta.map(|p| provider_icon(p, icon_color, px(13.0))))
                    .child(label)
                    .when_some(count, |d, n| {
                        d.child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(if active {
                                    theme.accent_text
                                } else {
                                    theme.fg_faint
                                })
                                .child(n.to_string()),
                        )
                    })
                }
                CompactScopeItem::AddProvider => chip
                    .border_dashed()
                    .border_color(theme.line_strong)
                    .text_color(theme.fg_dim)
                    .hover(|s| s.bg(theme.hover))
                    .on_click(
                        cx.listener(|this, _, _window, cx| this.emit_open_provider_settings(cx)),
                    )
                    .child(plus_icon(theme.fg_dim, px(12.0)))
                    .child(t!("overlay-models-scope-add-provider")),
            }
        })
        .collect();

    chip_strip("mpx-narrow-scopes", true, scroll)
        .w_full()
        .items_center()
        .gap(theme.spacing.s6)
        .pb(theme.spacing.s6)
        .children(chips)
        .into_any_element()
}

/// Width of the wide-layout scopes sidebar.
pub(super) const SCOPES_SIDEBAR_W_PX: f32 = 236.0;
const MODAL_MAX_W_PX: f32 = 1080.0;
/// Horizontal scrim padding on each side of the modal (`theme.spacing.s16`).
const MODAL_SIDE_PAD_PX: f32 = 16.0;
/// Narrowest the model list column may get before the sidebar collapses into chips.
const LIST_MIN_W_PX: f32 = 380.0;
const DETAIL_NARROW_BELOW_PX: f32 = 860.0;

/// Detail pane width for a given viewport width.
pub(super) fn detail_pane_width(viewport_w: f32) -> f32 {
    if viewport_w < DETAIL_NARROW_BELOW_PX {
        290.0
    } else {
        340.0
    }
}

/// Whether the two-column (scopes sidebar + list + detail) layout fits the modal.
pub(super) fn scopes_sidebar_fits(viewport_w: f32) -> bool {
    let modal_w = (viewport_w - 2.0 * MODAL_SIDE_PAD_PX).min(MODAL_MAX_W_PX);
    modal_w >= SCOPES_SIDEBAR_W_PX + LIST_MIN_W_PX + detail_pane_width(viewport_w)
}

/// One entry of the provider list shared by the wide sidebar and the compact chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProviderListItem<'a> {
    Provider(&'a ProviderEntry),
    /// Trailing "+ Add provider": opens Settings → Providers.
    AddProvider,
}

/// The listed (usable, catalogued) providers in catalog order, then "+ Add provider".
///
/// Order comes from the snapshot alone, so statuses arriving later only add or remove
/// entries — they never reshuffle the ones already shown.
pub(super) fn provider_list_items(providers: &[ProviderEntry]) -> Vec<ProviderListItem<'_>> {
    providers
        .iter()
        .filter(|p| p.is_listed())
        .map(ProviderListItem::Provider)
        .chain(std::iter::once(ProviderListItem::AddProvider))
        .collect()
}

/// One chip in the compact scope row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CompactScopeItem {
    Scope { scope: ModelScope, label: String },
    AddProvider,
}

/// Compact row contents: fixed scopes, then [`provider_list_items`] — the same provider
/// list (and order) as the wide sidebar.
pub(super) fn compact_scope_items(snapshot: &CatalogSnapshot) -> Vec<CompactScopeItem> {
    let fixed = [
        (ModelScope::Recent, t!("overlay-models-scope-recent")),
        (
            ModelScope::Favourites,
            t!("overlay-models-scope-favourites"),
        ),
        (ModelScope::All, t!("overlay-models-scope-all-short")),
    ]
    .into_iter()
    .map(|(scope, label)| CompactScopeItem::Scope { scope, label });
    let providers = provider_list_items(&snapshot.providers)
        .into_iter()
        .map(|item| match item {
            ProviderListItem::Provider(p) => CompactScopeItem::Scope {
                scope: ModelScope::Provider(p.id.clone()),
                label: p.display_name.clone(),
            },
            ProviderListItem::AddProvider => CompactScopeItem::AddProvider,
        });
    fixed.chain(providers).collect()
}
