//! Drill-down detail column for the Activity rail: shell header + Agent detail
//! (with live transcript + Stop/Steer). Task and FileDiff details live in [`super::rail_task_diff`].

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Entity, FocusHandle, FontWeight, Pixels, ScrollHandle, SharedString, div, px,
};
use pled_harness_app::state::{CellKind, FilesState, PanelState, RailState};
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{AgentId, ModelInfo, TaskId, TranscriptItem};

use crate::app::{
    FileViewMode, FileViewer, GuiRenderedDiff, GuiTranscriptRender, OutputViewer, PageNav,
};
use crate::files::links::file_name;
use crate::markdown::MarkdownView;
use crate::transcript::web_previews::PreviewState;

use crate::format::{
    format_composer_effort_label, format_composer_model_label, format_tokens_compact,
};
use crate::icons::{arrow_left_icon, stop_icon};
use crate::overlays::peek::{PeekEntry, agent_status_label, agent_works, build_peek_entries};
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::transcript::cells::single_line_label;
use crate::transcript::tools::{GroupRow, ToolRow, format_duration_ms};
use crate::widgets::code_block::{
    FindHighlight, MAX_FIND_MATCHES, active_match_probe, find_match_ranges, merge_find_highlights,
};
use crate::widgets::{Button, ButtonSize, ButtonVariant, IconButton, path_label};

