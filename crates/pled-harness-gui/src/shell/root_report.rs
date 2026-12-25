//! Opening, previewing, and submitting anonymous bug reports and feedback from [`Shell`].

use gpui::{AppContext, Context, Window};
use pled_harness_i18n::t;
use pled_harness_types::{BugCategory, FeedbackCategory, Reply, ReportSource, Request, ToastLevel};

use super::report_dialog::{ReportDialog, ReportDialogEvent, ReportDialogKind};
use super::root::Shell;

impl Shell {
    /// Opens the anonymous bug-report dialog (or warns when attached to a remote host).
    pub(super) fn open_bug_report_dialog(
        &mut self,
        initial_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_report_dialog(ReportDialogKind::Bug, initial_text, window, cx);
    }

    /// Opens the anonymous feedback dialog (or warns when attached to a remote host).
    pub(super) fn open_feedback_dialog(
        &mut self,
        initial_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_report_dialog(ReportDialogKind::Feedback, initial_text, window, cx);
    }

    fn open_report_dialog(
        &mut self,
        kind: ReportDialogKind,
        initial_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.read(cx).remote().is_some() {
            self.app.update(cx, |app, cx| {
                app.show_toast(ToastLevel::Warn, &t!("shell-report-remote-unsupported"), cx);
            });
            return;
        }
        self.close_overlay(window, cx);
        let initial_desc = initial_text.clone().unwrap_or_default();
        let dialog = cx.new(|cx| ReportDialog::new(kind, initial_text, window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &ReportDialogEvent, window, cx| match event {
                ReportDialogEvent::Cancel => this.close_report_dialog(window, cx),
                ReportDialogEvent::RefreshPreview {
                    category,
                    title,
                    description,
                    include_diagnostics,
                } => {
                    this.fetch_bug_report_preview(
                        *category,
                        title.clone(),
                        description.clone(),
                        *include_diagnostics,
                        window,
                        cx,
                    );
                }
                ReportDialogEvent::SubmitBug {
                    category,
                    title,
                    description,
                    include_diagnostics,
                } => {
                    this.submit_bug_report(
                        *category,
                        title.clone(),
                        description.clone(),
                        *include_diagnostics,
                        window,
                        cx,
                    );
                }
                ReportDialogEvent::SubmitFeedback { category, message } => {
                    this.submit_feedback(*category, message.clone(), window, cx);
                }
            },
        );
        self.report_dialog = Some(dialog);
        self.report_dialog_sub = Some(sub);
        if kind == ReportDialogKind::Bug {
            self.fetch_bug_report_preview(
                BugCategory::default(),
                String::new(),
                initial_desc,
                true,
                window,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn close_report_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.report_dialog = None;
        self.report_dialog_sub = None;
        if self.active_view == super::layout::ActiveView::Chat && self.first_run.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn fetch_bug_report_preview(
        &mut self,
        category: BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = {
            let app = self.app.read(cx);
            let session = app.core.session.meta.as_ref().map(|m| m.id.clone());
            app.request_daemon(Request::PreviewBugReport {
                session,
                source: ReportSource::SlashCommand,
                category,
                title,
                description,
                include_diagnostics,
            })
        };
        let Some(rx) = rx else {
            if let Some(dialog) = &self.report_dialog {
                dialog.update(cx, |d, cx| {
                    d.set_preview_error(t!("shell-report-daemon-unavailable"), cx);
                });
            }
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |this, _window, cx| {
                let Some(dialog) = &this.report_dialog else {
                    return;
                };
                match res {
                    Ok(Ok(Reply::BugReportPreview(preview))) => {
                        dialog.update(cx, |d, cx| d.set_preview(*preview, cx));
                    }
                    Ok(Ok(Reply::Error { message })) => {
                        dialog.update(cx, |d, cx| d.set_preview_error(message, cx));
                    }
                    Ok(Err(err)) => {
                        dialog.update(cx, |d, cx| d.set_preview_error(err, cx));
                    }
                    Err(_) => {
                        dialog.update(cx, |d, cx| {
                            d.set_preview_error(t!("shell-report-daemon-unavailable"), cx);
                        });
                    }
                    Ok(Ok(other)) => {
                        dialog.update(cx, |d, cx| {
                            d.set_preview_error(format!("unexpected reply: {other:?}"), cx);
                        });
                    }
                }
            });
        })
        .detach();
    }

    fn submit_bug_report(
        &mut self,
        category: BugCategory,
        title: String,
        description: String,
        include_diagnostics: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let req = {
            let app = self.app.read(cx);
            let session = app.core.session.meta.as_ref().map(|m| m.id.clone());
            Request::SubmitBugReport {
                session,
                source: ReportSource::SlashCommand,
                category,
                title,
                description,
                include_diagnostics,
            }
        };
        self.send_report_request(req, window, cx);
    }

    fn submit_feedback(
        &mut self,
        category: FeedbackCategory,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let req = {
            let app = self.app.read(cx);
            let session = app.core.session.meta.as_ref().map(|m| m.id.clone());
            Request::SubmitFeedback {
                session,
                source: ReportSource::SlashCommand,
                category,
                message,
            }
        };
        self.send_report_request(req, window, cx);
    }

    fn send_report_request(&mut self, req: Request, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rx) = self.app.read(cx).request_daemon(req) else {
            if let Some(dialog) = &self.report_dialog {
                dialog.update(cx, |d, cx| {
                    d.set_error(t!("shell-report-daemon-unavailable"), cx);
                });
            }
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(Ok(Reply::ReportSubmitted { id })) => {
                    this.close_report_dialog(window, cx);
                    this.app.update(cx, |app, cx| {
                        app.show_toast(
                            ToastLevel::Info,
                            &t!("shell-report-submitted", id = id),
                            cx,
                        );
                    });
                }
                Ok(Ok(Reply::Error { message })) => {
                    if let Some(dialog) = &this.report_dialog {
                        dialog.update(cx, |d, cx| d.set_error(message, cx));
                    }
                }
                Ok(Err(err)) => {
                    if let Some(dialog) = &this.report_dialog {
                        dialog.update(cx, |d, cx| d.set_error(err, cx));
                    }
                }
                Err(_) => {
                    if let Some(dialog) = &this.report_dialog {
                        dialog.update(cx, |d, cx| {
                            d.set_error(t!("shell-report-daemon-unavailable"), cx);
                        });
                    }
                }
                Ok(Ok(other)) => {
                    if let Some(dialog) = &this.report_dialog {
                        dialog.update(cx, |d, cx| {
                            d.set_error(format!("unexpected reply: {other:?}"), cx);
                        });
                    }
                }
            });
        })
        .detach();
    }
}
