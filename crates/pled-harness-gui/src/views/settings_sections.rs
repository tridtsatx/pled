//! Tab-specific custom sections for [`super::SettingsView`]: MCP servers (with OAuth status &
//! actions) and live permission rules (global/project/session groups, add/remove, clear session).

use std::collections::{BTreeSet, HashMap};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Focusable, FontWeight, SharedString, Window, div, px};
use pled_harness_i18n::{key, t};
use pled_harness_types::{McpServerInfo, PermissionRuleKindWire, PermissionRuleScopeWire};

use crate::icons::plus_icon;
use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{Button, Chip, ChipTone, ErrorText, SegmentedControl, SegmentedOption};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::{
    McpAuthBadge, PermissionRuleItem, RuleDecisionKind, RuleScope, SettingsAction,
    classify_mcp_auth_state, collect_permission_rules_snapshot, count_session_grants,
    rule_kind_to_wire, rule_scope_to_wire,
};

/// Operation dispatched by [`render_rules_section_interactive`] into [`RulesDraftState::apply`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesDraftOp {
    Open,
    Close,
    SetScope(PermissionRuleScopeWire),
    SetKind(PermissionRuleKindWire),
    ClearError,
    Submit,
}

/// Optional UI draft state for the inline Add Rule form inside [`render_rules_section_interactive`].
pub struct RulesDraftState {
    pub open: bool,
    pub scope: PermissionRuleScopeWire,
    pub kind: PermissionRuleKindWire,
    pub input: Option<Entity<InlineInput>>,
    pub error: Option<String>,
}

impl Default for RulesDraftState {
    fn default() -> Self {
        Self {
            open: false,
            scope: PermissionRuleScopeWire::Global,
            kind: PermissionRuleKindWire::Allow,
            input: None,
            error: None,
        }
    }
}

