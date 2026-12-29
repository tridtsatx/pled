//! Compact metadata chips and monospace keyboard shortcut badges.

use gpui::prelude::*;
use gpui::{AnyElement, App, Hsla, IntoElement, RenderOnce, SharedString, Window, div, px};

use crate::theme::ActiveTheme as _;

use super::key_label::host_label;

/// Semantic tone for `Chip`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChipTone {
    #[default]
    Neutral,
    Strong,
    Accent,
    Green,
    Red,
    Yellow,
    Cyan,
}

fn chip_colors(tone: ChipTone, cx: &App) -> (Hsla, Hsla, Hsla) {
    let theme = cx.theme();
    match tone {
        ChipTone::Neutral => (theme.surface_2, theme.line, theme.fg_dim),
        ChipTone::Strong => (theme.surface_2, theme.line_strong, theme.fg),
        ChipTone::Accent => (theme.accent_soft, theme.accent_line, theme.accent_text),
        ChipTone::Green => (theme.green_soft, theme.green.opacity(0.32), theme.green),
        ChipTone::Red => (theme.red_soft, theme.red.opacity(0.32), theme.red),
        ChipTone::Yellow => (theme.yellow_soft, theme.yellow.opacity(0.32), theme.yellow),
        ChipTone::Cyan => (theme.cyan_soft, theme.cyan.opacity(0.32), theme.cyan),
    }
}

/// Compact metadata badge matching `.chip` in `base.css`.
#[derive(IntoElement)]
pub struct Chip {
    label: SharedString,
    tone: ChipTone,
    mono: bool,
    leading: Option<AnyElement>,
}

impl Chip {
    /// Creates a neutral chip displaying `label`.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: ChipTone::Neutral,
            mono: false,
            leading: None,
        }
    }

    /// Sets the semantic color tone.
    pub fn tone(mut self, tone: ChipTone) -> Self {
        self.tone = tone;
        self
    }

    /// Uses `JetBrains Mono` instead of the UI sans font.
    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    /// Renders a small element (e.g. a dot or icon) before the label.
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let style = &theme.components.chip;
        let (bg, border, fg) = chip_colors(self.tone, cx);

        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(style.height)
            .px(style.pad_x)
            .gap(style.gap)
            .rounded(style.radius)
            .border(style.border_width)
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(style.font_size)
            .when(self.mono, |this| this.font_family(theme.fonts.mono.clone()))
            .whitespace_nowrap()
            .children(self.leading)
            .child(self.label)
    }
}

/// Monospace keycap badge matching `.kbd` in `base.css`.
#[derive(IntoElement)]
pub struct Kbd {
    key: SharedString,
    literal: bool,
}

impl Kbd {
    /// Creates a keycap badge for a shortcut token (e.g. `"⌘K"` or `"Esc"`).
    pub fn new(key: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            literal: false,
        }
    }

    /// Like [`Kbd::new`] but never rewritten for the host platform (for keys that stay
    /// physical Ctrl on every OS).
    pub fn literal(key: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            literal: true,
        }
    }
}

impl RenderOnce for Kbd {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let key = if self.literal {
            self.key
        } else {
            SharedString::from(host_label(&self.key).into_owned())
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .px(px(5.0))
            .py(theme.spacing.s2)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.surface)
            .text_color(theme.fg_dim)
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .line_height(px(12.0))
            .whitespace_nowrap()
            .child(key)
    }
}

/// Horizontal cluster of keycap badges separated by 2 px.
#[derive(IntoElement)]
pub struct KbdGroup {
    keys: Vec<SharedString>,
}

impl KbdGroup {
    /// Creates a group of keycaps from any sequence of key labels.
    pub fn new<S: Into<SharedString>>(keys: impl IntoIterator<Item = S>) -> Self {
        Self {
            keys: keys.into_iter().map(Into::into).collect(),
        }
    }
}

impl RenderOnce for KbdGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s2)
            .children(self.keys.into_iter().map(Kbd::new))
    }
}
