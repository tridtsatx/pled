//! Drill-down detail column for the Activity rail: shell header + Agent detail
//! (with live transcript + Stop/Steer). Task and FileDiff details live in [`super::rail_task_diff`].

use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, FontWeight, Pixels, ScrollHandle, SharedString, div, px};
use pled_harness_app::state::{CellKind, FilesState, PanelState, RailState};
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{AgentId, ModelInfo, TaskId, TranscriptItem};

use crate::app::{FileViewer, GuiRenderedDiff, GuiTranscriptRender, OutputViewer, PageNav};
use crate::files::links::file_name;
use crate::transcript::web_previews::PreviewState;

use crate::format::{
    format_composer_effort_label, format_composer_model_label, format_tokens_compact,
};
use crate::icons::{arrow_left_icon, stop_icon};
use crate::overlays::peek::{PeekEntry, agent_status_label, agent_works, build_peek_entries};
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::transcript::tools::{GroupRow, ToolRow, format_duration_ms};
use crate::widgets::{Button, ButtonSize, ButtonVariant, IconButton, Scrollbar};

use super::layout::RailDetail;
use super::rail_file::render_file_detail;
use super::rail_output::render_output_detail;
use super::rail_task_diff::{render_file_diff_detail, render_task_detail};
use super::{UiArg2Callback, UiArgCallback, UiCallback};

/// Output filter for background task detail logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskLogFilter {
    #[default]
    All,
    Problems,
}

/// Callbacks wired from [`super::Shell`] into the rail detail column.
pub struct RailDetailActions {
    pub on_back: UiCallback,
    pub on_stop_agent: UiArgCallback<AgentId>,
    pub on_steer_agent: UiArg2Callback<AgentId, String>,
    pub on_kill_task: UiArgCallback<TaskId>,
    pub on_ack_task: UiArgCallback<TaskId>,
    pub on_set_task_filter: UiArgCallback<TaskLogFilter>,
    pub on_output_nav: UiArgCallback<PageNav>,
    pub on_file_nav: UiArgCallback<PageNav>,
    /// Takes a screenshot of a page (an HTML file's `file://` URL).
    pub on_preview: UiArgCallback<String>,
    /// Follows a link (an entry of a listed folder).
    pub on_open_link: UiArgCallback<String>,
}

/// Snapshot rendered inside the rail detail column.
pub struct RailDetailModel<'a> {
    pub detail: &'a RailDetail,
    pub rail: &'a RailState,
    pub files: &'a FilesState,
    pub panel: &'a PanelState<GuiTranscriptRender, GuiRenderedDiff>,
    pub models: &'a [ModelInfo],
    pub turn_active: bool,
    pub task_filter: TaskLogFilter,
    /// The open full-output viewer, drawn by [`RailDetail::ToolOutput`].
    pub output: Option<&'a OutputViewer>,
    /// The open file viewer, drawn by [`RailDetail::File`].
    pub file: Option<&'a FileViewer>,
    /// The host a remote window drives (its files are there).
    pub remote_host: Option<&'a str>,
    /// The screenshot of the viewed HTML file, when one was asked for.
    pub file_preview: Option<PreviewState>,
    pub steer_input: Entity<InlineInput>,
    pub scroll_handle: ScrollHandle,
    pub width: Pixels,
}

