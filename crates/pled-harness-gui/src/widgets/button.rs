//! Square-styled button and icon-button primitives.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, IntoElement, RenderOnce,
    SharedString, Window, div, transparent_black,
};

use crate::theme::{ActiveTheme as _, accent_hover_fill};

use super::chip::Kbd;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Visual treatment for `Button` and `IconButton`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Danger,
}

/// Vertical density for `Button` and `IconButton`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
}

#[derive(Clone, Copy)]
struct ButtonColors {
    bg: Hsla,
    hover_bg: Hsla,
    active_bg: Hsla,
    border: Hsla,
    hover_border: Hsla,
    fg: Hsla,
    hover_fg: Hsla,
}

fn button_colors(variant: ButtonVariant, active: bool, cx: &App) -> ButtonColors {
    let theme = cx.theme();
    match variant {
        ButtonVariant::Primary => {
            let hover_bg = accent_hover_fill(cx);
            ButtonColors {
                bg: theme.accent,
                hover_bg,
                active_bg: hover_bg,
                border: theme.accent,
                hover_border: hover_bg,
                fg: theme.on_accent,
                hover_fg: theme.on_accent,
            }
        }
        ButtonVariant::Secondary => ButtonColors {
            bg: if active {
                theme.sel
            } else {
                transparent_black()
            },
            hover_bg: theme.hover,
            active_bg: theme.sel,
            border: theme.line_strong,
            hover_border: theme.fg_faint,
            fg: if active { theme.fg_strong } else { theme.fg },
            hover_fg: theme.fg_strong,
        },
        ButtonVariant::Ghost => ButtonColors {
            bg: if active {
                theme.sel
            } else {
                transparent_black()
            },
            hover_bg: theme.hover,
            active_bg: theme.sel,
            border: transparent_black(),
            hover_border: transparent_black(),
            fg: if active {
                theme.fg_strong
            } else {
                theme.fg_dim
            },
            hover_fg: theme.fg,
        },
        ButtonVariant::Danger => ButtonColors {
            bg: if active {
                theme.red_soft
            } else {
                transparent_black()
            },
            hover_bg: theme.red_soft,
            active_bg: theme.red_soft,
            border: theme.red.opacity(0.45),
            hover_border: theme.red,
            fg: theme.red,
            hover_fg: theme.red,
        },
    }
}

/// Interactive button with Primary, Secondary, Ghost, and Danger variants.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    active: bool,
    full_width: bool,
    leading_icon: Option<AnyElement>,
    trailing_icon: Option<AnyElement>,
    kbd: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    /// Creates a secondary medium button with `label`.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Md,
            disabled: false,
            active: false,
            full_width: false,
            leading_icon: None,
            trailing_icon: None,
            kbd: None,
            on_click: None,
        }
    }

    /// Sets the visual variant.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Uses the primary accent variant.
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    /// Uses the borderless ghost variant.
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// Uses the destructive danger variant.
    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    /// Sets the button height and padding preset.
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Uses the compact 24 px height preset.
    pub fn small(self) -> Self {
        self.size(ButtonSize::Sm)
    }

    /// Disables pointer and keyboard interaction and dims the button.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Marks the button in an active/selected visual state.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Stretches the button to fill its parent width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Renders an icon element before the label.
    pub fn leading_icon(mut self, icon: impl IntoElement) -> Self {
        self.leading_icon = Some(icon.into_any_element());
        self
    }

    /// Renders an icon element after the label.
    pub fn trailing_icon(mut self, icon: impl IntoElement) -> Self {
        self.trailing_icon = Some(icon.into_any_element());
        self
    }

    /// Displays an inline keyboard shortcut badge after the label.
    pub fn kbd(mut self, kbd: impl Into<SharedString>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    /// Registers a click and Space/Enter activation handler.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = button_colors(self.variant, self.active, cx);
        let focus_shadow = theme.focus_ring_shadow();

        let style = &theme.components.button;
        let (height, pad_x, font_size) = match self.size {
            ButtonSize::Sm => (style.height_sm, style.pad_x_sm, style.font_size_sm),
            ButtonSize::Md => (style.height, style.pad_x, style.font_size),
        };

        let weight = match self.variant {
            ButtonVariant::Primary => FontWeight::SEMIBOLD,
            ButtonVariant::Secondary | ButtonVariant::Ghost | ButtonVariant::Danger => {
                FontWeight::NORMAL
            }
        };

        let kbd_element = self.kbd.map(|key| Kbd::new(key).into_any_element());

        let (bg, border, fg) = if self.disabled && self.variant == ButtonVariant::Primary {
            (theme.surface_2, theme.line_strong, theme.fg_dim)
        } else {
            (colors.bg, colors.border, colors.fg)
        };

        div()
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .when(self.full_width, |this| this.w_full())
            .h(height)
            .px(pad_x)
            .gap(theme.spacing.s6)
            .rounded(style.radius)
            .border(style.border_width)
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(font_size)
            .font_weight(weight)
            .whitespace_nowrap()
            .when(self.disabled, |this| {
                if self.variant == ButtonVariant::Primary {
                    this.cursor_default()
                } else {
                    this.opacity(0.62).cursor_default()
                }
            })
            .when(!self.disabled, |this| {
                this.focusable()
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(colors.hover_bg)
                            .border_color(colors.hover_border)
                            .text_color(colors.hover_fg)
                    })
                    .active(|s| s.bg(colors.active_bg))
                    .focus_visible(|s| s.shadow(vec![focus_shadow]))
                    .when_some(self.on_click, |el, handler| {
                        el.on_click(move |event, window, cx| handler(event, window, cx))
                    })
            })
            .children(self.leading_icon)
            .child(div().min_w_0().truncate().child(self.label))
            .children(self.trailing_icon)
            .children(kbd_element)
    }
}

/// Square icon-only button sharing the button palette and size tokens.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: AnyElement,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    active: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    /// Creates a ghost medium square icon button.
    pub fn new(id: impl Into<ElementId>, icon: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            icon: icon.into_any_element(),
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Md,
            disabled: false,
            active: false,
            tooltip: None,
            on_click: None,
        }
    }

    /// Sets the visual variant.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets the square edge length (`Sm` = 24 px, `Md` = 28 px).
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Uses the compact 24 px square preset.
    pub fn small(self) -> Self {
        self.size(ButtonSize::Sm)
    }

    /// Disables interaction and dims the button.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Highlights the button in its active state.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Shows a plain text tooltip when hovering this icon button.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Registers a click and Space/Enter activation handler.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = button_colors(self.variant, self.active, cx);
        let focus_shadow = theme.focus_ring_shadow();

        let style = &theme.components.button;
        let edge = match self.size {
            ButtonSize::Sm => style.height_sm,
            ButtonSize::Md => style.height,
        };

        div()
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(edge)
            .rounded(style.radius)
            .border(style.border_width)
            .border_color(colors.border)
            .bg(colors.bg)
            .text_color(colors.fg)
            .when(self.disabled, |this| this.opacity(0.45).cursor_default())
            .when(!self.disabled, |this| {
                this.focusable()
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(colors.hover_bg)
                            .border_color(colors.hover_border)
                            .text_color(colors.hover_fg)
                    })
                    .active(|s| s.bg(colors.active_bg))
                    .focus_visible(|s| s.shadow(vec![focus_shadow]))
                    .when_some(self.on_click, |el, handler| {
                        el.on_click(move |event, window, cx| handler(event, window, cx))
                    })
            })
            .when_some(self.tooltip, |el, tip| {
                el.tooltip(super::tooltip::text_tooltip(tip))
            })
            .child(self.icon)
    }
}
