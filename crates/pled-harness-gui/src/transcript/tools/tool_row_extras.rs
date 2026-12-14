//! What the transcript adds to a `read` row of a PDF or Office file: the images the call
//! returned as thumbnails (they open in the lightbox) and an `Open` button for the source file.

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, Window, div};
use pled_harness_i18n::t;

use crate::theme::ActiveTheme as _;
use crate::widgets::Button;

use super::document::is_document_path;
use super::tool_row::{IdHandler, ToolRow};
use crate::transcript::thumb_cache::ThumbCache;
use crate::transcript::thumbs_render::{OnOpen, render_image_row};

/// Opens the lightbox on the image `index` of the call named by the first argument.
pub type ImageHandler = Rc<dyn Fn(&str, usize, &mut Window, &mut App)>;

/// The view-side hooks of a [`ToolRow`] or a [`super::GroupRow`]: rows work without them.
#[derive(Clone)]
pub struct ToolExtras {
    /// Decodes the thumbnails.
    pub thumbs: Entity<ThumbCache>,
    pub on_open_image: ImageHandler,
    /// Opens the file at the given path with the system viewer; `None` when the file is not on
    /// this computer (a remote window).
    pub on_open_file: Option<IdHandler>,
    /// A row was expanded: its durable details (result, images) are wanted.
    pub on_expand: IdHandler,
}

/// Stable element id of a row's thumbnail strip, apart from the ones of message previews.
fn strip_id(call_id: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("tool-images", call_id).hash(&mut hasher);
    hasher.finish()
}

/// The thumbnails of what the call returned and the `+N more` note under them.
pub(super) fn render_images(view: &ToolRow, cx: &mut App) -> Option<AnyElement> {
    let extras = view.extras.as_ref()?;
    let row = &view.row;
    if row.images.is_empty() {
        return None;
    }
    let states: Vec<_> = extras.thumbs.update(cx, |thumbs, cx| {
        row.images
            .iter()
            .map(|image| thumbs.state(image, cx))
            .collect()
    });
    let call_id = row.id.clone();
    let open = extras.on_open_image.clone();
    let on_open: OnOpen = Rc::new(move |index, window, cx| open(&call_id, index, window, cx));
    let theme = cx.theme();
    let strip = render_image_row(strip_id(&row.id), &row.images, &states, on_open, theme);
    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .p(theme.spacing.s8)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .child(strip)
            .when(row.images_more > 0, |this| {
                this.child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(t!("transcript-tool-images-more", count = row.images_more)),
                )
            })
            .into_any_element(),
    )
}

/// `Open` for the source file of a PDF or Office read; absent in a remote window.
pub(super) fn open_file_button(view: &ToolRow) -> Option<Button> {
    let open = view.extras.as_ref()?.on_open_file.clone()?;
    let path = view.row.summary.clone();
    is_document_path(&path).then(|| {
        Button::new(
            (view.id.clone(), "open-file"),
            t!("transcript-tool-open-file"),
        )
        .small()
        .ghost()
        .on_click(move |_ev, window, cx| open(&path, window, cx))
    })
}
