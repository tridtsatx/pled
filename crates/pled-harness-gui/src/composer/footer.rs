//! Composer footer bar (mode chip, two separate bold pretty model & effort labels
//! without icons or chevrons, `↵` send / `↵ Queue` / stop action button) and the
//! hint line below the card.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, Pixels, Role, ScrollEvent, SharedString, div, px,
    transparent_black,
};
use pled_harness_i18n::t;
use pled_harness_types::Mode;

use crate::icons::{
    alert_triangle_icon, bolt_icon, enter_icon, eye_icon, stop_icon, terminal_icon, tool_icon,
};
use crate::theme::{Theme, accent_hover_fill, mix};
use crate::widgets::{Kbd, Tooltip};

use super::Composer;
use super::action_state::FooterAction;
use super::logic::{mode_tone, mode_warning_tint};
use super::model_chip::{self, ModelBadge};
use super::types::ComposerEvent;

/// Pointer travel (or wheel line) that makes one step on a chip; matches the input's line height.
const WHEEL_STEP_PX: Pixels = px(21.0);
const MODE_ICON_SIZE: f32 = 14.0;
/// Key labels (neutral `Ctrl`/`Alt`/`Shift` form, see `key_label`) shown in tooltips; the
/// bindings live in `shell/keymap.rs` (`shift-tab`, `alt-e`) and the composer's key handler.
const MODE_SHORTCUT: &str = "Shift+Tab";
const EFFORT_SHORTCUT: &str = "Alt+E";

/// Visual inputs required to render the composer footer row.
pub(super) struct FooterState<'a> {
    pub(super) mode_label: &'a SharedString,
    pub(super) model_label: &'a SharedString,
    pub(super) model_badge: &'a ModelBadge,
    pub(super) effort_label: &'a SharedString,
    pub(super) action: FooterAction,
    /// The draft is a `!` shell command: the mode chip reads `Shell` and stops cycling.
    pub(super) shell_mode: bool,
}

/// Renders the footer row inside the composer card (no `@` button).
pub(super) fn render_footer(
    state: FooterState<'_>,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let tint = mode_warning_tint(mode_tone(state.mode_label.as_ref()));
    // Neutral for every mode; a muted red mixed from theme tokens only for `Bypass`.
    let (mode_fg, mode_border) = match tint {
        Some(k) => (
            mix(theme.fg_dim, theme.red, k),
            mix(theme.line_strong, theme.red, k),
        ),
        None => (theme.fg_dim, theme.line_strong),
    };
    let shell_mode = state.shell_mode;
    let mode = Mode::parse(state.mode_label.as_ref()).unwrap_or_default();
    let (mode_fg, mode_border) = if shell_mode {
        (theme.fg, theme.line_strong)
    } else {
        (mode_fg, mode_border)
    };

    // One glyph per mode (neutral; only Bypass leans red, via `mode_fg`). The chip keeps its
    // name for screen readers and the tooltip, since the icon alone says nothing to them.
    let mode_icon = if shell_mode {
        terminal_icon(mode_fg, px(MODE_ICON_SIZE)).into_any_element()
    } else {
        mode_glyph(mode, mode_fg, px(MODE_ICON_SIZE))
    };
    let mode_chip = div()
        .id(("composer-mode-chip", entity_id))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(theme.components.button.height_sm)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(mode_border)
        .bg(transparent_black())
        .child(mode_icon)
        .when(shell_mode, |this| {
            this.aria_label(t!("composer-mode-shell-aria"))
        })
        .when(!shell_mode, |this| {
            let mode_name = mode_label(mode);
            let perm_line = mode_permission_line(mode);
            let title = SharedString::from(mode_name.clone());
            let details = vec![
                SharedString::from(sentence_case(&perm_line)),
                SharedString::from(t!("composer-scroll-to-change")),
            ];
            this.cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .role(Role::Button)
                .aria_label(t!("composer-mode-aria", mode = &mode_name))
                .aria_description(perm_line)
                .aria_keyshortcuts(MODE_SHORTCUT)
                .tooltip(Tooltip::build(
                    title,
                    details,
                    Some(SharedString::new_static(MODE_SHORTCUT)),
                ))
                .on_click(cx.listener(|_composer, _, _window, cx| {
                    cx.emit(ComposerEvent::ModeCycle);
                }))
                .on_scroll(cx.listener(|composer, event: &ScrollEvent, _window, cx| {
                    let step = composer.mode_wheel.feed(
                        event.delta,
                        event.touch_phase,
                        WHEEL_STEP_PX,
                        Instant::now(),
                    );
                    if let Some(step) = step {
                        cx.emit(ComposerEvent::ModeWheel(step));
                        cx.stop_propagation();
                    }
                }))
        });
    let shell_hint = shell_mode.then(|| {
        div()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_faint)
            .whitespace_nowrap()
            .child(t!("composer-shell-hint"))
    });

    let model_btn = plain_label_button(
        ("composer-model-btn", entity_id),
        model_chip::content(state.model_label, state.model_badge, entity_id, theme, cx),
        theme,
    )
    .min_w_0()
    .when_some(state.model_badge.fusion_tip.clone(), |button, tip| {
        button
            .max_w(px(model_chip::FUSION_CHIP_MAX_WIDTH))
            .tooltip(Tooltip::build("Fusion", tip, None))
    })
    .on_click(cx.listener(|_composer, _, _window, cx| {
        cx.emit(ComposerEvent::OpenModelPicker);
    }));

    let effort_btn = (!state.effort_label.is_empty()).then(|| {
        let effort: &str = state.effort_label.as_ref();
        plain_label_button(
            ("composer-effort-btn", entity_id),
            state.effort_label.clone(),
            theme,
        )
        .role(Role::Button)
        .aria_label(t!("composer-effort-aria", effort = effort))
        .aria_keyshortcuts(EFFORT_SHORTCUT)
        .tooltip(Tooltip::build(
            t!("composer-effort-tooltip-title"),
            vec![SharedString::from(t!("composer-scroll-to-change"))],
            Some(SharedString::new_static(EFFORT_SHORTCUT)),
        ))
        .on_click(cx.listener(|_composer, _, _window, cx| {
            cx.emit(ComposerEvent::OpenEffortMenu);
        }))
        .on_scroll(cx.listener(|composer, event: &ScrollEvent, _window, cx| {
            let step = composer.effort_wheel.feed(
                event.delta,
                event.touch_phase,
                WHEEL_STEP_PX,
                Instant::now(),
            );
            if let Some(step) = step {
                cx.emit(ComposerEvent::EffortWheel(step));
                cx.stop_propagation();
            }
        }))
    });

    let action_btn = render_action_button(state.action, theme, cx);

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .min_w_0()
        .pt(theme.spacing.s4)
        .pr(theme.spacing.s6)
        .pb(theme.spacing.s6)
        .pl(theme.spacing.s8)
        .child(mode_chip)
        .children(shell_hint)
        .child(div().flex_1().min_w(theme.spacing.s8))
        .child(model_btn)
        .children(effort_btn)
        .child(action_btn)
        .into_any_element()
}

