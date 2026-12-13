//! Section header line of the Advanced list (Kind tab on `all`).

use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, div, px};
use pled_harness_types::ModelKind;

use crate::theme::Theme;

use super::kind_sections::section_title;
use super::render_row::MODEL_ROW_HEIGHT;

/// A header as tall as a model row (the list is uniform), its text at the foot so it
/// reads as the title of the rows below.
pub(super) fn render_kind_section(kind: ModelKind, count: usize, theme: &Theme) -> AnyElement {
    div()
        .w_full()
        .h(px(MODEL_ROW_HEIGHT))
        .px(theme.spacing.s12)
        .pb(theme.spacing.s6)
        .flex()
        .flex_row()
        .items_end()
        .gap(theme.spacing.s8)
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(section_title(kind)),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(count.to_string()),
        )
        .into_any_element()
}
