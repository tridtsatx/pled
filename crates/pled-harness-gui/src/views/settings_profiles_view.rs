//! The Model tab's profile cards (one per tier, from the effective profile) and the editor
//! of one tier under them: the tier's `profiles.<tier>.*` registry rows drawn with the
//! ordinary setting controls, so a change goes through the same write path as any row,
//! plus "Reset to built-in", which drops the whole `[profiles.<tier>]` table.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div, px};
use pled_harness_app::settings_catalog::Row;
use pled_harness_config::registry::{self, SettingsTab};
use pled_harness_i18n::t;
use pled_harness_types::ModelTier;

use crate::theme::Theme;
use crate::widgets::{Button, Chip, ChipTone};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_profiles::{ProfileSectionItem, profile_keys, profile_table_key, row_applies};
use super::settings_row::{SettingRowOpts, render_setting_row};

impl SettingsView {
    /// Opens the editor of `tier`'s profile under the cards (the Edit button, the model
    /// picker's "Edit profiles").
    pub fn open_profile_editor(&mut self, tier: ModelTier, cx: &mut Context<Self>) {
        self.editing_profile = Some(tier);
        self.open_select_key = None;
        self.pending_scroll_target = Some(SettingsFocusTarget::Dynamic(DynamicRowTarget::Profile(
            tier.as_str().to_owned(),
        )));
        cx.notify();
    }

    pub(super) fn close_profile_editor(&mut self, cx: &mut Context<Self>) {
        self.editing_profile = None;
        self.open_select_key = None;
        cx.notify();
    }
}

fn tier_tone(tier: ModelTier) -> ChipTone {
    match tier {
        ModelTier::Frontier => ChipTone::Accent,
        ModelTier::Standard => ChipTone::Strong,
        ModelTier::Flash => ChipTone::Cyan,
        ModelTier::Nano => ChipTone::Neutral,
    }
}

pub(super) fn render_profiles_section(
    view: &mut SettingsView,
    cols: u16,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let profiles = ProfileSectionItem::for_config(&view.config);
    let cards: Vec<AnyElement> = profiles
        .iter()
        .enumerate()
        .map(|(ix, profile)| render_card(view, ix, profile, theme, cx))
        .collect();
    let editing = view.editing_profile.and_then(|tier| {
        profiles
            .iter()
            .find(|profile| profile.tier == tier)
            .map(|profile| (tier, profile.name.clone()))
    });
    let editor = editing.map(|(tier, name)| render_editor(view, tier, &name, window, theme, cx));

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s12)
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(super::settings_row::render_inline_code_text(
                    &t!("settings-sections-profiles-hint"),
                    theme,
                )),
        )
        .child(
            div()
                .grid()
                .grid_cols(cols)
                .gap(theme.spacing.s12)
                .children(cards),
        )
        .children(editor)
        .into_any_element()
}

fn render_card(
    view: &SettingsView,
    ix: usize,
    profile: &ProfileSectionItem,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let tier = profile.tier;
    let editing = view.editing_profile == Some(tier);
    let kv_rows = profile.rows.iter().map(|row| {
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap_x(theme.spacing.s12)
            .gap_y(px(2.0))
            .text_size(theme.font_sizes.fs_12)
            .child(
                div()
                    .w(px(124.0))
                    .flex_shrink_0()
                    .text_color(theme.fg_dim)
                    .child(row.label.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.0))
                    .text_color(theme.fg)
                    .child(row.value.clone())
                    .when_some(row.note.clone(), |this, note| {
                        this.child(
                            div()
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(note),
                        )
                    }),
            )
    });

    let card = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s16)
        .bg(theme.surface)
        .border(theme.borders.thin)
        .border_color(if editing {
            theme.accent_line
        } else {
            theme.line
        })
        .rounded(theme.radii.md)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .child(Chip::new(profile.name.clone()).tone(tier_tone(tier)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(profile.name.clone()),
                )
                .when(profile.customized, |this| {
                    this.child(Chip::new(t!("settings-profiles-customized")))
                })
                .child(
                    Button::new(
                        ("settings-profile-edit", ix),
                        t!("settings-sections-button-edit"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.open_profile_editor(tier, cx);
                    })),
                ),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(profile.blurb.clone()),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(t!(
                    "settings-sections-profiles-applies-to",
                    pattern = &*profile.match_pattern
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .pt(theme.spacing.s4)
                .children(kv_rows),
        )
        .into_any_element();

    decorate_focus_target(
        card,
        SettingsFocusTarget::Dynamic(DynamicRowTarget::Profile(profile.id.clone())),
        view,
        theme,
        cx,
    )
}

fn render_editor(
    view: &mut SettingsView,
    tier: ModelTier,
    name: &str,
    window: &mut Window,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let customized = !view.config.profiles.tier(tier).is_empty();
    let group = registry::placement(profile_keys(tier)[0]).map_or("", |group| group.name);
    // Collected first: the rows read the config the row renderer borrows mutably.
    let shown: Vec<Row> = profile_keys(tier)
        .iter()
        .filter(|key| row_applies(&view.config, tier, key))
        .filter_map(|key| registry::find_entry(key))
        .map(|entry| Row {
            tab: SettingsTab::Model,
            group,
            entry,
        })
        .collect();
    let rows: Vec<AnyElement> = shown
        .into_iter()
        .map(|row| {
            render_setting_row(
                view,
                row,
                SettingRowOpts {
                    show_tab: false,
                    hide_key: false,
                    hit: None,
                },
                window,
                theme,
                cx,
            )
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s16)
        .bg(theme.surface)
        .border(theme.borders.thin)
        .border_color(theme.accent_line)
        .rounded(theme.radii.md)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(t!("settings-profiles-editor-title", tier = name)),
                )
                .child(
                    Button::new(
                        "settings-profile-reset",
                        t!("settings-profiles-editor-reset"),
                    )
                    .ghost()
                    .small()
                    .disabled(!customized)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reset_setting(profile_table_key(tier), window, cx);
                    })),
                )
                .child(
                    Button::new("settings-profile-done", t!("settings-profiles-editor-done"))
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_profile_editor(cx);
                            this.restore_focus(window, cx);
                        })),
                ),
        )
        .child(div().flex().flex_col().children(rows))
        .into_any_element()
}
