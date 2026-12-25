//! What a transcript's tool rows get from the view: details of a grouped call, the lightbox for
//! the images a call returned, and `Open` for the source file of a PDF or Office read.

use std::rc::Rc;

use gpui::{Context, Window};
use pled_harness_types::{CallId, ImageRef};

use super::model::TimelineEntryKind;
use super::tools::ToolExtras;
use super::view::{TranscriptView, TranscriptViewEvent};

impl TranscriptView {
    /// The hooks of the tool row or group at list index `ix`.
    pub(crate) fn tool_extras(&self, ix: usize, cx: &Context<Self>) -> ToolExtras {
        let weak = cx.weak_entity();
        let on_open_image = {
            let weak = weak.clone();
            Rc::new(
                move |call_id: &str, index, window: &mut Window, cx: &mut gpui::App| {
                    if let Some(view) = weak.upgrade() {
                        view.update(cx, |this, cx| {
                            this.open_tool_image(call_id, index, window, cx)
                        });
                    }
                },
            )
        };
        let on_open_file = (!self.remote).then(|| {
            let weak = weak.clone();
            Rc::new(move |path: &str, _: &mut Window, cx: &mut gpui::App| {
                if let Some(view) = weak.upgrade() {
                    let full = pled_harness_types::resolve_model_path(
                        &view.read(cx).cwd,
                        path,
                        cfg!(windows),
                    );
                    view.update(cx, |_, cx| {
                        cx.emit(TranscriptViewEvent::OpenFile(full));
                    });
                }
            }) as Rc<dyn Fn(&str, &mut Window, &mut gpui::App)>
        });
        let expand_key = self.entries.get(ix).map(|e| e.key.clone());
        let on_expand = Rc::new(move |call_id: &str, _: &mut Window, cx: &mut gpui::App| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |this, cx| {
                    cx.emit(TranscriptViewEvent::ShowToolDetails(CallId::new(call_id)));
                    if let Some(task_id) = this.entries.iter().find_map(|entry| {
                        let TimelineEntryKind::ToolGroup { group, .. } = &entry.kind else {
                            return None;
                        };
                        group
                            .items
                            .iter()
                            .find(|item| item.id == call_id)
                            .and_then(|item| item.background_task.as_ref())
                            .map(|task| pled_harness_types::TaskId::new(&task.id))
                    }) {
                        cx.emit(TranscriptViewEvent::ShowTaskTail(task_id));
                    }
                    // The expanded row is taller than the group was measured.
                    if let Some(key) = &expand_key {
                        this.remeasure_key(key);
                    }
                    cx.notify();
                });
            }
        });
        ToolExtras {
            thumbs: self.thumbs.clone(),
            on_open_image,
            on_open_file,
            on_expand,
        }
    }

    /// The image `index` of tool call `call_id`, a single row or a member of a group.
    fn tool_image(&self, call_id: &str, index: usize) -> Option<ImageRef> {
        for entry in &self.entries {
            if let TimelineEntryKind::Tool { row, .. } = &entry.kind
                && row.id == call_id
            {
                return row.images.get(index).cloned();
            }
            if let TimelineEntryKind::ToolGroup { group, .. } = &entry.kind
                && let Some(item) = group.items.iter().find(|item| item.id == call_id)
            {
                return item.images.get(index).cloned();
            }
        }
        None
    }

    fn open_tool_image(
        &mut self,
        call_id: &str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(image) = self.tool_image(call_id, index) {
            self.open_stored_image(&image, index, window, cx);
        }
    }
}

#[cfg(test)]
#[path = "view_tool_extras_tests.rs"]
mod view_tool_extras_tests;