/// Renders the rail detail column (rail width, docked or split alongside the overview).
pub fn render_rail_detail(
    model: RailDetailModel<'_>,
    actions: RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let title = match model.detail {
        RailDetail::Agent(id) => model
            .rail
            .agents
            .iter()
            .find(|a| &a.id == id)
            .map(super::sidekick_card::card_title)
            .unwrap_or_else(|| id.as_str().to_owned()),
        RailDetail::Task(id) => model
            .rail
            .tasks
            .iter()
            .find(|t| &t.id == id)
            .map(|t| t.label.clone())
            .unwrap_or_else(|| id.as_str().to_owned()),
        RailDetail::FileDiff(path) => path.clone(),
        RailDetail::ToolOutput(_) => t!("shell-rail-detail-output"),
        RailDetail::File(path) => {
            file_name(model.file.map_or(path.as_str(), FileViewer::path)).to_owned()
        }
    };
    let on_back = actions.on_back.clone();

    let body = match model.detail {
        RailDetail::Agent(id) => render_agent_detail(id, &model, &actions, cx),
        RailDetail::Task(id) => render_task_detail(id, &model, &actions, cx),
        RailDetail::FileDiff(path) => render_file_diff_detail(path, &model, cx),
        RailDetail::ToolOutput(_) => render_output_detail(&model, &actions, cx),
        RailDetail::File(_) => render_file_detail(&model, &actions, cx),
    };

    div()
        .id("shell-rail-detail")
        .w(model.width)
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .border_l(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.bg_side)
        .flex()
        .flex_col()
        .font_family(theme.fonts.ui.clone())
        .child(
            div()
                .h(theme.layout.topbar_h)
                .px(theme.spacing.s8)
                .border_b(theme.borders.thin)
                .border_color(theme.line)
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .child(
                    IconButton::new("rail-detail-back", arrow_left_icon(theme.fg_dim, px(13.0)))
                        .small()
                        .on_click(move |_, window, cx| on_back(window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(title),
                ),
        )
        .child(body)
        .into_any_element()
}

fn render_agent_detail(
    agent_id: &AgentId,
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let info = model.rail.agents.iter().find(|a| &a.id == agent_id);
    let live = info.is_some_and(|a| a.status.is_live() && !a.id.is_main());
    // Running rows spin only while the agent works (see `agent_works`).
    let rows_live = info.is_some_and(|a| agent_works(a, model.turn_active));
    let now = now_ms();

    let items: Vec<TranscriptItem> = model
        .panel
        .owned_agent_transcript(agent_id)
        .map(|tr| {
            tr.cells
                .iter()
                .filter_map(|cell| match &cell.kind {
                    CellKind::Item(kind) => Some(TranscriptItem {
                        seq: cell.id,
                        agent: agent_id.clone(),
                        ts_ms: cell.ts_ms,
                        kind: kind.clone(),
                    }),
                    CellKind::Gap | CellKind::BackgroundResult(_) | CellKind::WarnBlock(_) => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let (peek_entries, omitted) = build_peek_entries(&items, 48);

    let stop_id = agent_id.clone();
    let on_stop = actions.on_stop_agent.clone();
    let steer_id = agent_id.clone();
    let on_steer = actions.on_steer_agent.clone();
    let steer_input = model.steer_input.clone();

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("rail-agent-detail-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&model.scroll_handle)
                        .p(theme.spacing.s12)
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.s8)
                        .when_some(info, |this, agent| {
                            this.child(
                                div()
                                    .p(theme.spacing.s8)
                                    .rounded(theme.radii.md)
                                    .border(theme.borders.thin)
                                    .border_color(theme.line)
                                    .bg(theme.surface)
                                    .flex()
                                    .flex_col()
                                    .gap(theme.spacing.s4)
                                    .child(detail_kv(
                                        t!("shell-rail-kv-status"),
                                        agent_status_label(agent.status).to_owned(),
                                        cx,
                                    ))
                                    .child(detail_kv(
                                        t!("shell-rail-kv-model"),
                                        format_composer_model_label(
                                            Some(&agent.model),
                                            model.models,
                                        ),
                                        cx,
                                    ))
                                    .child(detail_kv(
                                        t!("shell-rail-kv-effort"),
                                        format_composer_effort_label(agent.effort).to_owned(),
                                        cx,
                                    ))
                                    .child(detail_kv(
                                        t!("shell-rail-kv-tokens"),
                                        t!(
                                            "shell-rail-tokens-in-out",
                                            input = format_tokens_compact(agent.tokens_in),
                                            output = format_tokens_compact(agent.tokens_out),
                                        ),
                                        cx,
                                    ))
                                    .child(detail_kv(
                                        t!("shell-rail-kv-duration"),
                                        format_duration_ms(agent.duration_ms(now)),
                                        cx,
                                    )),
                            )
                        })
                        .when(omitted > 0, |this| {
                            this.child(
                                div()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(t!("shell-rail-earlier-items", count = omitted)),
                            )
                        })
                        .when(peek_entries.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_size(theme.font_sizes.fs_12)
                                    .text_color(theme.fg_faint)
                                    .child(t!("shell-rail-no-transcript-items")),
                            )
                        })
                        .children(
                            peek_entries
                                .into_iter()
                                .enumerate()
                                .map(|(i, entry)| render_peek_entry(i, entry, rows_live, cx)),
                        ),
                )
                .child(Scrollbar::vertical(
                    "rail-agent-detail-vbar",
                    model.scroll_handle.clone(),
                )),
        )
        .when(live, |this| {
            let steer_entity = steer_input.clone();
            this.child(
                div()
                    .p(theme.spacing.s8)
                    .border_t(theme.borders.thin)
                    .border_color(theme.line)
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s6)
                    .child(steer_input)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(theme.spacing.s6)
                            .child(
                                Button::new("rail-agent-stop-btn", t!("shell-rail-agent-stop"))
                                    .variant(ButtonVariant::Danger)
                                    .size(ButtonSize::Sm)
                                    .leading_icon(stop_icon(theme.red, px(12.0)))
                                    .on_click(move |_, window, cx| {
                                        on_stop(stop_id.clone(), window, cx);
                                    }),
                            )
                            .child(
                                Button::new("rail-agent-steer-btn", t!("shell-rail-agent-steer"))
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(move |_, window, cx| {
                                        let text = steer_entity.read(cx).text().to_owned();
                                        if !text.trim().is_empty() {
                                            steer_entity
                                                .update(cx, |inp, cx| inp.clear(window, cx));
                                            on_steer(steer_id.clone(), text, window, cx);
                                        }
                                    }),
                            ),
                    ),
            )
        })
        .into_any_element()
}

fn render_peek_entry(index: usize, entry: PeekEntry, live: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    match entry {
        PeekEntry::Tool(row) => ToolRow::new(("rail-detail-tool", index), *row)
            .live(live)
            .into_any_element(),
        PeekEntry::ToolGroup(group) => GroupRow::new(("rail-detail-group", index), group)
            .live(live)
            .into_any_element(),
        PeekEntry::Message { text, .. } => div()
            .p(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.surface)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg)
            .child(text)
            .into_any_element(),
        PeekEntry::Permission { title, detail, .. } => div()
            .p(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.yellow.opacity(0.45))
            .bg(theme.yellow_soft)
            .flex()
            .flex_col()
            .gap(theme.spacing.s2)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.yellow)
                    .child(title),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(detail),
                )
            })
            .into_any_element(),
    }
}

pub(super) fn detail_kv(label: impl Into<SharedString>, value: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(label.into()),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_strong)
                .child(SharedString::from(value)),
        )
        .into_any_element()
}