impl RulesDraftState {
    /// Applies a [`RulesDraftOp`], returning a [`SettingsAction`] when a rule is submitted.
    pub fn apply(
        &mut self,
        op: RulesDraftOp,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Option<SettingsAction> {
        match op {
            RulesDraftOp::Open => {
                self.open_form(window, cx);
                None
            }
            RulesDraftOp::Close => {
                self.close_form(window, cx);
                None
            }
            RulesDraftOp::SetScope(scope) => {
                self.scope = scope;
                cx.notify();
                None
            }
            RulesDraftOp::SetKind(kind) => {
                self.kind = kind;
                cx.notify();
                None
            }
            RulesDraftOp::ClearError => {
                if self.error.take().is_some() {
                    cx.notify();
                }
                None
            }
            RulesDraftOp::Submit => self.submit(window, cx),
        }
    }

    pub fn open_form(&mut self, window: &mut Window, cx: &mut Context<SettingsView>) {
        self.open = true;
        self.error = None;
        let input = match &self.input {
            Some(existing) => existing.clone(),
            None => {
                let entity = cx.new(|cx| {
                    InlineInput::localized(key!("settings-rules-pattern-placeholder"), cx)
                });
                self.input = Some(entity.clone());
                entity
            }
        };
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn close_form(&mut self, window: &Window, cx: &mut Context<SettingsView>) {
        self.open = false;
        self.error = None;
        if let Some(input) = &self.input {
            input.update(cx, |field, cx| field.clear(window, cx));
        }
        cx.notify();
    }

    pub fn submit(
        &mut self,
        window: &Window,
        cx: &mut Context<SettingsView>,
    ) -> Option<SettingsAction> {
        let raw = self.input.as_ref()?.read(cx).text().trim().to_owned();
        if raw.is_empty() {
            self.error = Some(t!("settings-rules-error-empty"));
            cx.notify();
            return None;
        }
        let action = SettingsAction::MutatePermissionRule {
            scope: self.scope,
            kind: self.kind,
            rule: raw,
            remove: false,
        };
        self.open = false;
        self.error = None;
        if let Some(input) = &self.input {
            input.update(cx, |field, cx| field.clear(window, cx));
        }
        cx.notify();
        Some(action)
    }
}

pub(super) fn render_mcp_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let servers = &view.input.mcp_servers;
    let config = &view.config;
    let runtime_by_name: HashMap<&str, &McpServerInfo> =
        servers.iter().map(|s| (s.name.as_str(), s)).collect();
    let mut all_names: BTreeSet<String> = config.mcp.servers.keys().cloned().collect();
    for s in servers {
        all_names.insert(s.name.clone());
    }
    let rows: Vec<AnyElement> = all_names
        .into_iter()
        .enumerate()
        .map(|(ix, name)| {
            let cfg = config.mcp.servers.get(&name);
            let rt = runtime_by_name.get(name.as_str()).copied();
            let how = match cfg {
                Some(c) if c.url.as_ref().is_some_and(|u| !u.is_empty()) => {
                    format!("http · {}", c.url.as_deref().unwrap_or_default())
                }
                Some(c) if !c.command.is_empty() => {
                    if c.args.is_empty() {
                        format!("stdio · {}", c.command)
                    } else {
                        format!("stdio · {} {}", c.command, c.args.join(" "))
                    }
                }
                _ => t!("settings-sections-mcp-configured-server"),
            };
            let tools_text = rt.map_or_else(
                || "—".to_owned(),
                |info| t!("settings-sections-mcp-tools", count = info.tools),
            );
            let (state_text, mcp_error) = match (rt, cfg) {
                (Some(info), Some(c)) if c.lazy => (
                    t!("settings-sections-mcp-state-lazy", status = &info.status),
                    info.error.clone(),
                ),
                (Some(info), _) => (info.status.clone(), info.error.clone()),
                (None, Some(c)) if !c.enabled => (t!("settings-sections-mcp-state-disabled"), None),
                (None, Some(c)) if c.lazy => {
                    (t!("settings-sections-mcp-state-lazy-not-started"), None)
                }
                (None, _) => (t!("settings-sections-mcp-state-stopped"), None),
            };
            let auth_badge =
                classify_mcp_auth_state(rt, view.input.mcp_auth_in_progress.contains(&name));
            let (server_name, focus_name, auth_server) = (name.clone(), name.clone(), name.clone());
            let card = div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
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
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(140.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(theme.spacing.s6)
                                        .child(
                                            div()
                                                .font_family(theme.fonts.mono.clone())
                                                .text_size(theme.font_sizes.fs_12)
                                                .text_color(theme.fg_strong)
                                                .truncate()
                                                .child(name),
                                        )
                                        .children(render_mcp_auth_badge(auth_badge)),
                                )
                                .child(
                                    div()
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_dim)
                                        .truncate()
                                        .child(how),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_dim)
                                .child(tools_text),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_faint)
                                .child(state_text),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(theme.spacing.s4)
                                .children(render_mcp_auth_button(ix, auth_badge, auth_server, cx))
                                .child(
                                    Button::new(
                                        ("settings-mcp-edit", ix),
                                        t!("settings-sections-button-edit"),
                                    )
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.emit_action(
                                                SettingsAction::EditMcpServer(server_name.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        ),
                )
                .when_some(mcp_error, |this, err| {
                    this.child(
                        ErrorText::new(("settings-mcp-err", ix), &err)
                            .color(theme.red)
                            .text_size(theme.font_sizes.fs_11),
                    )
                })
                .into_any_element();
            decorate_focus_target(
                card,
                SettingsFocusTarget::Dynamic(DynamicRowTarget::McpServer(focus_name)),
                view,
                theme,
                cx,
            )
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme.spacing.s6)
        .child(section_heading(&t!("settings-sections-mcp-heading"), theme))
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(super::settings_row::render_inline_code_text(
                    &t!("settings-sections-mcp-hint"),
                    theme,
                )),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .children(rows),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s8)
                .pt(theme.spacing.s4)
                .child(
                    Button::new("settings-mcp-add", t!("settings-sections-mcp-button-add"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.emit_action(SettingsAction::AddMcpServer, cx)
                        })),
                )
                .child(
                    Button::new(
                        "settings-mcp-import",
                        t!("settings-sections-mcp-button-import"),
                    )
                    .ghost()
                    .small()
                    .on_click(
                        cx.listener(|this, _, _, cx| {
                            this.emit_action(SettingsAction::ImportMcp, cx)
                        }),
                    ),
                ),
        )
        .into_any_element()
}

fn render_mcp_auth_badge(badge: McpAuthBadge) -> Option<AnyElement> {
    let (label, tone) = match badge {
        McpAuthBadge::None => return None,
        McpAuthBadge::AuthRequired => (t!("settings-mcp-auth-required"), ChipTone::Yellow),
        McpAuthBadge::Authorizing => (t!("settings-mcp-auth-in-progress"), ChipTone::Cyan),
        McpAuthBadge::SignedIn => (t!("settings-mcp-auth-signed-in"), ChipTone::Green),
    };
    Some(Chip::new(label).tone(tone).into_any_element())
}

