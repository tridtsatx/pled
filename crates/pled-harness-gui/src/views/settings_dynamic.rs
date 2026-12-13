//! Dynamic live-data row model (`DynamicRow`, `SearchableRow`, `SettingsFocusTarget`),
//! input-to-dynamic-row builder, and jump-target highlight / scroll-to-view helpers for
//! [`super::SettingsView`].

use std::collections::{BTreeSet, HashMap};

use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};
use pled_harness_app::settings_catalog::{self, Row};
use pled_harness_config::registry::SettingsTab;
use pled_harness_i18n::t;
use pled_harness_types::AuthState;

use crate::icons::arrow_right_icon;
use crate::theme::{Theme, mix};
use crate::widgets::{Button, Chip, ChipTone};

use super::settings::SettingsView;
use super::settings_logic::{
    RuleDecisionKind, SettingsAction, SettingsInput, collect_permission_rules,
};
use super::settings_row::highlighted_text;
use super::settings_search::RankedSettingHit;
use super::settings_sections::section_heading;

/// Identity of a dynamic (non-catalog) row rendered inside Settings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DynamicRowTarget {
    Theme,
    ModelPickerView,
    Provider(String),
    McpServer(String),
    Profile(String),
    Rule {
        kind: RuleDecisionKind,
        pattern: String,
    },
    Shortcut(String),
    Daemon,
}

/// Target row that Settings can jump to, highlight, and scroll into view.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsFocusTarget {
    Static(&'static str),
    Dynamic(DynamicRowTarget),
}

/// Dynamic row indexed alongside static `settings_catalog` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicRow {
    pub tab: SettingsTab,
    pub group: String,
    pub label: String,
    pub key: String,
    pub description: String,
    pub target: DynamicRowTarget,
}

/// Unified searchable item: either a static registry setting or a live dynamic row.
#[derive(Clone, Debug, PartialEq)]
pub enum SearchableRow {
    Static(Row),
    Dynamic(DynamicRow),
}

impl SearchableRow {
    pub fn tab(&self) -> SettingsTab {
        match self {
            Self::Static(r) => r.tab,
            Self::Dynamic(d) => d.tab,
        }
    }

    pub fn group(&self) -> &str {
        match self {
            Self::Static(r) => r.group,
            Self::Dynamic(d) => &d.group,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Static(r) => r.entry.label,
            Self::Dynamic(d) => &d.label,
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Self::Static(r) => r.entry.dotted_key,
            Self::Dynamic(d) => &d.key,
        }
    }

    pub fn description(&self) -> &str {
        match self {
            Self::Static(r) => r.entry.description,
            Self::Dynamic(d) => &d.description,
        }
    }

    pub fn focus_target(&self) -> SettingsFocusTarget {
        match self {
            Self::Static(r) => SettingsFocusTarget::Static(r.entry.dotted_key),
            Self::Dynamic(d) => SettingsFocusTarget::Dynamic(d.target.clone()),
        }
    }

    pub fn as_static(&self) -> Option<Row> {
        match self {
            Self::Static(r) => Some(*r),
            Self::Dynamic(_) => None,
        }
    }

    pub fn as_dynamic(&self) -> Option<&DynamicRow> {
        match self {
            Self::Static(_) => None,
            Self::Dynamic(d) => Some(d),
        }
    }
}

