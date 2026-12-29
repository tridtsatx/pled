//! Images of sent user messages in [`TranscriptView`]: the preview row and the lightbox a click
//! on a preview opens.

use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, RenderImage, Task, Window};
use pled_harness_i18n::t;
use pled_harness_types::ImageRef;

use crate::app::AppModel;
use crate::lightbox::{LightboxContent, render_lightbox};
use crate::theme::ActiveTheme as _;

use super::model::TimelineEntryKind;
use super::thumb_cache::{load_file, load_full};
use super::thumbs::decode_remote;
use super::thumbs_render::{OnOpen, render_image_row};
use super::view::{TranscriptView, TranscriptViewEvent};

#[cfg(test)]
#[path = "view_images_tests.rs"]
mod view_images_tests;

/// The image whose full-size lightbox is open (at most one): a sent message's stored image, or a
/// file a link named.
pub(super) struct OpenImage {
    name: String,
    /// Element ids of the lightbox.
    index: u64,
    /// Pixel size, when known before decoding.
    dims: Option<(u32, u32)>,
    /// Where a file lives, shown under it.
    detail: Option<String>,
    /// `None` while the full-size texture decodes or when the file is gone.
    texture: Option<Arc<RenderImage>>,
    /// Dropping the lightbox cancels delivery, even if the next session opens the same path.
    loading: Option<Task<()>>,
}

impl TranscriptView {
    /// The preview row of message `cell_id`.
    pub(super) fn render_user_images(
        &self,
        cell_id: u64,
        images: &[ImageRef],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let states: Vec<_> = self.thumbs.update(cx, |thumbs, cx| {
            images.iter().map(|image| thumbs.state(image, cx)).collect()
        });
        let weak = cx.weak_entity();
        let on_open: OnOpen = Rc::new(move |index, window, cx| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |this, cx| {
                    this.open_message_image(cell_id, index, window, cx)
                });
            }
        });
        render_image_row(cell_id, images, &states, on_open, cx.theme())
    }

    fn open_message_image(
        &mut self,
        cell_id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let image = self.entries.iter().find_map(|entry| match &entry.kind {
            TimelineEntryKind::User {
                cell_id: id,
                images,
                ..
            } => {
                if *id == cell_id {
                    images.get(index).cloned()
                } else {
                    None
                }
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
            | TimelineEntryKind::Working { .. } => None,
        });
        let Some(image) = image else { return };
        self.open_stored_image(&image, index, window, cx);
    }

    /// Opens the lightbox on an image of the daemon's image store.
    pub(super) fn open_stored_image(
        &mut self,
        image: &ImageRef,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hash = image.hash.clone();
        let open = OpenImage {
            name: image
                .name
                .clone()
                .unwrap_or_else(|| t!("transcript-image-default-name", number = index + 1)),
            index: index as u64,
            dims: image.width.zip(image.height),
            detail: None,
            texture: None,
            loading: None,
        };
        self.show_lightbox(open, async move { load_full(&hash) }, window, cx);
    }

    /// A remote path never reaches the local file loader, even while disconnected.
    pub(crate) fn open_file_image(
        &mut self,
        path: String,
        app: &Entity<AppModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = OpenImage {
            name: crate::files::links::file_name(&path).to_owned(),
            index: u64::MAX,
            dims: None,
            detail: Some(path.clone()),
            texture: None,
            loading: None,
        };
        let app = app.read(cx);
        if app.remote().is_some() {
            let read = app.request_file_image(path);
            self.show_lightbox(
                open,
                async move {
                    let data = read?.await.ok()?;
                    decode_remote(&data)?.into_render_image()
                },
                window,
                cx,
            );
        } else {
            self.show_lightbox(open, async move { load_file(&path) }, window, cx);
        }
    }

    /// Replaces the open image with `open` and decodes its texture with `load` off the UI thread.
    fn show_lightbox(
        &mut self,
        mut open: OpenImage,
        load: impl Future<Output = Option<Arc<RenderImage>>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_lightbox(Some(&mut *window), cx);
        open.loading = Some(cx.spawn(async move |this, cx| {
            let texture = cx.background_spawn(load).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = &mut this.lightbox {
                    open.texture = texture;
                    open.loading = None;
                    cx.notify();
                }
            });
        }));
        self.lightbox = Some(open);
        window.focus(&self.lightbox_focus, cx);
        cx.notify();
    }

    /// Drops the open image and frees its texture.
    fn release_lightbox(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(texture) = self.lightbox.take().and_then(|open| open.texture) {
            cx.drop_image(texture, window);
        }
    }

    /// Drops the lightbox when the transcript is rebuilt (no focus to restore).
    pub(super) fn drop_lightbox(&mut self, cx: &mut Context<Self>) {
        self.release_lightbox(None, cx);
    }

    pub(super) fn close_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            self.release_lightbox(Some(window), cx);
            cx.emit(TranscriptViewEvent::LightboxClosed);
            cx.notify();
        }
    }

    /// Returns `true` when the transcript image lightbox is currently open.
    pub fn is_lightbox_open(&self) -> bool {
        self.lightbox.is_some()
    }

    /// Closes the lightbox if it is open. Returns `true` when it was.
    pub fn close_lightbox_if_open(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.lightbox.is_some();
        self.close_lightbox(window, cx);
        open
    }

    pub(super) fn render_image_lightbox(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.lightbox.as_ref()?;
        let meta = match (open.loading.is_some(), open.dims, &open.detail) {
            (true, _, _) => t!("transcript-image-loading"),
            (false, Some((w, h)), _) => format!("{w}×{h}"),
            (false, None, Some(detail)) => detail.clone(),
            (false, None, None) => String::new(),
        };
        let content = LightboxContent {
            id: open.index,
            name: open.name.clone().into(),
            meta: meta.into(),
            image: open.texture.clone().map(Into::into),
        };
        let theme = cx.theme().clone();
        Some(render_lightbox(
            content,
            Self::close_lightbox,
            &self.lightbox_focus,
            &theme,
            window,
            cx,
        ))
    }
}