fn render_mcp_auth_button(
    ix: usize,
    badge: McpAuthBadge,
    server: String,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let btn = match badge {
        McpAuthBadge::None => return None,
        McpAuthBadge::AuthRequired => Button::new(
            ("settings-mcp-auth-in", ix),
            t!("settings-provider-auth-button-sign-in"),
        )
        .primary()
        .small()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.emit_action(SettingsAction::McpAuth(server.clone()), cx)
        })),
        McpAuthBadge::Authorizing => Button::new(
            ("settings-mcp-auth-cancel", ix),
            t!("settings-remote-button-cancel"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.emit_action(SettingsAction::CancelMcpAuth(server.clone()), cx)
        })),
        McpAuthBadge::SignedIn => Button::new(
            ("settings-mcp-auth-out", ix),
            t!("settings-provider-auth-button-sign-out"),
        )
        .ghost()
        .small()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.emit_action(SettingsAction::McpLogout(server.clone()), cx)
        })),
    };
    Some(btn.into_any_element())
}

/// Interactive permission rules section with inline Add Rule form (for Wave C2b wiring).
///
/// Typical host call:
/// ```ignore
/// render_rules_section_interactive(view, &view.rules_draft, theme, cx, |this, op, window, cx| {
///     if let Some(action) = this.rules_draft.apply(op, window, cx) {
///         this.emit_action(action, cx);
///     }
/// })
/// ```
pub fn render_rules_section_interactive(
    view: &SettingsView,
    draft: &RulesDraftState,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
    on_op: impl Fn(&mut SettingsView, RulesDraftOp, &mut Window, &mut Context<SettingsView>)
    + Clone
    + 'static,
) -> AnyElement {
    let on_open = on_op.clone();
    let add_btn = (!draft.open).then(|| {
        Button::new("settings-rules-open-add", t!("settings-rules-button-add"))
            .small()
            .leading_icon(plus_icon(theme.fg_dim, px(11.0)))
            .on_click(cx.listener(move |this, _, window, cx| {
                on_open(this, RulesDraftOp::Open, window, cx);
            }))
            .into_any_element()
    });
    let form = draft
        .open
        .then(|| render_rules_add_form(draft, theme, on_op, cx));
    render_rules_groups(view, add_btn, form, theme, cx)
}

fn render_rules_add_form(
    draft: &RulesDraftState,
    theme: &Theme,
    on_op: impl Fn(&mut SettingsView, RulesDraftOp, &mut Window, &mut Context<SettingsView>)
    + Clone
    + 'static,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let scope_opts = vec![
        SegmentedOption::new(
            PermissionRuleScopeWire::Global,
            t!("settings-rule-scope-everywhere"),
        ),
        SegmentedOption::new(
            PermissionRuleScopeWire::Project,
            t!("settings-rule-scope-project"),
        ),
        SegmentedOption::new(
            PermissionRuleScopeWire::Session,
            t!("settings-rule-scope-session"),
        ),
    ];
    let kind_opts = vec![
        SegmentedOption::new(
            PermissionRuleKindWire::Allow,
            t!("settings-rule-kind-allow"),
        ),
        SegmentedOption::new(PermissionRuleKindWire::Deny, t!("settings-rule-kind-deny")),
    ];
    let (on_scope, on_kind, on_save, on_cancel) =
        (on_op.clone(), on_op.clone(), on_op.clone(), on_op);
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s12)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.accent_line)
        .bg(theme.surface_2)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s8)
                .child(
                    SegmentedControl::new("settings-rules-draft-scope", scope_opts, draft.scope)
                        .on_change(cx.listener(move |this, next, w, cx| {
                            on_scope(this, RulesDraftOp::SetScope(*next), w, cx);
                        })),
                )
                .child(
                    SegmentedControl::new("settings-rules-draft-kind", kind_opts, draft.kind)
                        .on_change(cx.listener(move |this, next, w, cx| {
                            on_kind(this, RulesDraftOp::SetKind(*next), w, cx);
                        })),
                ),
        )
        .children(draft.input.clone())
        .when_some(draft.error.clone(), |d, err| {
            d.child(
                ErrorText::new("settings-rules-draft-err", &err)
                    .color(theme.red)
                    .text_size(theme.font_sizes.fs_11),
            )
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .child(
                    Button::new("settings-rules-save", t!("settings-rules-button-add"))
                        .primary()
                        .small()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            on_save(this, RulesDraftOp::Submit, w, cx);
                        })),
                )
                .child(
                    Button::new("settings-rules-cancel", t!("settings-remote-button-cancel"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            on_cancel(this, RulesDraftOp::Close, w, cx);
                        })),
                ),
        )
        .into_any_element()
}

