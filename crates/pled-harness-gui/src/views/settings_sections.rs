//! Tab-specific custom sections for [`super::SettingsView`]: MCP servers (providers: `settings_providers`).

use std::collections::{BTreeSet, HashMap};

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px};
use pled_harness_i18n::t;
use pled_harness_types::McpServerInfo;

use crate::theme::Theme;
use crate::widgets::{Button, ErrorText};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target};
use super::settings_logic::SettingsAction;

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

            let server_name = name.clone();
            let focus_name = name.clone();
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
                                        .font_family(theme.fonts.mono.clone())
                                        .text_size(theme.font_sizes.fs_12)
                                        .text_color(theme.fg_strong)
                                        .truncate()
                                        .child(name),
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
                            Button::new(
                                ("settings-mcp-edit", ix),
                                t!("settings-sections-button-edit"),
                            )
                            .ghost()
                            .small()
                            .on_click(cx.listener(
                                move |this, _, _window, cx| {
                                    this.emit_action(
                                        SettingsAction::EditMcpServer(server_name.clone()),
                                        cx,
                                    );
                                },
                            )),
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
                .child(t!("settings-sections-mcp-hint")),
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
                .items_center()
                .gap(theme.spacing.s8)
                .pt(theme.spacing.s4)
                .child(
                    Button::new("settings-mcp-add", t!("settings-sections-mcp-button-add"))
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.emit_action(SettingsAction::AddMcpServer, cx);
                        })),
                )
                .child(
                    Button::new(
                        "settings-mcp-import",
                        t!("settings-sections-mcp-button-import"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.emit_action(SettingsAction::ImportMcp, cx);
                    })),
                ),
        )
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
