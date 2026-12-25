//! Row-level item rendering for [`TranscriptView`] inside `gpui::list`.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use pled_harness_types::time::now_ms;
use pled_harness_types::{CallId, TaskId};

use crate::markdown::{MarkdownView, MarkdownViewEvent};
use crate::theme::ActiveTheme as _;
use crate::widgets::format_error_text;

use super::cells::{
    can_branch_assistant, can_branch_user, render_background_result_cell, render_branch_button,
    render_notice_cell, render_user_cell, render_warn_block_cell,
};
use super::cells_extra::{
    WorkingRow, render_agent_message_cell, render_answered_question_cell, render_history_banner,
    render_turn_end_cell, render_working_cell,
};
use super::diff::{ToolToggleTarget, last_toggleable_tool_target};
use super::model::{TimelineEntryKind, TimelineKey};
use super::thinking::{ThinkingCell, instant_of, render_thinking_cell};
use super::tools::{GroupRow, ToolRow, ToolRowStatus};
use super::view::{CachedMarkdown, TranscriptView, TranscriptViewEvent};

/// Returns `true` when the answer's caret turned on or off, which changes the row's height.
pub(super) fn sync_assistant_view(
    map: &mut HashMap<u64, CachedMarkdown>,
    cell_id: u64,
    version: u64,
    text: &str,
    streaming: bool,
    cx: &mut Context<TranscriptView>,
) -> bool {
    if let Some(cached) = map.get_mut(&cell_id) {
        let changed = cached.version != version;
        cached.version = version;
        // Streaming also ends with the turn, without a new version: re-check every sync
        // so a cancelled answer's caret stops pulsing (`set_streaming` is a no-op if same).
        return cached.entity.update(cx, |mv, cx| {
            if changed {
                mv.set_markdown(text, cx);
            }
            mv.set_streaming(streaming, cx)
        });
    }

    let entity = cx.new(|cx| {
        let mut mv = MarkdownView::new(("transcript-md", cell_id), text, cx);
        mv.set_streaming(streaming, cx);
        mv
    });
    let sub = subscribe_markdown_events(&entity, cx);
    map.insert(cell_id, CachedMarkdown::new(version, entity, sub));
    false
}

/// How a plain (non-markdown) transcript text cell is drawn.
#[derive(Clone, Copy)]
pub(super) struct PlainStyle {
    pub color: gpui::Hsla,
    pub text_size: gpui::Pixels,
    pub line_height: gpui::Pixels,
}