/// Shared grouped live permission-rules renderer (used by `settings_dynamic::render_rules_section`
/// and [`render_rules_section_interactive`]).
pub(super) fn render_rules_groups(
    view: &SettingsView,
    add_button: Option<AnyElement>,
    add_form: Option<AnyElement>,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let rules = collect_permission_rules_snapshot(
        &view.config,
        view.input.permission_rules.as_deref(),
        &view.input.extra_rules,
    );
    let session_count = count_session_grants(&rules);
    let clear_label = if session_count > 0 {
        t!("settings-rules-clear-session-count", count = session_count)
    } else {
        t!("settings-rules-clear-session")
    };
    let groups = [
        (
            t!("settings-rules-group-global-allow"),
            RuleScope::Everywhere,
            RuleDecisionKind::Allow,
        ),
        (
            t!("settings-rules-group-global-deny"),
            RuleScope::Everywhere,
            RuleDecisionKind::Deny,
        ),
        (
            t!("settings-rules-group-project-allow"),
            RuleScope::Project,
            RuleDecisionKind::Allow,
        ),
        (
            t!("settings-rules-group-project-deny"),
            RuleScope::Project,
            RuleDecisionKind::Deny,
        ),
        (
            t!("settings-rules-group-session-allow"),
            RuleScope::Session,
            RuleDecisionKind::Allow,
        ),
    ];
    let mut rendered_groups = Vec::new();
    let mut row_ix = 0usize;
    for (title, scope, kind) in groups {
        let items: Vec<&PermissionRuleItem> = rules
            .iter()
            .filter(|r| r.scope == scope && r.kind == kind)
            .collect();
        if !items.is_empty() {
            rendered_groups.push(render_rule_group(
                title,
                &items,
                &mut row_ix,
                view,
                theme,
                cx,
            ));
        }
    }
    let other: Vec<&PermissionRuleItem> = rules
        .iter()
        .filter(|r| {
            r.kind == RuleDecisionKind::Ask
                || (r.scope == RuleScope::Session && r.kind == RuleDecisionKind::Deny)
        })
        .collect();
    if !other.is_empty() {
        rendered_groups.push(render_rule_group(
            t!("settings-rules-group-other"),
            &other,
            &mut row_ix,
            view,
            theme,
            cx,
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(section_heading(
                    &t!("settings-dynamic-rules-heading"),
                    theme,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .children(add_button)
                        .child(
                            Button::new("settings-rules-clear-session", clear_label)
                                .ghost()
                                .small()
                                .disabled(session_count == 0)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.emit_action(
                                        SettingsAction::ClearSessionPermissionGrants,
                                        cx,
                                    )
                                })),
                        ),
                ),
        )
        .children(add_form)
        .when(rules.is_empty(), |d| {
            d.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("settings-dynamic-rules-empty")),
            )
        })
        .when(!rendered_groups.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s8)
                    .children(rendered_groups),
            )
        })
        .into_any_element()
}

fn render_rule_group(
    title: String,
    items: &[&PermissionRuleItem],
    row_ix: &mut usize,
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let rows: Vec<AnyElement> = items
        .iter()
        .map(|rule| {
            let ix = *row_ix;
            *row_ix += 1;
            let tone = match rule.kind {
                RuleDecisionKind::Allow => ChipTone::Green,
                RuleDecisionKind::Ask => ChipTone::Yellow,
                RuleDecisionKind::Deny => ChipTone::Red,
            };
            let (rc, fk, fp) = ((*rule).clone(), rule.kind, rule.pattern.clone());
            let row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s12)
                .min_h(px(38.0))
                .px(theme.spacing.s12)
                .py(theme.spacing.s6)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .rounded(theme.radii.sm)
                .bg(theme.surface)
                .child(Chip::new(rule.kind.display_label()).tone(tone))
                .child(
                    div()
                        .id(("settings-rule-pat", ix))
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_strong)
                        .truncate()
                        .tooltip(text_tooltip(SharedString::from(rule.pattern.clone())))
                        .child(rule.pattern.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_11)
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let action = match rule_kind_to_wire(rc.kind) {
                            Some(kind) => SettingsAction::MutatePermissionRule {
                                scope: rule_scope_to_wire(rc.scope),
                                kind,
                                rule: rc.pattern.clone(),
                                remove: true,
                            },
                            None => SettingsAction::RemoveRule {
                                kind: rc.kind,
                                pattern: rc.pattern.clone(),
                                scope: rc.scope,
                            },
                        };
                        this.emit_action(action, cx);
                    })),
                )
                .into_any_element();
            decorate_focus_target(
                row,
                SettingsFocusTarget::Dynamic(DynamicRowTarget::Rule {
                    kind: fk,
                    pattern: fp,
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
        .gap(theme.spacing.s4)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(title),
                )
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(format!("{}", items.len())),
                ),
        )
        .child(div().flex().flex_col().gap(theme.spacing.s4).children(rows))
        .into_any_element()
}

pub(super) fn section_heading(title: &str, theme: &Theme) -> AnyElement {
    div()
        .text_size(theme.font_sizes.fs_11)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_dim)
        .child(title.to_owned())
        .into_any_element()
}
