//! Interactive GPUI card for pending tool permission requests.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Render, SharedString,
    Window, div,
};
use pled_harness_i18n::t;
use pled_harness_types::{
    ExplainLevel, PermissionDecision, PermissionId, PermissionRequest, REASON_MAX_CHARS,
};

use crate::theme::{ActiveTheme as _, mix};
use crate::widgets::{Button, Chip, ChipTone};

use super::inline_input::InlineInput;
use super::logic::{
    ExplainState, PermissionKeyAction, RiskTone, cap_deny_reason, is_edit_tool, map_permission_key,
    permission_options, risk_chip_label, risk_tone_for_request,
};
use super::permission_render::{
    button_variant_for_option, header_icon, render_explain_box, render_permission_body,
    render_resolved_permission,
};

/// Key context attached to [`PermissionCard`] so composer keybindings do not fire.
pub const PERMISSION_KEY_CONTEXT: &str = "PermissionCard";

/// Callback invoked when the user chooses a permission decision (with optional deny reason).
pub type PermissionDecisionCallback =
    Rc<dyn Fn(PermissionId, PermissionDecision, Option<String>, &mut Window, &mut App)>;

/// Callback invoked when the user asks the daemon to explain the pending permission.
pub type PermissionExplainCallback = Rc<dyn Fn(PermissionId, &mut Window, &mut App)>;

/// Card presenting a single [`PermissionRequest`] with risk tone, command/diff preview,
/// scope buttons, inline deny-with-note input, and detached explanation support.
pub struct PermissionCard {
    request: PermissionRequest,
    focus_handle: FocusHandle,
    note_input: Entity<InlineInput>,
    note_open: bool,
    explain: ExplainState,
    resolved: Option<(PermissionDecision, Option<String>)>,
    on_decision: Option<PermissionDecisionCallback>,
    on_explain: Option<PermissionExplainCallback>,
}