pub(super) fn sync_plain_view(
    map: &mut HashMap<u64, CachedMarkdown>,
    elem_id: (&'static str, u64),
    cell_id: u64,
    version: u64,
    text: &str,
    style: PlainStyle,
    cx: &mut Context<TranscriptView>,
) {
    let PlainStyle {
        color,
        text_size,
        line_height,
    } = style;
    if let Some(cached) = map.get_mut(&cell_id) {
        let needs_update = cached.version != version;
        cached.version = version;
        cached.entity.update(cx, |mv, cx| {
            mv.set_text_color(Some(color), cx);
            if needs_update {
                mv.set_markdown(text, cx);
            }
        });
        return;
    }

    let entity = cx.new(|cx| {
        MarkdownView::plain(elem_id, text, cx)
            .with_text_color(color)
            .with_text_size(text_size)
            .with_line_height(line_height)
    });
    let sub = subscribe_markdown_events(&entity, cx);
    map.insert(cell_id, CachedMarkdown::new(version, entity, sub));
}

fn subscribe_markdown_events(
    entity: &gpui::Entity<MarkdownView>,
    cx: &mut Context<TranscriptView>,
) -> gpui::Subscription {
    cx.subscribe(entity, |this, _, ev: &MarkdownViewEvent, cx| match ev {
        MarkdownViewEvent::SelectionContextMenu(menu_ev) => {
            cx.emit(TranscriptViewEvent::SelectionContextMenu(menu_ev.clone()));
        }
        MarkdownViewEvent::LinkClicked(url) => {
            cx.emit(TranscriptViewEvent::LinkClicked(url.clone()));
        }
        MarkdownViewEvent::SelectionDrag { active } => this.on_selection_drag(*active, cx),
    })
}

impl TranscriptView {
    pub(super) fn render_entry(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(entry) = self.entries.get(ix) else {
            return div().into_any_element();
        };
        // A streaming thought carries its own spinner and "Thinking" label;
        // a second activity row under it would just repeat them.
        if matches!(entry.kind, TimelineEntryKind::Working { .. })
            && self.thinking.streaming().is_some()
        {
            return div().into_any_element();
        }
        // Built before the theme borrow: asking the preview cache needs `cx` mutably.
        let (image_row, file_row) = match &entry.kind {
            TimelineEntryKind::User {
                cell_id,
                images,
                files,
                ..
            } => {
                let image_row = if !images.is_empty() {
                    Some(self.render_user_images(*cell_id, images, cx))
                } else {
                    None
                };
                let file_row = if !files.is_empty() {
                    Some(self.render_user_files(*cell_id, files, cx))
                } else {
                    None
                };
                (image_row, file_row)
            }
            TimelineEntryKind::HistoryBanner { .. }
            | TimelineEntryKind::Assistant { .. }
            | TimelineEntryKind::Thinking { .. }
            | TimelineEntryKind::Tool { .. }
            | TimelineEntryKind::ToolGroup { .. }
            | TimelineEntryKind::Permission { .. }
            | TimelineEntryKind::PendingQuestions { .. }
            | TimelineEntryKind::AnsweredQuestion { .. }
            | TimelineEntryKind::Notice { .. }
            | TimelineEntryKind::WarnBlock { .. }
            | TimelineEntryKind::BackgroundResult { .. }
            | TimelineEntryKind::AgentMessage { .. }
            | TimelineEntryKind::TurnEnd { .. }
            | TimelineEntryKind::Working { .. } => (None, None),
        };
        let link_strip = if let TimelineEntryKind::Assistant { cell_id, .. } = &entry.kind {
            self.render_link_strip(*cell_id, cx)
        } else {
            None
        };
        let theme = cx.theme();
        let now = now_ms();
        let weak = cx.weak_entity();

        let inner: AnyElement = match &entry.kind {
            TimelineEntryKind::HistoryBanner { loading } => {
                let weak_load = weak.clone();
                render_history_banner(
                    *loading,
                    move |_, cx| {
                        if let Some(view) = weak_load.upgrade() {
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::LoadOlderHistory);
                            });
                        }
                    },
                    cx,
                )
            }
            TimelineEntryKind::User {
                cell_id,
                turn_number,
                text,
                ts_ms,
                ..
            } => {
                let body = self
                    .user_views
                    .get(cell_id)
                    .map(|cached| cached.entity.clone().into_any_element());
                let branch_controls = can_branch_user(*cell_id).then(|| {
                    let id = *cell_id;
                    let weak_here = weak.clone();
                    let weak_edit = weak.clone();
                    let original_text = text.clone();
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s4)
                        .child(render_branch_button(
                            ("transcript-user-branch", id),
                            "Branch from here",
                            move |_, cx| {
                                if let Some(view) = weak_here.upgrade() {
                                    view.update(cx, |_, cx| {
                                        cx.emit(TranscriptViewEvent::BranchFrom {
                                            item_seq: id,
                                            exclusive: false,
                                            prefill: None,
                                        });
                                    });
                                }
                            },
                            cx,
                        ))
                        .child(render_branch_button(
                            ("transcript-user-branch-edit", id),
                            "Branch before & edit",
                            move |_, cx| {
                                if let Some(view) = weak_edit.upgrade() {
                                    let prefill = Some(original_text.clone());
                                    view.update(cx, |_, cx| {
                                        cx.emit(TranscriptViewEvent::BranchFrom {
                                            item_seq: id,
                                            exclusive: true,
                                            prefill,
                                        });
                                    });
                                }
                            },
                            cx,
                        ))
                        .into_any_element()
                });
                render_user_cell(
                    *cell_id,
                    *turn_number,
                    text,
                    body,
                    *ts_ms,
                    image_row,
                    file_row,
                    branch_controls,
                    now,
                    cx,
                )
            }
            TimelineEntryKind::Assistant {
                cell_id, complete, ..
            } => {
                if let Some(cached) = self.markdown_views.get(cell_id) {
                    let branch_footer = can_branch_assistant(*cell_id, *complete).then(|| {
                        let id = *cell_id;
                        let weak_branch = weak.clone();
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .pt(theme.spacing.s2)
                            .child(render_branch_button(
                                ("transcript-assistant-branch", id),
                                "Branch from here",
                                move |_, cx| {
                                    if let Some(view) = weak_branch.upgrade() {
                                        view.update(cx, |_, cx| {
                                            cx.emit(TranscriptViewEvent::BranchFrom {
                                                item_seq: id,
                                                exclusive: false,
                                                prefill: None,
                                            });
                                        });
                                    }
                                },
                                cx,
                            ))
                    });
                    div()
                        .id(("transcript-assistant", *cell_id))
                        .w_full()
                        .py(theme.spacing.s4)
                        .child(cached.entity.clone())
                        .children(link_strip)
                        .children(branch_footer)
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            TimelineEntryKind::Thinking {
                cell_id,
                text,
                complete,
                duration_label,
                wait_label,
                ts_ms,
            } => {
                let id = *cell_id;
                let live = !*complete && self.turn_active;
                let preview = self.thinking.is_preview(id);
                if preview {
                    self.thinking_scroll.scroll_to_bottom();
                }
                let weak_toggle = weak.clone();
                render_thinking_cell(
                    ThinkingCell {
                        cell_id: id,
                        text: self.reveal.visible(id, text),
                        live,
                        started: live.then(|| instant_of(*ts_ms, now)).flatten(),
                        duration_label: duration_label.as_deref(),
                        wait_label: wait_label.as_deref(),
                        open: self.thinking.is_open(id),
                        preview_scroll: preview.then(|| self.thinking_scroll.clone()),
                    },
                    move |_, cx| {
                        if let Some(view) = weak_toggle.upgrade() {
                            view.update(cx, |this, cx| {
                                this.thinking.toggle(id);
                                this.track_reveals(cx);
                                this.remeasure_key(&TimelineKey::Thinking(id));
                                cx.notify();
                            });
                        }
                    },
                    cx,
                )
            }
            TimelineEntryKind::Tool {
                cell_id,
                call_id,
                row,
            } => {
                let id = *cell_id;
                let open = self.expanded_tools.contains(&id);
                let weak_toggle = weak.clone();
                let weak_show = weak.clone();
                let weak_task = weak.clone();
                let call_id_for_toggle = call_id.clone();
                let running = row.status == ToolRowStatus::Running;
                let task_for_toggle = row.background_task.as_ref().map(|t| TaskId::new(&t.id));

                // A streaming write shows only the revealed part of what has arrived.
                let mut shown_row = (**row).clone();
                shown_row
                    .output
                    .truncate(self.reveal.visible_len(id, &row.output));

                ToolRow::new(("transcript-tool", id), shown_row)
                    .open(open)
                    .live(self.turn_active)
                    .extras(self.tool_extras(ix, cx))
                    .on_toggle(move |next_open, _, cx| {
                        if let Some(view) = weak_toggle.upgrade() {
                            view.update(cx, |this, cx| {
                                if next_open {
                                    this.expanded_tools.insert(id);
                                    if running {
                                        this.details_after_finish.insert(id);
                                    } else if let Some(cid) = &call_id_for_toggle {
                                        cx.emit(TranscriptViewEvent::ShowToolDetails(cid.clone()));
                                    }
                                    if let Some(task) = &task_for_toggle {
                                        cx.emit(TranscriptViewEvent::ShowTaskTail(task.clone()));
                                    }
                                } else {
                                    this.expanded_tools.remove(&id);
                                    this.details_after_finish.remove(&id);
                                }
                                this.remeasure_key(&TimelineKey::Tool(id));
                                cx.notify();
                            });
                        }
                    })
                    .on_show_all(move |raw_id, _, cx| {
                        if let Some(view) = weak_show.upgrade() {
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::ShowToolOutput(CallId::new(raw_id)));
                            });
                        }
                    })
                    .on_open_task(move |raw_task, _, cx| {
                        if let Some(view) = weak_task.upgrade() {
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::OpenTask(TaskId::new(raw_task)));
                            });
                        }
                    })
                    .into_any_element()
            }
            TimelineEntryKind::ToolGroup {
                first_cell_id,
                group,
            } => {
                let id = *first_cell_id;
                let open = self.expanded_groups.contains(&id);
                let weak_toggle = weak.clone();
                let weak_show = weak.clone();

                GroupRow::new(("transcript-group", id), group.clone())
                    .open(open)
                    .live(self.turn_active)
                    .extras(self.tool_extras(ix, cx))
                    .on_toggle(move |next_open, _, cx| {
                        if let Some(view) = weak_toggle.upgrade() {
                            view.update(cx, |this, cx| {
                                if next_open {
                                    this.expanded_groups.insert(id);
                                } else {
                                    this.expanded_groups.remove(&id);
                                }
                                this.remeasure_key(&TimelineKey::ToolGroup(id));
                                cx.notify();
                            });
                        }
                    })
                    .on_show_all(move |raw_id, _, cx| {
                        if let Some(view) = weak_show.upgrade() {
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::ShowToolOutput(CallId::new(raw_id)));
                            });
                        }
                    })
                    .into_any_element()
            }
            TimelineEntryKind::Permission { request, .. } => {
                if let Some(card) = self.permission_cards.get(&request.id) {
                    div()
                        .w_full()
                        .py(theme.spacing.s4)
                        .child(card.clone())
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            TimelineEntryKind::PendingQuestions { .. } => {
                if let Some((_, card)) = &self.question_card {
                    div()
                        .w_full()
                        .py(theme.spacing.s4)
                        .child(card.clone())
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            TimelineEntryKind::AnsweredQuestion {
                cell_id,
                question,
                answer,
            } => render_answered_question_cell(*cell_id, question, answer, cx),
            TimelineEntryKind::Notice {
                cell_id,
                level,
                text,
            } => {
                let id = *cell_id;
                let formatted = format_error_text(text);
                let details_expanded = self.expanded_notices.contains(&id);
                let body = self
                    .notice_views
                    .get(cell_id)
                    .map(|cached| cached.entity.clone().into_any_element());
                let weak_toggle_details = weak.clone();
                let weak_dismiss = weak.clone();
                let weak_model = weak.clone();
                render_notice_cell(
                    id,
                    *level,
                    text,
                    body,
                    formatted.details.as_deref(),
                    details_expanded,
                    move |_, cx| {
                        if let Some(view) = weak_toggle_details.upgrade() {
                            view.update(cx, |this, cx| {
                                if !this.expanded_notices.remove(&id) {
                                    this.expanded_notices.insert(id);
                                }
                                this.remeasure_key(&TimelineKey::Notice(id));
                                cx.notify();
                            });
                        }
                    },
                    move |_, cx| {
                        if let Some(view) = weak_dismiss.upgrade() {
                            view.update(cx, |this, cx| this.dismiss_notice(id, cx));
                        }
                    },
                    move |_, cx| {
                        if let Some(view) = weak_model.upgrade() {
                            view.update(cx, |_, cx| {
                                cx.emit(TranscriptViewEvent::OpenModelPicker);
                            });
                        }
                    },
                    cx,
                )
            }
            TimelineEntryKind::WarnBlock { cell_id, text } => {
                render_warn_block_cell(*cell_id, text, cx)
            }
            TimelineEntryKind::BackgroundResult { cell_id, result } => {
                render_background_result_cell(*cell_id, result, cx)
            }
            TimelineEntryKind::AgentMessage {
                cell_id,
                subagent_name,
                direction,
                text,
                reply,
                ..
            } => render_agent_message_cell(
                *cell_id,
                subagent_name,
                *direction,
                text,
                reply.as_ref(),
                cx,
            ),
            TimelineEntryKind::TurnEnd { cell_id, stats } => {
                render_turn_end_cell(*cell_id, stats.render(), cx)
            }
            TimelineEntryKind::Working {
                label,
                started_at,
                awaiting_approval,
                tokens,
                effort,
            } => render_working_cell(
                WorkingRow {
                    label,
                    started_at: *started_at,
                    awaiting_approval: *awaiting_approval,
                    tokens: *tokens,
                    effort: effort.as_deref(),
                },
                cx,
            ),
        };

        // A find hit is tinted; the current one stronger.
        let tint = self.find_tint(ix);
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(theme.spacing.s24)
            .py(theme.spacing.s6)
            .when_some(tint, |row, current| {
                row.bg(if current {
                    theme.accent_soft
                } else {
                    theme.hover
                })
            })
            .child(div().w_full().max_w(theme.layout.read_w).child(inner))
            .into_any_element()
    }

    /// Toggles the most recent tool call row or exploration group (`Ctrl+O`).
    pub fn toggle_last_tool(&mut self, cx: &mut Context<Self>) {
        let Some(target) = last_toggleable_tool_target(&self.entries) else {
            return;
        };
        let changed_ix = match target {
            ToolToggleTarget::Tool(cell_id) => {
                if !self.expanded_tools.remove(&cell_id) {
                    self.expanded_tools.insert(cell_id);
                }
                self.entries.iter().position(|e| {
                    matches!(e.kind, TimelineEntryKind::Tool { cell_id: id, .. } if id == cell_id)
                })
            }
            ToolToggleTarget::Group(first_id) => {
                if !self.expanded_groups.remove(&first_id) {
                    self.expanded_groups.insert(first_id);
                }
                self.entries.iter().position(|e| {
                    matches!(
                        e.kind,
                        TimelineEntryKind::ToolGroup { first_cell_id, .. } if first_cell_id == first_id
                    )
                })
            }
        };
        if let Some(ix) = changed_ix {
            self.list_state.remeasure_items(ix..ix + 1);
            cx.notify();
        }
    }

    pub(super) fn remeasure_key(&self, key: &TimelineKey) {
        if let Some(ix) = self.entries.iter().position(|e| &e.key == key) {
            self.list_state.remeasure_items(ix..ix + 1);
        }
    }

    pub(super) fn dismiss_notice(&mut self, cell_id: u64, cx: &mut Context<Self>) {
        self.dismissed_notices.insert(cell_id);
        if let Some(ix) = self.entries.iter().position(
            |e| matches!(e.kind, TimelineEntryKind::Notice { cell_id: id, .. } if id == cell_id),
        ) {
            self.entries.remove(ix);
            self.list_state.splice(ix..ix + 1, 0);
            cx.notify();
        }
    }
}
