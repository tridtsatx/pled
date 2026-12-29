//! Expanded body, raw toggle, copy bar, and bounded output cap bar for [`super::ToolRow`].

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use gpui::prelude::*;
use gpui::{AnyElement, App, ClipboardItem, Entity, FontWeight, Window, div, px};
use pled_harness_i18n::t;

use crate::icons::{check_icon, copy_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::activity::skeleton;
use crate::widgets::{Button, CodeBlock, IconButton};

use super::ansi::{MAX_EXPANDED_BYTES, MAX_EXPANDED_LINES, cap_output, strip_ansi};
use super::bash_view::{bash_text, render_bash_text};
use super::document::is_document_path;
use super::model::{ToolKind, ToolRowStatus, is_media_tool, short_cwd};
use super::parsers::parse_command_output;
use super::parsers::search::{parse_list_entries, parse_search_matches};
use super::renderers::render_command_output;
use super::tool_row::{ToolRow, ToolRowState};
use super::tool_row_background::render_background_body;
use super::tool_row_extras::{open_file_button, render_images};
use super::tool_row_kinds::{render_list_grid, render_patches_view, render_search_groups};

pub(super) fn render_expanded_body(
    view: &ToolRow,
    is_raw: bool,
    copied_cmd_hash: Option<u64>,
    state: Entity<ToolRowState>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let row = &view.row;
    let clean_output = strip_ansi(&row.output);
    let capped = cap_output(&clean_output, MAX_EXPANDED_LINES, MAX_EXPANDED_BYTES);

    let command_str = row
        .command
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            (row.kind == ToolKind::Bash && !row.summary.is_empty()).then_some(row.summary.as_str())
        });

    let structured_cmd = if row.kind == ToolKind::Bash && row.status != ToolRowStatus::Running {
        command_str.and_then(|cmd| parse_command_output(cmd, &clean_output))
    } else {
        None
    };

    let search_groups = (row.kind == ToolKind::Search)
        .then(|| parse_search_matches(capped.text))
        .flatten();
    let list_entries = if row.kind == ToolKind::List {
        parse_list_entries(capped.text)
    } else {
        Vec::new()
    };

    let has_patches = !row.patches.is_empty();
    let has_bg_note = row.status == ToolRowStatus::Backgrounded && row.background_task.is_some();
    let has_read_code = row.kind == ToolKind::Read && !capped.text.is_empty();
    let has_media_card = is_media_tool(&row.name)
        && matches!(row.status, ToolRowStatus::Running | ToolRowStatus::Ok);
    let has_structured = has_patches
        || has_bg_note
        || structured_cmd.is_some()
        || has_read_code
        || has_media_card
        || search_groups.is_some()
        || !list_entries.is_empty();

    let show_raw = is_raw || !has_structured;

    let main_content: AnyElement = if show_raw {
        render_raw_view(
            view,
            command_str,
            capped.text,
            copied_cmd_hash,
            state.clone(),
            cx,
        )
    } else if has_media_card {
        div()
            .w_full()
            .min_w_0()
            .p(theme.spacing.s8)
            .children(crate::transcript::media_card::render_media_card_inner(
                &view.id,
                row,
                view.live,
                view.extras.as_ref(),
                cx,
            ))
            .into_any_element()
    } else if has_patches {
        render_patches_view(&view.id, &row.patches, cx)
    } else if let Some(task) = &row.background_task
        && row.status == ToolRowStatus::Backgrounded
    {
        render_background_body(
            &view.id,
            task,
            view.on_open_task.clone(),
            state.read(cx).bg_output_scroll.clone(),
            cx,
        )
    } else if let Some(cmd_out) = structured_cmd.as_ref() {
        render_command_output(&view.id, cmd_out, window, cx)
    } else if has_read_code {
        div()
            .w_full()
            .min_w_0()
            .p(theme.spacing.s8)
            .child(
                CodeBlock::new((view.id.clone(), "read-code"), capped.text.to_owned())
                    .lang_hint(row.summary.clone())
                    // A PDF or Office read carries its own page and line markers.
                    .show_line_numbers(!is_document_path(&row.summary))
                    .show_copy_button(true)
                    .max_height(px(320.0)),
            )
            .into_any_element()
    } else if let Some(groups) = search_groups {
        render_search_groups(groups, cx)
    } else {
        render_list_grid(list_entries, cx)
    };

    let images = render_images(view, cx);

    let any_truncated =
        capped.truncated || row.output_truncated || row.patches.iter().any(|p| p.truncated);

    let cap_bar = any_truncated.then(|| {
        let msg = if capped.truncated {
            let shown = capped.shown_lines;
            let total = capped.total_lines;
            let max_kb = MAX_EXPANDED_BYTES / 1024;
            t!(
                "transcript-tool-output-capped",
                shown = shown,
                total = total,
                max_lines = MAX_EXPANDED_LINES,
                max_kb = max_kb
            )
        } else {
            t!("transcript-tool-output-truncated-daemon")
        };
        let call_id = row.id.clone();
        let on_show_all = view.on_show_all.clone();
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s12)
            .py(theme.spacing.s6)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.surface_2)
            .child(
                div()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_dim)
                    .child(msg),
            )
            .child(
                Button::new(
                    (view.id.clone(), "show-all"),
                    t!("transcript-tool-output-show-all"),
                )
                .small()
                .on_click(move |_ev, window, cx| {
                    if let Some(handler) = &on_show_all {
                        handler(&call_id, window, cx);
                    }
                }),
            )
    });

    let footer = render_footer_bar(view, has_structured, is_raw, state, cx);

    div()
        .w_full()
        .min_w_0()
        .mt(theme.spacing.s2)
        .mb(theme.spacing.s8)
        .pl(if view.nested { px(44.0) } else { px(28.0) })
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .rounded(theme.components.tool_card.radius)
                .border(theme.components.tool_card.border_width)
                .border_color(theme.components.tool_card.border_color)
                .bg(theme.components.tool_card.bg)
                .overflow_hidden()
                .child(main_content)
                .children(images)
                .children(cap_bar)
                .children(footer),
        )
        .into_any_element()
}