impl PermissionCard {
    /// Creates a permission card for `request` and grabs focus immediately.
    pub fn new(request: PermissionRequest, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let weak = cx.weak_entity();
        let weak_cancel = weak.clone();

        let note_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-permission-note-placeholder"),
                cx,
            )
            .max_chars(REASON_MAX_CHARS)
            .on_submit(move |text, window, cx| {
                if let Some(entity) = weak.upgrade() {
                    let reason = cap_deny_reason(text);
                    entity.update(cx, |this, cx| {
                        this.emit_decision(PermissionDecision::Deny, reason, window, cx);
                    });
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.close_note(window, cx);
                    });
                }
            })
        });

        window.focus(&focus_handle, cx);

        Self {
            request,
            focus_handle,
            note_input,
            note_open: false,
            explain: ExplainState::Idle,
            resolved: None,
            on_decision: None,
            on_explain: None,
        }
    }

    /// Registers the decision callback receiving `(permission_id, decision, reason)`.
    pub fn on_decision(
        mut self,
        handler: impl Fn(PermissionId, PermissionDecision, Option<String>, &mut Window, &mut App)
        + 'static,
    ) -> Self {
        self.on_decision = Some(Rc::new(handler));
        self
    }

    /// Registers the callback invoked when the user requests `Request::ExplainPermission`.
    pub fn on_explain(
        mut self,
        handler: impl Fn(PermissionId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_explain = Some(Rc::new(handler));
        self
    }

    /// Replaces the displayed request, resets local note/explain state, and grabs focus.
    pub fn set_request(
        &mut self,
        request: PermissionRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request = request;
        self.note_open = false;
        self.explain = ExplainState::Idle;
        self.resolved = None;
        self.note_input
            .update(cx, |input, cx| input.clear(window, cx));
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Marks the explanation request as in flight (e.g. if triggered externally).
    pub fn set_explain_requested(&mut self, cx: &mut Context<Self>) {
        if matches!(self.explain, ExplainState::Idle) {
            self.explain = ExplainState::Requested;
            cx.notify();
        }
    }

    /// Displays a landed `Event::PermissionExplained` payload inside the card.
    pub fn set_explanation(
        &mut self,
        text: impl Into<String>,
        level: Option<ExplainLevel>,
        cx: &mut Context<Self>,
    ) {
        self.explain = ExplainState::Done {
            text: text.into(),
            level,
        };
        cx.notify();
    }

    /// Clears any pending or completed explanation back to idle.
    pub fn clear_explanation(&mut self, cx: &mut Context<Self>) {
        self.explain = ExplainState::Idle;
        cx.notify();
    }

    /// Focuses this card (or its inline note field if currently open).
    pub fn focus_card(&self, window: &mut Window, cx: &mut App) {
        if self.note_open {
            self.note_input.focus_handle(cx).focus(window, cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// Returns the underlying [`PermissionRequest`].
    pub fn request(&self) -> &PermissionRequest {
        &self.request
    }

    fn emit_decision(
        &mut self,
        decision: PermissionDecision,
        reason: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resolved.is_some() {
            return;
        }
        let clean_reason = reason.and_then(|r| cap_deny_reason(&r));
        self.resolved = Some((decision, clean_reason.clone()));
        self.note_open = false;
        let id = self.request.id.clone();
        if let Some(callback) = self.on_decision.clone() {
            callback(id, decision, clean_reason, window, cx);
        }
        cx.notify();
    }

    fn open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolved.is_some() {
            return;
        }
        self.note_open = true;
        self.note_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note_open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn request_explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolved.is_some() || !matches!(self.explain, ExplainState::Idle) {
            return;
        }
        self.explain = ExplainState::Requested;
        let id = self.request.id.clone();
        if let Some(callback) = self.on_explain.clone() {
            callback(id, window, cx);
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resolved.is_some() {
            return;
        }
        if self.note_open {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                self.note_open = false;
                self.note_input
                    .update(cx, |input, cx| input.clear(window, cx));
                window.focus(&self.focus_handle, cx);
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        let ks = &event.keystroke;
        let ctrl_or_alt_or_cmd = ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform;
        let options = permission_options(&self.request);
        match map_permission_key(
            &ks.key,
            ks.key_char.as_deref(),
            ks.modifiers.shift,
            ctrl_or_alt_or_cmd,
            &options,
        ) {
            PermissionKeyAction::Decide(decision) => {
                // If the user tabbed onto a specific action button, let Enter activate that button.
                if ks.key.eq_ignore_ascii_case("enter") && !self.focus_handle.is_focused(window) {
                    return;
                }
                self.emit_decision(decision, None, window, cx);
                cx.stop_propagation();
            }
            PermissionKeyAction::OpenNote => {
                self.open_note(window, cx);
                cx.stop_propagation();
            }
            PermissionKeyAction::Explain => {
                self.request_explain(window, cx);
                cx.stop_propagation();
            }
            PermissionKeyAction::None => {}
        }
    }
}

impl Focusable for PermissionCard {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PermissionCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        if let Some((decision, reason)) = &self.resolved {
            return render_resolved_permission(&self.request, *decision, reason.as_deref(), theme);
        }

        let tone = risk_tone_for_request(self.request.risk);
        let edit = is_edit_tool(&self.request.tool);
        let body = super::logic::parse_permission_body(&self.request);
        let options = permission_options(&self.request);

        let border_color = match tone {
            RiskTone::Safe => theme.line_strong,
            RiskTone::Caution => mix(theme.line_strong, theme.yellow, 0.45),
            RiskTone::Dangerous => mix(theme.line_strong, theme.red, 0.60),
        };
        let header_bg = match tone {
            RiskTone::Safe => theme.surface,
            RiskTone::Caution => theme.yellow_soft,
            RiskTone::Dangerous => theme.red_soft,
        };
        let risk_chip_tone = match tone {
            RiskTone::Safe => ChipTone::Green,
            RiskTone::Caution => ChipTone::Yellow,
            RiskTone::Dangerous => ChipTone::Red,
        };

        let is_card_focused = self.focus_handle.contains_focused(window, cx);
        let focus_shadow = theme.focus_ring_shadow();
        let body_element = render_permission_body(&self.request, body, theme);
        let explain_element = render_explain_box(&self.explain, theme);

        let actions_row = if self.note_open {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .p(theme.spacing.s12)
                .child(div().flex_1().min_w_0().child(self.note_input.clone()))
                .child(
                    Button::new("perm-note-send", t!("overlay-permission-note-send"))
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            let raw = this.note_input.read(cx).text().to_owned();
                            let reason = cap_deny_reason(&raw);
                            this.emit_decision(PermissionDecision::Deny, reason, window, cx);
                        })),
                )
                .child(
                    Button::new("perm-note-back", t!("overlay-permission-note-back"))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_note(window, cx);
                        })),
                )
                .into_any_element()
        } else {
            let max_digit = options.last().map(|o| o.key_digit).unwrap_or(1);
            let explain_disabled = !matches!(self.explain, ExplainState::Idle);
            let note_label = if edit {
                t!("overlay-permission-note-open-reject")
            } else {
                t!("overlay-permission-note-open-deny")
            };

            let option_buttons = options.iter().enumerate().map(|(ix, opt)| {
                let variant = button_variant_for_option(tone, opt);
                let kbd_label = opt
                    .shortcut_hint
                    .map(SharedString::new_static)
                    .unwrap_or_else(|| SharedString::from(format!("{}", opt.key_digit)));
                let decision = opt.decision;
                Button::new(("perm-opt", ix), opt.label.clone())
                    .variant(variant)
                    .active(tone == RiskTone::Dangerous && opt.is_default)
                    .kbd(kbd_label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.emit_decision(decision, None, window, cx);
                    }))
            });

            let footer_text = if tone == RiskTone::Dangerous {
                t!("overlay-permission-footer-dangerous")
            } else {
                t!("overlay-permission-footer-hints", max = max_digit)
            };

            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .p(theme.spacing.s12)
                        .children(option_buttons)
                        .child(
                            Button::new("perm-note-open", note_label)
                                .ghost()
                                .kbd("N")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_note(window, cx);
                                })),
                        )
                        .child(
                            Button::new("perm-explain", t!("overlay-permission-explain"))
                                .ghost()
                                .kbd("E")
                                .disabled(explain_disabled)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.request_explain(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .px(theme.spacing.s12)
                        .pb(theme.spacing.s12)
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(footer_text),
                )
                .into_any_element()
        };

        let requested_by = t!(
            "overlay-permission-requested-by",
            agent = &self.request.agent_name
        );

        div()
            .id(("permission-card", cx.entity_id()))
            .key_context(PERMISSION_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .w_full()
            .max_h(crate::frame::size(window, cx).height - gpui::px(16.0))
            .rounded(theme.radii.md)
            .border(theme.borders.thin)
            .border_color(border_color)
            .bg(theme.surface)
            .overflow_hidden()
            .when(is_card_focused, |this| this.shadow(vec![focus_shadow]))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(theme.spacing.s8)
                    .gap_y(theme.spacing.s4)
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .bg(header_bg)
                    .border_b(theme.borders.thin)
                    .border_color(theme.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w(gpui::px(140.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .child(header_icon(tone, edit, theme))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme.font_sizes.fs_13)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(self.request.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme.font_sizes.fs_12)
                                    .text_color(theme.fg_dim)
                                    .child(requested_by),
                            )
                            .child(
                                Chip::new(risk_chip_label(self.request.risk)).tone(risk_chip_tone),
                            ),
                    ),
            )
            .child(
                div()
                    .id(("permission-card-body", cx.entity_id()))
                    .min_h_0()
                    .flex_shrink(1.0)
                    .overflow_y_scroll()
                    .child(body_element)
                    .children(explain_element),
            )
            .child(div().flex_shrink_0().child(actions_row))
            .into_any_element()
    }
}
