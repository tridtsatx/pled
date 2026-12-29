//! Modal dialog for anonymous, privacy-checked bug reports (`/bug`) and feedback (`/feedback`).

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, Render, ScrollHandle, Window, deferred, div, px,
};
use pled_harness_i18n::{key, t};
use pled_harness_types::{
    BugCategory, BugReportPreview, FeedbackCategory, REPORT_BODY_MAX_CHARS, REPORT_TITLE_MAX_CHARS,
};

use crate::icons::{check_icon, refresh_icon, x_icon};
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::widgets::scrollbar::contain_scroll;
use crate::widgets::{Button, ErrorText, IconButton, Scrollbar, Switch, TextInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportDialogKind {
    Bug,
    Feedback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportDialogEvent {
    Cancel,
    RefreshPreview {
        category: BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
    },
    SubmitBug {
        category: BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
    },
    SubmitFeedback {
        category: FeedbackCategory,
        message: String,
    },
}

pub struct ReportDialog {
    kind: ReportDialogKind,
    bug_category: BugCategory,
    feedback_category: FeedbackCategory,
    title_input: Entity<InlineInput>,
    body_input: Entity<TextInput>,
    include_diagnostics: bool,
    preview_open: bool,
    preview_loading: bool,
    preview: Option<BugReportPreview>,
    preview_error: Option<String>,
    error: Option<String>,
    busy: bool,
    card_scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<ReportDialogEvent> for ReportDialog {}

impl Focusable for ReportDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ReportDialog {
    pub fn new(
        kind: ReportDialogKind,
        initial_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let weak_title = cx.weak_entity();
        let weak_title_cancel = weak_title.clone();
        let title_input = cx.new(|cx| {
            InlineInput::localized(key!("shell-report-title-placeholder"), cx)
                .max_chars(REPORT_TITLE_MAX_CHARS)
                .on_change(move |_, _, cx| {
                    if let Some(dialog) = weak_title.upgrade() {
                        dialog.update(cx, |this, cx| {
                            this.error = None;
                            if this.preview.as_ref().is_some_and(|p| !p.privacy.passed) {
                                this.preview = None;
                            }
                            this.preview_error = None;
                            cx.notify();
                        });
                    }
                })
                .on_cancel(move |_, cx| {
                    if let Some(dialog) = weak_title_cancel.upgrade() {
                        dialog.update(cx, |_, cx| cx.emit(ReportDialogEvent::Cancel));
                    }
                })
        });

        let body_placeholder = match kind {
            ReportDialogKind::Bug => t!("shell-report-desc-placeholder"),
            ReportDialogKind::Feedback => t!("shell-report-msg-placeholder"),
        };
        let (min_h, max_h) = match kind {
            ReportDialogKind::Bug => (px(88.0), px(180.0)),
            ReportDialogKind::Feedback => (px(110.0), px(220.0)),
        };
        let weak_body = cx.weak_entity();
        let weak_body_cancel = weak_body.clone();
        let body_input = cx.new(|cx| {
            let mut input = TextInput::multi_line(body_placeholder, cx)
                .max_chars(REPORT_BODY_MAX_CHARS)
                .min_height(min_h)
                .max_height(max_h)
                .on_change(move |_, _, cx| {
                    if let Some(dialog) = weak_body.upgrade() {
                        dialog.update(cx, |this, cx| {
                            this.error = None;
                            if this.preview.as_ref().is_some_and(|p| !p.privacy.passed) {
                                this.preview = None;
                            }
                            this.preview_error = None;
                            cx.notify();
                        });
                    }
                })
                .on_cancel(move |_, cx| {
                    if let Some(dialog) = weak_body_cancel.upgrade() {
                        dialog.update(cx, |_, cx| cx.emit(ReportDialogEvent::Cancel));
                    }
                });
            if let Some(text) = initial_text
                && !text.is_empty()
            {
                input.set_text(text, Some(window));
            }
            input
        });

        match kind {
            ReportDialogKind::Bug => title_input.focus_handle(cx).focus(window, cx),
            ReportDialogKind::Feedback => body_input.focus_handle(cx).focus(window, cx),
        }

        Self {
            kind,
            bug_category: BugCategory::default(),
            feedback_category: FeedbackCategory::default(),
            title_input,
            body_input,
            include_diagnostics: true,
            preview_open: false,
            preview_loading: kind == ReportDialogKind::Bug,
            preview: None,
            preview_error: None,
            error: None,
            busy: false,
            card_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            focus_handle,
        }
    }

    pub fn set_preview(&mut self, preview: BugReportPreview, cx: &mut Context<Self>) {
        self.preview_loading = false;
        self.preview_error = None;
        self.preview = Some(preview);
        cx.notify();
    }

    pub fn set_preview_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.preview_loading = false;
        self.preview_error = Some(message);
        cx.notify();
    }

    pub fn set_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn emit_refresh_preview(&mut self, cx: &mut Context<Self>) {
        if self.kind != ReportDialogKind::Bug {
            return;
        }
        self.preview_loading = true;
        self.preview_error = None;
        cx.emit(ReportDialogEvent::RefreshPreview {
            category: self.bug_category,
            title: self.title_input.read(cx).text().to_owned(),
            description: self.body_input.read(cx).text().to_owned(),
            include_diagnostics: self.include_diagnostics,
        });
        cx.notify();
    }

    fn can_submit(&self, cx: &App) -> bool {
        if self.busy {
            return false;
        }
        let body_ok = !self.body_input.read(cx).text().trim().is_empty();
        match self.kind {
            ReportDialogKind::Bug => {
                let title_ok = !self.title_input.read(cx).text().trim().is_empty();
                let privacy_ok = self.preview.as_ref().is_none_or(|p| p.privacy.passed);
                title_ok && body_ok && privacy_ok
            }
            ReportDialogKind::Feedback => body_ok,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        self.busy = true;
        self.error = None;
        match self.kind {
            ReportDialogKind::Bug => cx.emit(ReportDialogEvent::SubmitBug {
                category: self.bug_category,
                title: self.title_input.read(cx).text().to_owned(),
                description: self.body_input.read(cx).text().to_owned(),
                include_diagnostics: self.include_diagnostics,
            }),
            ReportDialogKind::Feedback => cx.emit(ReportDialogEvent::SubmitFeedback {
                category: self.feedback_category,
                message: self.body_input.read(cx).text().to_owned(),
            }),
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            cx.emit(ReportDialogEvent::Cancel);
            cx.stop_propagation();
        }
    }

    fn render_category_chips(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        let mut row = div().flex().flex_row().flex_wrap().gap(theme.spacing.s6);
        match self.kind {
            ReportDialogKind::Bug => {
                for cat in BugCategory::ALL {
                    let active = self.bug_category == cat;
                    row = row.child(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "report-bug-cat-{}",
                                cat.as_str()
                            )))
                            .px(theme.spacing.s8)
                            .py(px(3.0))
                            .rounded(theme.radii.sm)
                            .border(theme.borders.thin)
                            .border_color(if active { theme.accent } else { theme.line })
                            .bg(if active {
                                theme.accent
                            } else {
                                theme.surface_2
                            })
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(if active {
                                theme.on_accent
                            } else {
                                theme.fg_dim
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.bug_category = cat;
                                this.emit_refresh_preview(cx);
                            }))
                            .child(bug_category_label(cat)),
                    );
                }
            }
            ReportDialogKind::Feedback => {
                for cat in FeedbackCategory::ALL {
                    let active = self.feedback_category == cat;
                    row = row.child(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "report-fb-cat-{}",
                                cat.as_str()
                            )))
                            .px(theme.spacing.s8)
                            .py(px(3.0))
                            .rounded(theme.radii.sm)
                            .border(theme.borders.thin)
                            .border_color(if active { theme.accent } else { theme.line })
                            .bg(if active {
                                theme.accent
                            } else {
                                theme.surface_2
                            })
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(if active {
                                theme.on_accent
                            } else {
                                theme.fg_dim
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.feedback_category = cat;
                                cx.notify();
                            }))
                            .child(feedback_category_label(cat)),
                    );
                }
            }
        }
        row
    }

    fn render_privacy_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let weak_toggle = cx.weak_entity();
        let badge = if self.preview_loading {
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(t!("shell-report-privacy-pending"))
        } else if let Some(err) = &self.preview_error {
            div()
                .w_full()
                .min_w_0()
                .px(theme.spacing.s8)
                .py(theme.spacing.s4)
                .rounded(theme.radii.sm)
                .bg(theme.red_soft)
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.red)
                .child(t!("shell-report-privacy-blocked", reason = err.clone()))
        } else if let Some(preview) = &self.preview {
            let p = &preview.privacy;
            if p.passed {
                div()
                    .w_full()
                    .min_w_0()
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s4)
                    .rounded(theme.radii.sm)
                    .bg(theme.green_soft)
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(theme.spacing.s6)
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.green)
                    .child(
                        div()
                            .flex_shrink_0()
                            .pt(px(2.0))
                            .child(check_icon(theme.green, px(12.0))),
                    )
                    .child(div().flex_1().min_w_0().child(t!(
                        "shell-report-privacy-passed",
                        bytes = p.checked_bytes,
                        kept = p.scrubbed_log_lines,
                        dropped = p.dropped_log_lines,
                    )))
            } else {
                div()
                    .w_full()
                    .min_w_0()
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s4)
                    .rounded(theme.radii.sm)
                    .bg(theme.red_soft)
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.red)
                    .child(t!(
                        "shell-report-privacy-blocked",
                        reason = p.violation.clone().unwrap_or_default(),
                    ))
            }
        } else {
            div()
        };

        let toggle_label = if self.preview_open {
            t!("shell-report-preview-hide")
        } else {
            t!("shell-report-preview-show")
        };

        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .child(
                Switch::new(("report-diag-switch", entity_id), self.include_diagnostics)
                    .label(t!("shell-report-include-diag"))
                    .on_change(move |checked, _, cx| {
                        if let Some(dialog) = weak_toggle.upgrade() {
                            dialog.update(cx, |this, cx| {
                                this.include_diagnostics = checked;
                                this.emit_refresh_preview(cx);
                            });
                        }
                    }),
            )
            .child(badge)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id(("report-preview-toggle", entity_id))
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.accent_text)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview_open = !this.preview_open;
                                if this.preview_open {
                                    this.emit_refresh_preview(cx);
                                } else {
                                    cx.notify();
                                }
                            }))
                            .child(toggle_label),
                    )
                    .child(
                        IconButton::new(
                            ("report-preview-refresh", entity_id),
                            refresh_icon(theme.fg_dim, px(13.0)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.emit_refresh_preview(cx))),
                    ),
            )
            .when(self.preview_open, |this| {
                let text = self
                    .preview
                    .as_ref()
                    .map(|p| p.payload_json.clone())
                    .unwrap_or_else(|| t!("shell-report-preview-empty"));
                this.child(
                    div()
                        .relative()
                        .w_full()
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .id(("report-preview-scroll", entity_id))
                                .w_full()
                                .max_h(px(180.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.preview_scroll)
                                .on_scroll(contain_scroll(self.preview_scroll.clone()))
                                .p(theme.spacing.s8)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(text),
                        )
                        .child(Scrollbar::vertical(
                            ("report-preview-bar", entity_id),
                            self.preview_scroll.clone(),
                        )),
                )
            })
    }
}