/// Body of a live edit still waiting for its diff, framed like the expanded body.
pub(super) fn render_diff_skeleton(view: &ToolRow, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .w_full()
        .min_w_0()
        .mt(theme.spacing.s2)
        .mb(theme.spacing.s8)
        .pl(if view.nested { px(44.0) } else { px(28.0) })
        .child(
            div()
                .w_full()
                .min_w_0()
                .p(theme.spacing.s12)
                .rounded(theme.components.tool_card.radius)
                .border(theme.components.tool_card.border_width)
                .border_color(theme.components.tool_card.border_color)
                .bg(theme.components.tool_card.bg)
                .child(skeleton(
                    (view.id.clone(), "skeleton"),
                    3,
                    theme.line_strong,
                )),
        )
        .into_any_element()
}

fn render_raw_view(
    view: &ToolRow,
    command_str: Option<&str>,
    capped_output: &str,
    copied_cmd_hash: Option<u64>,
    state: Entity<ToolRowState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let cmd_bar = command_str.map(|cmd| {
        let cmd_owned = cmd.to_owned();
        let cmd_hash = hash_str(&cmd_owned);
        let is_copied = copied_cmd_hash == Some(cmd_hash);
        let fg = if is_copied { theme.green } else { theme.fg_dim };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s12)
            .py(theme.spacing.s6)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.bg_side)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .min_w_0()
                    .flex_1()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .child(div().flex_shrink_0().text_color(theme.fg_dim).child("$ "))
                    // The whole command, highlighted and wrapped; a pasted script is
                    // cropped at a bounded height rather than pushing the output away.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_h(px(168.0))
                            .overflow_hidden()
                            .text_color(theme.fg)
                            .child(render_bash_text(bash_text(&cmd_owned, false), &theme)),
                    ),
            )
            .child(
                div().flex_shrink_0().child(
                    IconButton::new(
                        (view.id.clone(), "copy-cmd"),
                        if is_copied {
                            check_icon(fg, px(13.0)).into_any_element()
                        } else {
                            copy_icon(fg, px(13.0)).into_any_element()
                        },
                    )
                    .small()
                    .on_click(move |_ev, _win, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(cmd_owned.clone()));
                        state.update(cx, |st, cx| {
                            st.copied_cmd_hash = Some(cmd_hash);
                            cx.notify();
                        });
                    }),
                ),
            )
    });

    let display_text = if capped_output.is_empty() {
        if view.row.status == ToolRowStatus::Running {
            t!("transcript-tool-running")
        } else {
            " ".to_owned()
        }
    } else {
        capped_output.to_owned()
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .children(cmd_bar)
        .child(
            div().w_full().min_w_0().p(theme.spacing.s8).child(
                CodeBlock::new((view.id.clone(), "raw-output"), display_text)
                    .title(t!("transcript-tool-output-title"))
                    .show_copy_button(true)
                    .wrap_lines(true)
                    .max_height(px(320.0)),
            ),
        )
        .into_any_element()
}

fn render_footer_bar(
    view: &ToolRow,
    has_structured: bool,
    is_raw: bool,
    state: Entity<ToolRowState>,
    cx: &App,
) -> Option<AnyElement> {
    let row = &view.row;
    let open_file = open_file_button(view);
    if row.exit_code.is_none() && row.cwd.is_none() && !has_structured && open_file.is_none() {
        return None;
    }

    let theme = cx.theme().clone();
    let controlled_raw = view.raw.is_some();
    let on_raw_toggle = view.on_raw_toggle.clone();

    Some(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .w_full()
            .min_w_0()
            .gap(theme.spacing.s8)
            .min_h(px(30.0))
            .px(theme.spacing.s12)
            .py(theme.spacing.s4)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.bg_side)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .gap(theme.spacing.s8)
                    .min_w_0()
                    .when_some(row.exit_code, |this, code| {
                        let color = if code == 0 { theme.fg_dim } else { theme.red };
                        this.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s4)
                                .text_size(theme.font_sizes.fs_11)
                                .child(
                                    div()
                                        .text_color(theme.fg_faint)
                                        .child(t!("transcript-tool-exit-label")),
                                )
                                .child(
                                    div()
                                        .font_family(theme.fonts.mono.clone())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color)
                                        .child(code.to_string()),
                                ),
                        )
                    })
                    .when_some(row.cwd.clone(), |this, cwd| {
                        let cwd_short = short_cwd(&cwd);
                        this.child(
                            div()
                                .min_w_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .truncate()
                                .child(t!("transcript-tool-cwd", path = &cwd_short)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.spacing.s4)
                    .children(open_file)
                    .when(has_structured, |this| {
                        this.child(
                            Button::new(
                                (view.id.clone(), "raw-toggle"),
                                if is_raw {
                                    t!("transcript-tool-view-structured")
                                } else {
                                    t!("transcript-tool-view-raw")
                                },
                            )
                            .small()
                            .ghost()
                            .active(is_raw)
                            .on_click(move |_ev, window, cx| {
                                let next = !is_raw;
                                if !controlled_raw {
                                    state.update(cx, |st, cx| {
                                        st.raw = next;
                                        cx.notify();
                                    });
                                }
                                if let Some(handler) = &on_raw_toggle {
                                    handler(next, window, cx);
                                }
                            }),
                        )
                    }),
            )
            .into_any_element(),
    )
}

fn hash_str(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}