/// Collects all dynamic rows rendered by Settings from live daemon & config data.
pub fn dynamic_rows_from_input(input: &SettingsInput) -> Vec<DynamicRow> {
    let mut out = Vec::new();

    // Appearance tab: GUI-only Dark / Light theme switch.
    out.push(DynamicRow {
        tab: SettingsTab::Appearance,
        group: t!("settings-appearance-theme-heading"),
        label: t!("settings-appearance-theme-title"),
        key: "gui.theme".to_owned(),
        description: t!("settings-dynamic-theme-desc"),
        target: DynamicRowTarget::Theme,
    });

    // Appearance tab: GUI-only model picker view.
    out.push(DynamicRow {
        tab: SettingsTab::Appearance,
        group: t!("settings-appearance-picker-heading"),
        label: t!("settings-appearance-picker-title"),
        key: "gui.model_picker_view".to_owned(),
        description: t!("settings-dynamic-picker-desc"),
        target: DynamicRowTarget::ModelPickerView,
    });

    // Providers tab: daemon auth providers (or fallback config providers).
    if !input.providers.is_empty() {
        for p in &input.providers {
            let description = if p.auth_kind == "external_cli" {
                let pres = super::external_cli_auth::classify_external_cli_row(p);
                format!("{} · {}", pres.via_label, pres.status_text)
            } else {
                let status = match &p.state {
                    AuthState::Configured if p.auth_kind == "local" => {
                        t!("settings-dynamic-provider-local")
                    }
                    AuthState::Configured => t!("settings-dynamic-provider-signed-in"),
                    AuthState::NeedsAttention { .. } => {
                        t!("settings-dynamic-provider-needs-attention")
                    }
                    AuthState::NotConfigured => t!("settings-dynamic-provider-signed-out"),
                };
                if p.detail.trim().is_empty() {
                    format!("{} · {status}", p.auth_kind)
                } else {
                    format!("{} · {status}", p.detail)
                }
            };
            out.push(DynamicRow {
                tab: SettingsTab::Providers,
                group: t!("settings-dynamic-group-providers"),
                label: p.display_name.clone(),
                key: format!("providers.{}", p.id),
                description,
                target: DynamicRowTarget::Provider(p.id.clone()),
            });
        }
    } else {
        for (id, pcfg) in &input.config.providers {
            let description = if pcfg.base_url.is_empty() {
                pcfg.effective_dialect().as_str().to_owned()
            } else {
                format!("{} · {}", pcfg.effective_dialect().as_str(), pcfg.base_url)
            };
            out.push(DynamicRow {
                tab: SettingsTab::Providers,
                group: t!("settings-dynamic-group-providers"),
                label: id.clone(),
                key: format!("providers.{id}"),
                description,
                target: DynamicRowTarget::Provider(id.clone()),
            });
        }
    }

    // Model tab: harness profiles.
    for profile in &super::settings_profiles::ProfileSectionItem::for_config(&input.config) {
        out.push(DynamicRow {
            tab: SettingsTab::Model,
            group: t!("settings-dynamic-group-profiles"),
            label: profile.name.to_string(),
            key: format!("profiles.{}", profile.id),
            description: format!("{} ({})", profile.blurb, profile.match_pattern),
            target: DynamicRowTarget::Profile(profile.id.clone()),
        });
    }

    // Tools tab: MCP servers (runtime union config).
    let runtime_by_name: HashMap<&str, &pled_harness_types::McpServerInfo> = input
        .mcp_servers
        .iter()
        .map(|s| (s.name.as_str(), s))
        .collect();
    let mut mcp_names: BTreeSet<String> = input.config.mcp.servers.keys().cloned().collect();
    for s in &input.mcp_servers {
        mcp_names.insert(s.name.clone());
    }
    for name in mcp_names {
        let cfg = input.config.mcp.servers.get(&name);
        let rt = runtime_by_name.get(name.as_str()).copied();
        let transport = match cfg {
            Some(c) if c.url.as_ref().is_some_and(|u| !u.is_empty()) => {
                format!("http · {}", c.url.as_deref().unwrap_or_default())
            }
            Some(c) if !c.command.is_empty() => format!("stdio · {}", c.command),
            _ => t!("settings-dynamic-mcp-server"),
        };
        let status = rt
            .map(|r| r.status.to_string())
            .unwrap_or_else(|| t!("settings-dynamic-mcp-configured"));
        out.push(DynamicRow {
            tab: SettingsTab::Tools,
            group: "MCP".to_owned(),
            label: name.clone(),
            key: format!("mcp.servers.{name}"),
            description: format!("{transport} · {status}"),
            target: DynamicRowTarget::McpServer(name),
        });
    }

    // Tools tab: remembered permission rules.
    for rule in collect_permission_rules(&input.config, &input.extra_rules) {
        out.push(DynamicRow {
            tab: SettingsTab::Tools,
            group: t!("settings-dynamic-group-rules"),
            label: rule.pattern.clone(),
            key: format!("permissions.{}.{}", rule.kind.label(), rule.pattern),
            description: format!("{} · {}", rule.kind.display_label(), rule.scope.label()),
            target: DynamicRowTarget::Rule {
                kind: rule.kind,
                pattern: rule.pattern,
            },
        });
    }

    // Input tab: keybindings reference.
    for shortcut in &input.shortcuts {
        let chords: String = shortcut
            .chords
            .iter()
            .map(|c| c.iter().map(|k| k.as_ref()).collect::<Vec<_>>().join("+"))
            .collect::<Vec<_>>()
            .join(" / ");
        out.push(DynamicRow {
            tab: SettingsTab::Input,
            group: t!(
                "settings-dynamic-group-keybindings",
                section = &*shortcut.section
            ),
            label: shortcut.label.to_string(),
            key: chords,
            description: shortcut
                .note
                .as_ref()
                .map(|n| n.to_string())
                .unwrap_or_else(|| shortcut.section.to_string()),
            target: DynamicRowTarget::Shortcut(shortcut.label.to_string()),
        });
    }

    // Shell tab: daemon status card.
    if let Some(daemon) = &input.daemon {
        out.push(DynamicRow {
            tab: SettingsTab::Shell,
            group: t!("settings-dynamic-group-daemon"),
            label: t!("settings-dynamic-daemon-status"),
            key: daemon.socket_path.to_string(),
            description: format!("{} · {}", daemon.version, daemon.memory_summary),
            target: DynamicRowTarget::Daemon,
        });
    }

    out
}