use super::layout::RailDetail;
use super::rail::rail_scroll_view;
use super::rail_file::render_file_detail;
use super::rail_find::{RailFindView, render_rail_find_bar};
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
    pub on_file_reload: UiCallback,
    pub on_file_view_mode: UiArgCallback<FileViewMode>,
    pub on_file_copy_content: UiCallback,
    pub on_file_copy_path: UiCallback,
    /// Opens a live preview of `(url, optional_source_file)` in the Activity rail.
    pub on_preview: UiArg2Callback<String, Option<String>>,
    /// Follows a link (an entry of a listed folder).
    pub on_open_link: UiArgCallback<String>,
    /// Requests older transcript history for the viewed subagent (`load_older_agent_history`).
    pub on_load_older_agent: Option<UiArgCallback<AgentId>>,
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
    /// Interactive selectable view for the open text file, when loaded.
    pub file_view: Option<Entity<MarkdownView>>,
    pub file_content_copied: bool,
    pub file_path_copied: bool,
    /// The host a remote window drives (its files are there).
    pub remote_host: Option<&'a str>,
    /// The screenshot of the viewed HTML file (or fallback WebView shot), when one was asked for.
    pub file_preview: Option<PreviewState>,
    /// Live WebView state when [`RailDetail::WebPreview`] is open.
    pub webview: Option<super::rail_webview::WebViewPanelState>,
    pub steer_input: Entity<InlineInput>,
    pub focus_handle: FocusHandle,
    pub scroll_handle: ScrollHandle,
    pub width: Pixels,
    /// Optional right-rail find bar state/callbacks (`Ctrl+F` while rail is focused).
    pub find: Option<RailFindView<'a>>,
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
            .map(|t| single_line_label(&t.label))
            .unwrap_or_else(|| id.as_str().to_owned()),
        RailDetail::FileDiff(path) => path.clone(),
        RailDetail::ToolOutput(_) => t!("shell-rail-detail-output"),
        RailDetail::File(path) => {
            file_name(model.file.map_or(path.as_str(), FileViewer::path)).to_owned()
        }
        RailDetail::WebPreview { url, source_file } => source_file
            .as_deref()
            .map(file_name)
            .unwrap_or(url.as_str())
            .to_owned(),
    };
    let on_back = actions.on_back.clone();

    let find_bar = model
        .find
        .as_ref()
        .filter(|view| view.state.is_open())
        .map(|view| render_rail_find_bar(view, cx));
    let body = match model.detail {
        RailDetail::Agent(id) => render_agent_detail(id, &model, &actions, cx),
        RailDetail::Task(id) => render_task_detail(id, &model, &actions, cx),
        RailDetail::FileDiff(path) => render_file_diff_detail(path, &model, cx),
        RailDetail::ToolOutput(_) => render_output_detail(&model, &actions, cx),
        RailDetail::File(_) => render_file_detail(&model, &actions, cx),
        RailDetail::WebPreview { url, source_file } => super::rail_webview::render_webview_detail(
            url,
            source_file.as_deref(),
            &model,
            &actions,
            cx,
        ),
    };

    div()
        .id("shell-rail-detail")
        .track_focus(&model.focus_handle)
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
                .overflow_hidden()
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
                    match model.detail {
                        // A touched file's path: the name whole, the folders cut.
                        RailDetail::FileDiff(path) => {
                            path_label(path, theme.fg_dim, theme.fg_strong)
                        }
                        RailDetail::Agent(_)
                        | RailDetail::Task(_)
                        | RailDetail::ToolOutput(_)
                        | RailDetail::File(_)
                        | RailDetail::WebPreview { .. } => div()
                            .truncate()
                            .text_color(theme.fg_strong)
                            .child(single_line_label(&title)),
                    }
                    .flex_1()
                    .min_w_0()
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .children(find_bar)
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

    let agent_tr = model.panel.owned_agent_transcript(agent_id);
    let has_more_history = agent_tr.is_some_and(|tr| tr.has_more_history);
    let loading_history = agent_tr.is_some_and(|tr| tr.loading_history);
    let items: Vec<TranscriptItem> = agent_tr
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
    let on_load_older = actions.on_load_older_agent.clone();
    let load_older_id = agent_id.clone();
    let steer_input = model.steer_input.clone();
    let find_hl = model.find.as_ref().and_then(|f| f.state.to_highlight());
    let mut match_cursor = 0usize;

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(rail_scroll_view(
            "rail-agent-detail-scroll",
            "rail-agent-detail-vbar",
            &model.scroll_handle,
            div()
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
                                format_composer_model_label(Some(&agent.model), model.models),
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
                .when(has_more_history, |this| {
                    let cb = on_load_older.clone();
                    let target_agent = load_older_id.clone();
                    this.child(
                        div().flex().flex_row().justify_center().child(
                            Button::new(
                                "rail-agent-load-older-btn",
                                if loading_history {
                                    t!("shell-rail-agent-loading-older")
                                } else {
                                    t!("shell-rail-agent-load-older")
                                },
                            )
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .disabled(loading_history || cb.is_none())
                            .on_click(move |_, window, cx| {
                                if let Some(handler) = &cb {
                                    handler(target_agent.clone(), window, cx);
                                }
                            }),
                        ),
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
                .children(peek_entries.into_iter().enumerate().map(|(i, entry)| {
                    render_peek_entry(
                        agent_id,
                        i,
                        entry,
                        rows_live,
                        find_hl.as_ref(),
                        &mut match_cursor,
                        cx,
                    )
                })),
        ))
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

fn render_peek_entry(
    agent_id: &AgentId,
    index: usize,
    entry: PeekEntry,
    live: bool,
    find: Option<&FindHighlight>,
    match_cursor: &mut usize,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    match entry {
        PeekEntry::Tool(row) => {
            let id = format!("rail-detail-tool-{agent_id}-{}-{index}", row.id);
            ToolRow::new(gpui::ElementId::Name(id.into()), *row)
                .live(live)
                .into_any_element()
        }
        PeekEntry::ToolGroup(group) => {
            let id = format!("rail-detail-group-{agent_id}-{}-{index}", group.id);
            GroupRow::new(gpui::ElementId::Name(id.into()), group)
                .live(live)
                .into_any_element()
        }
        PeekEntry::Message { text, .. } => {
            let (content, probe): (AnyElement, Option<AnyElement>) = if let Some(hl) = find {
                let (matches, _) = find_match_ranges(&text, hl.query.as_ref(), MAX_FIND_MATCHES);
                if matches.is_empty() {
                    (div().child(text).into_any_element(), None)
                } else {
                    let active_local = hl.active_ordinal.and_then(|ord| {
                        (ord >= *match_cursor && ord < *match_cursor + matches.len())
                            .then(|| ord - *match_cursor)
                    });
                    let probe = active_local
                        .and_then(|_| hl.active_bounds.clone())
                        .map(active_match_probe);
                    *match_cursor += matches.len();
                    let highlights =
                        merge_find_highlights(Vec::new(), &matches, active_local, theme);
                    (
                        gpui::StyledText::new(text)
                            .with_highlights(highlights)
                            .into_any_element(),
                        probe,
                    )
                }
            } else {
                (div().child(text).into_any_element(), None)
            };
            div()
                .relative()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .p(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.surface)
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(content)
                .children(probe)
                .into_any_element()
        }
        PeekEntry::Permission { title, detail, .. } => div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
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
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_strong)
                .child(SharedString::from(value)),
        )
        .into_any_element()
}
