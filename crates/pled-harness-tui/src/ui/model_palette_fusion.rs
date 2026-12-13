//! The Fusion entry's strip: one row per half, `lead  ‹ GPT-5 ›` over
//! `sidekick  ‹ SWE ›`, the focused half lit, the keys on the right.

use pled_harness_app::state::{FusionHalf, FusionSelectors, route_display_name};
use pled_harness_i18n::t;
use pled_harness_render::{display_width, truncate_to_width};

use crate::ui::model_palette_view::{Canvas, View, glyph};

/// Width of the half labels, so both model chips start in one column.
const LABEL_W: usize = 10;

impl View<'_, '_> {
    /// `lead      ‹ GPT-5 ›` / `sidekick  ‹ SWE ›      ←/→ model · ↑/↓ half · ⏎ apply …`.
    pub(crate) fn fusion_strip(
        &self,
        c: &mut Canvas,
        x: u16,
        y: u16,
        width: usize,
        selectors: &FusionSelectors,
    ) {
        let opts = self.opts;
        let theme = &opts.theme;
        let end = x + u16::try_from(width).unwrap_or(u16::MAX);
        let on = self.state.fusion_pick().is_some();
        let sep = opts.glyphs.dot_sep;
        let (lr, ud, enter) = (
            glyph(opts, "←/→", "left/right"),
            glyph(opts, "↑/↓", "up/down"),
            glyph(opts, "⏎", "enter"),
        );
        let esc = glyph(opts, "⎋", "esc");
        let hint = if on {
            t!(
                "tui-models-fusion-hints-off",
                lr = lr,
                sep = sep,
                ud = ud,
                enter = enter,
                backspace = glyph(opts, "⌫", "bksp"),
                esc = esc,
            )
        } else {
            t!(
                "tui-models-fusion-hints",
                lr = lr,
                sep = sep,
                ud = ud,
                enter = enter,
                esc = esc,
            )
        };
        let hint_x = end.saturating_sub(u16::try_from(display_width(&hint)).unwrap_or(0));
        for (row, half) in [FusionHalf::Lead, FusionHalf::Sidekick]
            .into_iter()
            .enumerate()
        {
            let y = y + u16::try_from(row).unwrap_or(0);
            let label = format!("{:<LABEL_W$}", half.label().to_lowercase());
            let at = c.put(x, y, &label, theme.dim);
            let name = selectors.pick(half).map_or_else(
                || t!("app-fusion-no-model"),
                |r| route_display_name(r, &self.state.models),
            );
            let (left, right) = if selectors.steppable() {
                (glyph(opts, "‹ ", "< "), glyph(opts, " ›", " >"))
            } else {
                ("", "")
            };
            // The chip leaves room for the hint on the second row.
            let room = usize::from(hint_x.saturating_sub(at)).saturating_sub(1);
            let name = truncate_to_width(
                &name,
                room.saturating_sub(display_width(left) + display_width(right) + 2),
                true,
            );
            let style = if selectors.focus() == half {
                theme.accent_chip()
            } else {
                theme.dim
            };
            c.put(at, y, &format!(" {left}{name}{right} "), style);
        }
        c.put(hint_x, y + 1, &hint, theme.faint);
    }
}
