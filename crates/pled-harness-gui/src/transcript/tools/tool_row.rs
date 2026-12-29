//! Collapsible `ToolRow` element with 28 px header, structured command views, raw toggle,
//! copy bar, and bounded expanded output with `Show all` callback.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, Entity, IntoElement, RenderOnce, ScrollHandle, Window, div, px,
};
use pled_harness_i18n::t;

use crate::icons::{ban_icon, check_icon, chevron_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::activity::{spinner, spinner_if};
use crate::widgets::{Chip, ChipTone, path_label};

use super::bash_view::{bash_text, render_bash_text};
use super::model::{
    ToolCallRow, ToolKind, ToolRowStatus, format_duration_ms, is_media_tool, short_cwd,
};
use super::tool_row_background::background_chip;
use super::tool_row_body::{render_diff_skeleton, render_expanded_body};
use super::tool_row_extras::ToolExtras;
use super::tool_row_kinds::tool_kind_icon;
use super::tool_row_preview::render_stream_preview;

pub(super) type BoolHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(super) type IdHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub(super) struct ToolRowState {
    pub(super) open: bool,
    pub(super) raw: bool,
    pub(super) copied_cmd_hash: Option<u64>,
    pub(super) bg_output_scroll: ScrollHandle,
}

/// Collapsible transcript row for a single tool invocation.
#[derive(IntoElement)]
pub struct ToolRow {
    pub(super) id: ElementId,
    pub(super) row: ToolCallRow,
    pub(super) open: Option<bool>,
    pub(super) default_open: bool,
    pub(super) raw: Option<bool>,
    pub(super) default_raw: bool,
    pub(super) nested: bool,
    pub(super) live: bool,
    pub(super) on_toggle: Option<BoolHandler>,
    pub(super) on_raw_toggle: Option<BoolHandler>,
    pub(super) on_show_all: Option<IdHandler>,
    pub(super) on_open_task: Option<IdHandler>,
    pub(super) extras: Option<ToolExtras>,
}

impl ToolRow {
    /// Creates a collapsible tool row backed by `row`.
    pub fn new(id: impl Into<ElementId>, row: ToolCallRow) -> Self {
        Self {
            id: id.into(),
            row,
            open: None,
            default_open: false,
            raw: None,
            default_raw: false,
            nested: false,
            live: false,
            on_toggle: None,
            on_raw_toggle: None,
            on_show_all: None,
            on_open_task: None,
            extras: None,
        }
    }

    /// Controls expanded state externally.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Sets initial expanded state when uncontrolled (defaults to `false`).
    pub fn default_open(mut self, default_open: bool) -> Self {
        self.default_open = default_open;
        self
    }

    /// Controls raw output toggle externally.
    pub fn raw(mut self, raw: bool) -> Self {
        self.raw = Some(raw);
        self
    }

    /// Sets initial raw output state when uncontrolled (defaults to `false`).
    pub fn default_raw(mut self, default_raw: bool) -> Self {
        self.default_raw = default_raw;
        self
    }

    /// Applies nested indentation inside a [`super::GroupRow`].
    pub fn nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// Whether the turn or agent owning this row is still running: a `Running` row
    /// animates only then (defaults to `false`, i.e. drawn still).
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    /// Called when the user clicks the 28 px header to expand or collapse.
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    /// Called when the user toggles the Raw / Structured view button.
    pub fn on_raw_toggle(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_raw_toggle = Some(Rc::new(handler));
        self
    }

    /// Called with the tool call id when the user clicks `"Show full output"`.
    pub fn on_show_all(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_show_all = Some(Rc::new(handler));
        self
    }

    /// Called with the background task id when the user clicks `"Open log"`.
    pub fn on_open_task(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_task = Some(Rc::new(handler));
        self
    }

    /// Thumbnails of the call's images and `Open` for its source file (PDF and Office reads).
    pub fn extras(mut self, extras: ToolExtras) -> Self {
        self.extras = Some(extras);
        self
    }
}

impl RenderOnce for ToolRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let default_open = self.default_open;
        let default_raw = self.default_raw;
        let state =
            window.use_keyed_state((self.id.clone(), "tool-row"), cx, |_, _| ToolRowState {
                open: default_open,
                raw: default_raw,
                copied_cmd_hash: None,
                bg_output_scroll: ScrollHandle::new(),
            });

        let (state_open, state_raw, copied_cmd_hash) = {
            let st = state.read(cx);
            (st.open, st.raw, st.copied_cmd_hash)
        };
        let is_open = self.open.unwrap_or(state_open);
        let is_raw = self.raw.unwrap_or(state_raw);

        let header = render_header(&self, is_open, state.clone(), cx);
        let media_preview = (is_media_tool(&self.row.name)
            && matches!(self.row.status, ToolRowStatus::Running | ToolRowStatus::Ok))
        .then(|| {
            crate::transcript::media_card::render_media_card(
                &self.id,
                &self.row,
                self.live,
                self.nested,
                self.extras.as_ref(),
                cx,
            )
        })
        .flatten();
        // Zed's edit card: a live edit with no diff yet shows what has streamed so far
        // inside the card, or the loading skeleton before the first line arrives.
        let body = if media_preview.is_some() && !is_open {
            media_preview
        } else if self.row.awaits_diff(self.live) {
            Some(if self.row.output.is_empty() {
                render_diff_skeleton(&self, cx)
            } else {
                render_stream_preview(&self, window, cx)
            })
        } else {
            is_open.then(|| render_expanded_body(&self, is_raw, copied_cmd_hash, state, window, cx))
        };

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(header)
            .children(body)
    }
}