pub(super) fn render_dynamic_search_hit(
    ix: usize,
    row: &DynamicRow,
    hit: &RankedSettingHit,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let label_el = if hit.label_highlights.is_empty() {
        div()
            .min_w_0()
            .truncate()
            .child(row.label.clone())
            .into_any_element()
    } else {
        highlighted_text(&row.label, &hit.label_highlights, theme)
    };
    let key_el = if hit.key_highlights.is_empty() {
        div()
            .min_w_0()
            .truncate()
            .child(row.key.clone())
            .into_any_element()
    } else {
        highlighted_text(&row.key, &hit.key_highlights, theme)
    };
    let tab = row.tab;
    let target = SettingsFocusTarget::Dynamic(row.target.clone());

    div()
        .id(("settings-dyn-hit", ix))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s16)
        .py(theme.spacing.s12)
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .hover(|s| s.bg(theme.hover))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.jump_to_target(tab, target.clone(), window, cx);
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme.spacing.s2)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(label_el),
                )
                .when(!row.description.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_dim)
                            .truncate()
                            .child(row.description.clone()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(format!(
                            "{} · {} · ",
                            settings_catalog::tab_label(row.tab),
                            row.group
                        ))
                        .child(key_el),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(settings_catalog::tab_label(row.tab))
                .child(arrow_right_icon(theme.fg_faint, px(13.0))),
        )
        .into_any_element()
}

/// Wraps any Settings row/card to apply jump-target highlight styling and one-shot scroll-to-view.
pub(super) fn decorate_focus_target(
    content: AnyElement,
    target: SettingsFocusTarget,
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let highlighted = view.is_target_highlighted(&target);
    let pending_scroll = view.is_target_pending_scroll(&target);
    if !highlighted && !pending_scroll {
        return content;
    }
    let weak = cx.weak_entity();
    let scroll_target = target.clone();
    div()
        .w_full()
        .when(highlighted, |this| {
            this.rounded(theme.radii.md)
                .bg(mix(theme.surface, theme.accent, 0.12))
                .border_l(theme.borders.thick)
                .border_color(theme.accent)
                .px(theme.spacing.s4)
        })
        .when(pending_scroll, |this| {
            this.on_children_prepainted(move |children_bounds, window, cx| {
                let Some(bounds) = children_bounds.first().copied() else {
                    return;
                };
                let target_clone = scroll_target.clone();
                let weak_inner = weak.clone();
                window.defer(cx, move |_window, cx| {
                    if let Some(entity) = weak_inner.upgrade() {
                        entity.update(cx, |view, cx| {
                            view.scroll_to_target_bounds(&target_clone, bounds, cx);
                        });
                    }
                });
            })
        })
        .child(content)
        .into_any_element()
}

pub(super) fn render_rules_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let rules = collect_permission_rules(&view.config, &view.input.extra_rules);

    let rows: Vec<AnyElement> = rules
        .iter()
        .enumerate()
        .map(|(ix, rule)| {
            let tone = match rule.kind {
                RuleDecisionKind::Allow => ChipTone::Green,
                RuleDecisionKind::Ask => ChipTone::Yellow,
                RuleDecisionKind::Deny => ChipTone::Red,
            };
            let rule_clone = rule.clone();
            let focus_kind = rule.kind;
            let focus_pat = rule.pattern.clone();

            let row_el = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s12)
                .min_h(px(40.0))
                .px(theme.spacing.s12)
                .py(theme.spacing.s6)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .rounded(theme.radii.sm)
                .bg(theme.surface)
                .child(Chip::new(rule.kind.display_label()).tone(tone))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_strong)
                        .truncate()
                        .child(rule.pattern.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(rule.scope.label()),
                )
                .child(
                    Button::new(
                        ("settings-rule-remove", ix),
                        t!("settings-dynamic-rule-remove"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.emit_action(
                            SettingsAction::RemoveRule {
                                kind: rule_clone.kind,
                                pattern: rule_clone.pattern.clone(),
                                scope: rule_clone.scope,
                            },
                            cx,
                        );
                    })),
                )
                .into_any_element();

            decorate_focus_target(
                row_el,
                SettingsFocusTarget::Dynamic(DynamicRowTarget::Rule {
                    kind: focus_kind,
                    pattern: focus_pat,
                }),
                view,
                theme,
                cx,
            )
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(section_heading(
            &t!("settings-dynamic-rules-heading"),
            theme,
        ))
        .when(rules.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-dynamic-rules-empty")),
            )
        })
        .when(!rules.is_empty(), |this| {
            this.child(div().flex().flex_col().gap(theme.spacing.s4).children(rows))
        })
        .into_any_element()
}
