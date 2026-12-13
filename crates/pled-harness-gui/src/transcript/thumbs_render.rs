//! The image row of a sent user message: fixed-height previews that open the lightbox, with a
//! same-size placeholder while one decodes and the old text chip when the file is gone.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, MouseButton, ObjectFit, SharedString, Window, div, img, px};
use pled_harness_types::ImageRef;

use crate::theme::Theme;
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{Chip, ChipTone};

use super::thumb_cache::ThumbState;
use super::thumbs::{chip_label, thumb_size, tooltip_label};

/// Opens the lightbox of the image at the given index of the message.
pub type OnOpen = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Renders `images` of message `cell_id`, `states[i]` being the preview state of `images[i]`.
pub fn render_image_row(
    cell_id: u64,
    images: &[ImageRef],
    states: &[ThumbState],
    on_open: OnOpen,
    theme: &Theme,
) -> AnyElement {
    div()
        .id(("transcript-user-images", cell_id))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_start()
        .gap(theme.spacing.s6)
        .pb(theme.spacing.s2)
        .children(
            images
                .iter()
                .zip(states)
                .enumerate()
                .map(|(i, (image, state))| {
                    let (w, h) = thumb_size(image.width, image.height);
                    let frame = div()
                        .id(("transcript-user-image", i as u64))
                        .flex_shrink_0()
                        .w(px(w as f32))
                        .h(px(h as f32))
                        .rounded(theme.radii.xs)
                        .overflow_hidden()
                        .border(theme.borders.thin)
                        .border_color(theme.line);
                    match state {
                        ThumbState::Ready(thumb) => {
                            let on_open = on_open.clone();
                            let tip =
                                SharedString::from(tooltip_label(image, i, Some(thumb.file_bytes)));
                            frame
                                .cursor_pointer()
                                .tooltip(text_tooltip(tip))
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_open(i, window, cx);
                                })
                                .child(
                                    img(thumb.image.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .into_any_element()
                        }
                        ThumbState::Loading => frame.bg(theme.surface_2).into_any_element(),
                        ThumbState::Missing => Chip::new(chip_label(image, i))
                            .tone(ChipTone::Neutral)
                            .mono(true)
                            .into_any_element(),
                    }
                }),
        )
        .into_any_element()
}