impl Render for ReportDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let can_submit = self.can_submit(cx);
        let (title, subtitle, body_label, submit_label) = match self.kind {
            ReportDialogKind::Bug => (
                t!("shell-report-bug-title"),
                t!("shell-report-bug-subtitle"),
                t!("shell-report-desc-label"),
                if self.busy {
                    t!("shell-report-submitting")
                } else {
                    t!("shell-report-submit")
                },
            ),
            ReportDialogKind::Feedback => (
                t!("shell-report-feedback-title"),
                t!("shell-report-feedback-subtitle"),
                t!("shell-report-msg-label"),
                if self.busy {
                    t!("shell-report-submitting")
                } else {
                    t!("shell-report-submit")
                },
            ),
        };

        let bordered_body = div()
            .p(theme.spacing.s8)
            .rounded(theme.radii.sm)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.bg)
            .child(self.body_input.clone());

        deferred(
            div()
                .id(("report-dialog-scrim", entity_id))
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::handle_key_down))
                .absolute()
                .inset_0()
                .occlude()
                .bg(theme.scrim)
                .p(theme.spacing.s16)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.emit(ReportDialogEvent::Cancel)),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .max_w(px(520.0))
                        .max_h(px(640.0))
                        .rounded(theme.radii.md)
                        .border(theme.borders.thin)
                        .border_color(theme.line_strong)
                        .bg(theme.surface)
                        .shadow(vec![theme.shadow_modal.clone()])
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id(("report-dialog-card", entity_id))
                                .w_full()
                                .max_h(px(640.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.card_scroll)
                                .child(
                                    div()
                                        .w_full()
                                        .p(theme.spacing.s16)
                                        .flex()
                                        .flex_col()
                                        .gap(theme.spacing.s12)
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(theme.font_sizes.fs_14)
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.fg_strong)
                                                        .child(title),
                                                )
                                                .child(
                                                    IconButton::new(
                                                        ("report-dialog-close", entity_id),
                                                        x_icon(theme.fg_dim, px(14.0)),
                                                    )
                                                    .on_click(cx.listener(|_, _, _, cx| {
                                                        cx.emit(ReportDialogEvent::Cancel);
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme.font_sizes.fs_12)
                                                .text_color(theme.fg_dim)
                                                .child(subtitle),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(theme.spacing.s6)
                                                .child(field_label(
                                                    t!("shell-report-category-label"),
                                                    &theme,
                                                ))
                                                .child(self.render_category_chips(cx)),
                                        )
                                        .when(self.kind == ReportDialogKind::Bug, |this| {
                                            this.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(theme.spacing.s6)
                                                    .child(field_label(
                                                        t!("shell-report-title-label"),
                                                        &theme,
                                                    ))
                                                    .child(self.title_input.clone()),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(theme.spacing.s6)
                                                .child(field_label(body_label, &theme))
                                                .child(bordered_body),
                                        )
                                        .when(self.kind == ReportDialogKind::Bug, |this| {
                                            this.child(self.render_privacy_section(cx))
                                        })
                                        .when(self.kind == ReportDialogKind::Feedback, |this| {
                                            this.child(
                                                div()
                                                    .text_size(theme.font_sizes.fs_11)
                                                    .text_color(theme.fg_dim)
                                                    .child(t!("shell-report-feedback-note")),
                                            )
                                        })
                                        .when_some(self.error.clone(), |this, err| {
                                            this.child(
                                                ErrorText::new(
                                                    ("report-dialog-err", entity_id),
                                                    &err,
                                                )
                                                .color(theme.red)
                                                .text_size(theme.font_sizes.fs_12),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .justify_end()
                                                .gap(theme.spacing.s6)
                                                .child(
                                                    Button::new(
                                                        ("report-dialog-cancel", entity_id),
                                                        t!("shell-menu-cancel"),
                                                    )
                                                    .ghost()
                                                    .small()
                                                    .on_click(cx.listener(|_, _, _, cx| {
                                                        cx.emit(ReportDialogEvent::Cancel);
                                                    })),
                                                )
                                                .child(
                                                    Button::new(
                                                        ("report-dialog-submit", entity_id),
                                                        submit_label,
                                                    )
                                                    .primary()
                                                    .small()
                                                    .disabled(!can_submit)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.submit(cx);
                                                    })),
                                                ),
                                        ),
                                ),
                        )
                        .child(Scrollbar::vertical(
                            ("report-dialog-bar", entity_id),
                            self.card_scroll.clone(),
                        )),
                ),
        )
        .with_priority(15)
    }
}

fn field_label(text: String, theme: &crate::theme::Theme) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_11)
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.fg_dim)
        .child(text)
}

fn bug_category_label(cat: BugCategory) -> String {
    match cat {
        BugCategory::General => t!("shell-report-cat-general"),
        BugCategory::Crash => t!("shell-report-cat-crash"),
        BugCategory::Ui => t!("shell-report-cat-ui"),
        BugCategory::Tools => t!("shell-report-cat-tools"),
        BugCategory::Provider => t!("shell-report-cat-provider"),
        BugCategory::Remote => t!("shell-report-cat-remote"),
        BugCategory::Performance => t!("shell-report-cat-performance"),
        BugCategory::Other => t!("shell-report-cat-other"),
    }
}

fn feedback_category_label(cat: FeedbackCategory) -> String {
    match cat {
        FeedbackCategory::Feature => t!("shell-report-fb-cat-feature"),
        FeedbackCategory::Improvement => t!("shell-report-fb-cat-improvement"),
        FeedbackCategory::Ux => t!("shell-report-fb-cat-ux"),
        FeedbackCategory::Performance => t!("shell-report-fb-cat-performance"),
        FeedbackCategory::Other => t!("shell-report-fb-cat-other"),
    }
}