/// The line under the composer card: only the "press Esc again" warning while
/// a stop is armed (no permanent key hints).
pub(super) fn render_hint_line(esc_armed: bool, theme: &Theme) -> Option<AnyElement> {
    esc_armed.then(|| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .h(px(22.0))
            .px(theme.spacing.s4)
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.yellow)
            .child(Kbd::new("Esc"))
            .child(t!("composer-esc-stop-hint"))
            .into_any_element()
    })
}

/// Localized display name of a permission mode.
fn mode_label(mode: Mode) -> String {
    match mode {
        Mode::Build => t!("composer-mode-build"),
        Mode::Auto => t!("composer-mode-auto"),
        Mode::Plan => t!("composer-mode-plan"),
        Mode::Bypass => t!("composer-mode-bypass"),
    }
}

/// Localized permission description for a mode (lowercase, matching [`Mode::permission_line`]).
fn mode_permission_line(mode: Mode) -> String {
    match mode {
        Mode::Build => t!("composer-mode-build-desc"),
        Mode::Auto => t!("composer-mode-auto-desc"),
        Mode::Plan => t!("composer-mode-plan-desc"),
        Mode::Bypass => t!("composer-mode-bypass-desc"),
    }
}

/// The permission mode's glyph.
fn mode_glyph(mode: Mode, color: Hsla, size: Pixels) -> AnyElement {
    match mode {
        Mode::Build => tool_icon(color, size).into_any_element(),
        Mode::Auto => bolt_icon(color, size).into_any_element(),
        Mode::Plan => eye_icon(color, size).into_any_element(),
        Mode::Bypass => alert_triangle_icon(color, size).into_any_element(),
    }
}

/// `"ask before edits"` -> `"Ask before edits"`.
fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn plain_label_button(
    id: (&'static str, gpui::EntityId),
    label: impl IntoElement,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(26.0))
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .bg(transparent_black())
        .text_size(theme.font_sizes.fs_13)
        .text_color(theme.fg)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(theme.hover))
        .child(label)
}

/// Side of the square action button (send `↵` and stop share one footprint).
const ACTION_BTN_SIZE: f32 = 28.0;
const ACTION_ICON_SIZE: f32 = 14.0;

fn action_button_base(
    id: &'static str,
    theme: &Theme,
    cx: &Context<Composer>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id((id, cx.entity_id()))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(ACTION_BTN_SIZE))
        .rounded(theme.radii.sm)
}

fn render_action_button(
    action: FooterAction,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    match action {
        FooterAction::Stop => action_button_base("composer-stop-btn", theme, cx)
            .w(px(ACTION_BTN_SIZE))
            .bg(theme.fg_strong)
            .cursor_pointer()
            .hover(|s| s.opacity(0.90))
            .on_click(cx.listener(|composer, _, _window, cx| {
                composer.emit_stop(cx);
            }))
            .child(stop_icon(theme.bg, px(ACTION_ICON_SIZE)))
            .into_any_element(),
        FooterAction::Queue => {
            let hover_bg = accent_hover_fill(cx);
            action_button_base("composer-queue-btn", theme, cx)
                .gap(theme.spacing.s4)
                .pl(theme.spacing.s6)
                .pr(theme.spacing.s8)
                .bg(theme.accent)
                .text_color(theme.on_accent)
                .text_size(theme.font_sizes.fs_12)
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(|composer, _, window, cx| {
                    composer.submit(window, cx);
                }))
                .child(enter_icon(theme.on_accent, px(ACTION_ICON_SIZE)))
                .child(t!("composer-action-queue"))
                .into_any_element()
        }
        FooterAction::Send { enabled } => {
            let hover_bg = accent_hover_fill(cx);
            let icon_color = if enabled {
                theme.on_accent
            } else {
                theme.fg_faint
            };
            action_button_base("composer-send-btn", theme, cx)
                .w(px(ACTION_BTN_SIZE))
                .when(enabled, |this| {
                    this.bg(theme.accent)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(|composer, _, window, cx| {
                            composer.submit(window, cx);
                        }))
                })
                .when(!enabled, |this| this.bg(theme.sel).cursor_default())
                .child(enter_icon(icon_color, px(ACTION_ICON_SIZE)))
                .into_any_element()
        }
    }
}