fn render_header(
    view: &ToolRow,
    is_open: bool,
    state: Entity<ToolRowState>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let row = &view.row;
    let focus_shadow = theme.focus_ring_shadow();
    let icon_color = if row.status == ToolRowStatus::Failed {
        theme.red
    } else {
        theme.fg_dim
    };
    let title_color = if row.status == ToolRowStatus::Running {
        theme.fg_strong
    } else {
        theme.fg
    };

    let controlled_open = view.open.is_some();
    let on_toggle = view.on_toggle.clone();

    let summary_el = render_header_summary(row, cx);
    let right_el = render_header_right(view, cx);

    div()
        .id((view.id.clone(), "header"))
        .focusable()
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(theme.components.tool_card.header_height)
        .overflow_hidden()
        .pl(if view.nested {
            theme.spacing.s20
        } else {
            theme.spacing.s4
        })
        .pr(theme.spacing.s8)
        .gap(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .when(is_open, |this| this.bg(theme.hover))
        .hover(|s| s.bg(theme.hover))
        .focus_visible(|s| s.shadow(vec![focus_shadow]))
        .on_click(move |_ev, window, cx| {
            let next = !is_open;
            if !controlled_open {
                state.update(cx, |st, cx| {
                    st.open = next;
                    cx.notify();
                });
            }
            if let Some(handler) = &on_toggle {
                handler(next, window, cx);
            }
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .gap(theme.spacing.s8)
                .child(chevron_icon(is_open, theme.fg_faint, px(12.0)))
                .child(tool_kind_icon(
                    row.kind,
                    row.is_new_file,
                    icon_color,
                    px(15.0),
                ))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(title_color)
                        .whitespace_nowrap()
                        .child(row.title.clone()),
                )
                .children(summary_el)
                .when_some(
                    row.meta
                        .as_deref()
                        .map(header_line)
                        .filter(|s| !s.is_empty()),
                    |this, meta| {
                        this.child(
                            div()
                                .min_w_0()
                                .flex_shrink_1()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_dim)
                                .truncate()
                                .child(meta),
                        )
                    },
                )
                .when_some(
                    row.note
                        .as_deref()
                        .map(header_line)
                        .filter(|s| !s.is_empty()),
                    |this, note| {
                        this.child(
                            div()
                                .min_w_0()
                                .flex_shrink_1()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_faint)
                                .truncate()
                                .child(format!("· {note}")),
                        )
                    },
                ),
        )
        .child(right_el)
        .into_any_element()
}

