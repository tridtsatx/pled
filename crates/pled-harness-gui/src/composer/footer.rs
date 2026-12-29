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
    alert_triangle_icon, bolt_icon, enter_icon, eye_icon, mic_icon, stop_icon, terminal_icon,
    tool_icon,
};
use crate::theme::{Theme, accent_hover_fill, mix};
use crate::voice::{VOICE_METER_BARS, VoiceUiState};
use crate::widgets::{Kbd, Tooltip};

use super::Composer;
use super::action_state::FooterAction;
use super::logic::{mode_tone, mode_warning_tint};
use super::model_chip::{self, ModelBadge};
use super::types::ComposerEvent;

/// Pointer travel (or wheel line) that makes one step on a chip; matches the input's line height.
const WHEEL_STEP_PX: Pixels = px(21.0);
const MODE_ICON_SIZE: f32 = 16.0;
/// Key labels (neutral `Ctrl`/`Alt`/`Shift` form, see `key_label`) shown in tooltips; the
/// bindings live in `shell/keymap.rs` (`shift-tab`, `alt-e`) and the composer's key handler.
const MODE_SHORTCUT: &str = "Shift+Tab";
const EFFORT_SHORTCUT: &str = "Alt+E";
const VOICE_SHORTCUT: &str = "Alt+V";

/// Visual inputs required to render the composer footer row.
pub(super) struct FooterState<'a> {
    pub(super) mode_label: &'a SharedString,
    pub(super) model_label: &'a SharedString,
    pub(super) model_badge: &'a ModelBadge,
    pub(super) effort_label: &'a SharedString,
    pub(super) action: FooterAction,
    /// The draft is a `!` shell command: the mode chip reads `Shell` and stops cycling.
    pub(super) shell_mode: bool,
    pub(super) voice_state: &'a VoiceUiState,
    pub(super) voice_live_enabled: bool,
    /// Beginner mode hides mode and reasoning effort controls.
    pub(super) beginner_mode: bool,
}

/// Renders the footer row inside the composer card (no `@` button).
pub(super) fn render_footer(
    state: FooterState<'_>,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    render_footer_div(state, theme, cx).into_any_element()
}

pub(super) fn render_footer_div(
    state: FooterState<'_>,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> gpui::Div {
    let entity_id = cx.entity_id();
    let tint = mode_warning_tint(mode_tone(state.mode_label.as_ref()));
    // Crisp foreground for every mode; a clearer red mixed from theme tokens only for `Bypass`.
    let (mode_fg, mode_border) = match tint {
        Some(k) => (
            mix(theme.fg, theme.red, (k * 1.4).min(0.65)),
            mix(theme.line_strong, theme.red, (k * 1.2).min(0.55)),
        ),
        None => (theme.fg, theme.line_strong),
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
        .size(px(ACTION_BTN_SIZE))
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
            .min_w_0()
            .truncate()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_faint)
            .child(t!("composer-shell-hint"))
    });

    let model_btn = plain_label_button(
        ("composer-model-btn", entity_id),
        model_chip::content(state.model_label, state.model_badge, entity_id, theme, cx),
        theme,
    )
    .flex_shrink_1()
    .min_w_0()
    .overflow_hidden()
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

    let voice_el = render_voice_control(state.voice_state, state.voice_live_enabled, theme, cx);
    let action_btn = render_action_button(state.action, theme, cx);

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_x(theme.spacing.s6)
        .gap_y(theme.spacing.s4)
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .pt(theme.spacing.s4)
        .pr(theme.spacing.s6)
        .pb(theme.spacing.s6)
        .pl(theme.spacing.s8)
        .when(!state.beginner_mode || shell_mode, |this| {
            this.child(mode_chip)
        })
        .children(shell_hint)
        .child(div().flex_1().min_w_0())
        .child(model_btn)
        .when(!state.beginner_mode, |this| this.children(effort_btn))
        .child(voice_el)
        .child(action_btn)
}