fn render_header_summary(row: &ToolCallRow, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let source = if row.kind == ToolKind::Bash {
        row.command
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(row.summary.as_str())
    } else {
        row.summary.as_str()
    };
    // The header is one fixed-height line: a newline in the text would draw a second
    // line outside it (a multi-line command, a payload streamed ahead of its path).
    let line = header_line(source);
    if line.is_empty() {
        return None;
    }
    let text = line.as_str();

    let el = match row.kind {
        ToolKind::Bash => div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .flex_shrink_1()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_12)
            .truncate()
            .child(div().flex_shrink_0().text_color(theme.fg_dim).child("$ "))
            .child(
                div()
                    .min_w_0()
                    .text_color(theme.fg)
                    .truncate()
                    .child(render_bash_text(bash_text(source, true), theme)),
            )
            .into_any_element(),
        // The file name stays whole; the folders in front of it give way.
        ToolKind::Read | ToolKind::Edit => path_label(text, theme.fg_dim, theme.fg_strong)
            .flex_shrink_1()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_12)
            .into_any_element(),
        ToolKind::Search | ToolKind::List | ToolKind::Mcp => div()
            .min_w_0()
            .flex_shrink_1()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_strong)
            .truncate()
            .child(text.to_owned())
            .into_any_element(),
        ToolKind::Web | ToolKind::Agent | ToolKind::Other => div()
            .min_w_0()
            .flex_shrink_1()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_strong)
            .truncate()
            .child(text.to_owned())
            .into_any_element(),
    };
    Some(el)
}

fn render_header_right(view: &ToolRow, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let row = &view.row;
    let mut items: Vec<AnyElement> = Vec::new();

    if let Some(cwd) = &row.cwd {
        items.push(
            div()
                .max_w(px(180.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_start()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(short_cwd(cwd))
                .into_any_element(),
        );
    }

    if let Some((add, del)) = row.diff_stats
        && row.status != ToolRowStatus::Running
    {
        items.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .child(div().text_color(theme.green).child(format!("+{add}")))
                .when(del > 0, |this| {
                    this.child(div().text_color(theme.red).child(format!("−{del}")))
                })
                .into_any_element(),
        );
    }

    if let Some(ms) = row.duration_ms
        && row.status != ToolRowStatus::Running
    {
        items.push(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(format_duration_ms(ms))
                .into_any_element(),
        );
    }

    items.push(render_status_indicator(view, cx));

    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(theme.spacing.s8)
        .children(items)
        .into_any_element()
}

fn render_status_indicator(view: &ToolRow, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let row = &view.row;
    match row.status {
        ToolRowStatus::Running => {
            let animated = row.animates(view.live);
            let color = if animated {
                theme.accent
            } else {
                theme.fg_faint
            };
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.0))
                .child(spinner_if(
                    (view.id.clone(), "spinner"),
                    animated,
                    color,
                    px(13.0),
                ))
                .into_any_element()
        }
        ToolRowStatus::Ok => check_icon(theme.green, px(14.0)).into_any_element(),
        ToolRowStatus::Failed => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .when_some(row.exit_code, |this, code| {
                this.child(
                    Chip::new(t!("transcript-task-exit", code = code))
                        .tone(ChipTone::Red)
                        .mono(true),
                )
            })
            // Killed by its own timeout: no exit code, a muted chip instead.
            .when(row.timed_out, |this| {
                this.child(
                    Chip::new(t!("transcript-task-timed-out"))
                        .tone(ChipTone::Neutral)
                        .mono(true),
                )
            })
            .child(x_icon(theme.red, px(14.0)))
            .into_any_element(),
        ToolRowStatus::Backgrounded => match &row.background_task {
            Some(task) => {
                let (tone, label) = background_chip(task);
                let chip = Chip::new(label).tone(tone).mono(true);
                // Still running: the spinner unmounts the moment the outcome lands, so
                // nothing animates once the task is over.
                if task.live && task.outcome.is_none() {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .child(spinner(
                            (view.id.clone(), "bg-spinner"),
                            theme.accent,
                            px(12.0),
                        ))
                        .child(chip)
                        .into_any_element()
                } else {
                    chip.into_any_element()
                }
            }
            None => Chip::new(t!("transcript-tool-chip-background"))
                .tone(ChipTone::Cyan)
                .into_any_element(),
        },
        ToolRowStatus::Denied => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(Chip::new(t!("transcript-tool-chip-denied")).tone(ChipTone::Neutral))
            .child(ban_icon(theme.fg_dim, px(13.0)))
            .into_any_element(),
    }
}

/// The header form of `text`: its first non-blank line, marked with `…` when more follow.
pub(super) fn header_line(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.to_owned()
    }
}

pub(super) fn short_task_id(id: &str) -> String {
    match id.strip_prefix("tsk_") {
        Some(rest) if !rest.is_empty() => t!("transcript-task-id", id = rest),
        _ => t!("transcript-task-id", id = id),
    }
}