/// The line under the composer card: "press Esc again" while stop is armed, or
/// "press Ctrl+Enter again" while immediate interrupt is armed.
pub(super) fn render_hint_line(
    esc_armed: bool,
    ctrl_enter_armed: bool,
    theme: &Theme,
) -> Option<AnyElement> {
    if esc_armed {
        return Some(
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .min_w_0()
                .gap(theme.spacing.s4)
                .min_h(px(22.0))
                .py(px(2.0))
                .px(theme.spacing.s4)
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.yellow)
                .child(div().flex_shrink_0().child(Kbd::new("Esc")))
                .child(div().flex_1().min_w_0().child(t!("composer-esc-stop-hint")))
                .into_any_element(),
        );
    }
    ctrl_enter_armed.then(|| {
        div()
            .flex()
            .flex_row()
            .items_start()
            .w_full()
            .min_w_0()
            .gap(theme.spacing.s4)
            .min_h(px(22.0))
            .py(px(2.0))
            .px(theme.spacing.s4)
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.yellow)
            .child(div().flex_shrink_0().child(Kbd::new("Ctrl+Enter")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t!("composer-ctrl-enter-interrupt-hint")),
            )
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

fn render_voice_control(
    voice: &VoiceUiState,
    live_mode_enabled: bool,
    theme: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    match voice {
        VoiceUiState::Idle => action_button_base("composer-voice-btn", theme, cx)
            .relative()
            .w(px(ACTION_BTN_SIZE))
            .border(theme.borders.thin)
            .border_color(if live_mode_enabled {
                mix(theme.line_strong, theme.accent, 0.55)
            } else {
                theme.line_strong
            })
            .bg(transparent_black())
            .cursor_pointer()
            .hover(|s| s.bg(theme.hover))
            .role(Role::Button)
            .aria_label(t!("composer-voice-tooltip-title"))
            .aria_keyshortcuts(VOICE_SHORTCUT)
            .tooltip(Tooltip::build(
                t!("composer-voice-tooltip-title"),
                vec![SharedString::from(t!("composer-voice-tooltip-desc"))],
                Some(SharedString::new_static(VOICE_SHORTCUT)),
            ))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|_composer, event: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    let anchor = gpui::Bounds::new(event.position, gpui::size(px(1.0), px(1.0)));
                    cx.emit(ComposerEvent::VoiceMenu { anchor });
                }),
            )
            .on_click(cx.listener(|_composer, _, _window, cx| {
                cx.emit(ComposerEvent::VoiceToggle);
            }))
            .child(mic_icon(
                if live_mode_enabled {
                    theme.accent_text
                } else {
                    theme.fg_dim
                },
                px(ACTION_ICON_SIZE),
            ))
            .when(live_mode_enabled, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(3.0))
                        .right(px(3.0))
                        .size(px(5.0))
                        .rounded_full()
                        .bg(theme.accent),
                )
            })
            .into_any_element(),
        VoiceUiState::Connecting => div()
            .id(("composer-voice-connecting", entity_id))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .h(px(ACTION_BTN_SIZE))
            .px(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.surface)
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_dim)
            .whitespace_nowrap()
            .child(mic_icon(theme.fg_faint, px(12.0)))
            .child(t!("composer-voice-connecting"))
            .into_any_element(),
        VoiceUiState::Recording {
            elapsed_secs,
            live,
            live_mode,
            silence_progress,
            levels,
            ..
        } => {
            let mins = elapsed_secs / 60;
            let secs = elapsed_secs % 60;
            let timer = format!("{mins:02}:{secs:02}");
            let start_idx = levels.len().saturating_sub(VOICE_METER_BARS);
            let bar_levels: Vec<f32> = if levels.is_empty() {
                vec![0.1; 8]
            } else {
                levels[start_idx..].to_vec()
            };
            let bars = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .h(px(16.0))
                .children(bar_levels.into_iter().map(|lvl| {
                    let h = 3.0 + lvl.clamp(0.0, 1.0) * 13.0;
                    div()
                        .w(px(2.0))
                        .h(px(h))
                        .rounded(theme.radii.sm)
                        .bg(theme.red)
                }));
            let hover_bg = accent_hover_fill(cx);
            div()
                .id(("composer-voice-recording", entity_id))
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .h(px(if *live_mode {
                    ACTION_BTN_SIZE + 2.0
                } else {
                    ACTION_BTN_SIZE
                }))
                .pl(theme.spacing.s8)
                .pr(px(2.0))
                .when(*live_mode, |this| this.pb(px(3.0)))
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(mix(theme.line_strong, theme.red, 0.45))
                .bg(theme.surface)
                .child(bars)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_strong)
                        .whitespace_nowrap()
                        .child(timer),
                )
                .when(*live || *live_mode, |this| {
                    this.child(
                        div()
                            .px(px(4.0))
                            .py(px(1.0))
                            .rounded(theme.radii.sm)
                            .bg(theme.accent_soft)
                            .text_size(theme.font_sizes.fs_11)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.accent_text)
                            .whitespace_nowrap()
                            .child(t!("composer-voice-live")),
                    )
                })
                .when(*live_mode && *silence_progress > 0.01, |this| {
                    let frac = silence_progress.clamp(0.0, 1.0);
                    this.child(
                        div()
                            .absolute()
                            .bottom(px(1.5))
                            .left(px(4.0))
                            .right(px(4.0))
                            .h(px(2.0))
                            .rounded_full()
                            .bg(theme.line)
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(gpui::relative(frac))
                                    .bg(theme.accent),
                            ),
                    )
                })
                .child(
                    div()
                        .id(("composer-voice-cancel", entity_id))
                        .cursor_pointer()
                        .px(theme.spacing.s6)
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .rounded(theme.radii.sm)
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .whitespace_nowrap()
                        .hover(|s| s.bg(theme.hover).text_color(theme.fg))
                        .on_click(cx.listener(|_composer, _, _window, cx| {
                            cx.emit(ComposerEvent::VoiceCancel);
                        }))
                        .child(t!("composer-voice-cancel")),
                )
                .child(
                    div()
                        .id(("composer-voice-done", entity_id))
                        .cursor_pointer()
                        .px(theme.spacing.s8)
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .rounded(theme.radii.sm)
                        .bg(theme.accent)
                        .text_size(theme.font_sizes.fs_11)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.on_accent)
                        .whitespace_nowrap()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(|_composer, _, _window, cx| {
                            cx.emit(ComposerEvent::VoiceFinish);
                        }))
                        .child(t!("composer-voice-done")),
                )
                .into_any_element()
        }
        VoiceUiState::Transcribing { .. } => div()
            .id(("composer-voice-transcribing", entity_id))
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .h(px(ACTION_BTN_SIZE))
            .px(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .bg(theme.surface)
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_dim)
            .whitespace_nowrap()
            .child(mic_icon(theme.accent_text, px(12.0)))
            .child(t!("composer-voice-transcribing"))
            .into_any_element(),
    }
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
            let send_now = action_button_base("composer-send-now-btn", theme, cx)
                .px(theme.spacing.s8)
                .border(theme.borders.thin)
                .border_color(theme.line_strong)
                .bg(transparent_black())
                .text_color(theme.fg)
                .text_size(theme.font_sizes.fs_12)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover))
                .tooltip(Tooltip::build(
                    t!("composer-action-send-now"),
                    vec![SharedString::from(t!("composer-action-send-now-tooltip"))],
                    Some(SharedString::new_static("Ctrl+Enter")),
                ))
                .on_click(cx.listener(|composer, _, window, cx| {
                    composer.submit_now(window, cx);
                }))
                .child(t!("composer-action-send-now"));
            let queue = action_button_base("composer-queue-btn", theme, cx)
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
                .child(t!("composer-action-queue"));
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .flex_shrink_0()
                .child(send_now)
                .child(queue)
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
