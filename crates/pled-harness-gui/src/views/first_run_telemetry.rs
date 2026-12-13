//! The optional "Help improve Pled Harness" row of the first-run screen: one sentence, a switch
//! (off by default) and a "What is sent" list. It never gates finishing onboarding.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};
use pled_harness_i18n::{key, t, tr};

use crate::theme::Theme;
use crate::widgets::{Button, Switch};

use super::first_run::{FirstRunEvent, FirstRunView};
use super::first_run_steps::render_step_row;

const TELEMETRY_FIELD_KEYS: [&str; 8] = [
    key!("settings-first-run-telemetry-field-models"),
    key!("settings-first-run-telemetry-field-tools"),
    key!("settings-first-run-telemetry-field-bash"),
    key!("settings-first-run-telemetry-field-errors"),
    key!("settings-first-run-telemetry-field-crashes"),
    key!("settings-first-run-telemetry-field-system"),
    key!("settings-first-run-telemetry-field-version"),
    key!("settings-first-run-telemetry-field-frontends"),
];

pub(super) fn render_telemetry_step(
    view: &mut FirstRunView,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> AnyElement {
    let enabled = view.input.telemetry_enabled;
    let open = view.telemetry_details_open;

    let title = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(theme.spacing.s6)
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("settings-first-run-telemetry-title")),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("settings-first-run-telemetry-optional-hint")),
        )
        .into_any_element();

    let weak = cx.weak_entity();
    let switch = Switch::new("fr-telemetry-switch", enabled)
        .label(t!("settings-first-run-telemetry-switch-label"))
        .on_change(move |next, _window, cx| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |this, cx| {
                    this.input.telemetry_enabled = next;
                    cx.emit(FirstRunEvent::SetTelemetry(next));
                    cx.notify();
                });
            }
        });

    let heartbeat_switch = Switch::new("fr-heartbeat-switch", view.input.heartbeat_enabled)
        .label(t!("settings-first-run-heartbeat-switch-label"))
        .on_change({
            let weak = cx.weak_entity();
            move |next, _window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        this.input.heartbeat_enabled = next;
                        cx.emit(FirstRunEvent::SetHeartbeat(next));
                        cx.notify();
                    });
                }
            }
        });

    let details = open.then(|| {
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .children(
                TELEMETRY_FIELD_KEYS
                    .into_iter()
                    .map(|field_key| format!("•  {}", tr(field_key))),
            )
            .child(t!("settings-first-run-telemetry-details-hint"))
    });

    let report_link = view.input.telemetry_page_url().map(|url| {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.s4)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(url.to_owned()),
            )
            .child(
                Button::new(
                    "fr-telemetry-open-page",
                    t!("settings-first-run-telemetry-open-page"),
                )
                .small()
                .on_click(cx.listener(|this, _, _window, cx| {
                    if let Some(url) = this.input.telemetry_page_url() {
                        cx.open_url(url);
                    }
                })),
            )
    });

    let body = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme.spacing.s8)
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(t!("settings-first-run-telemetry-blurb")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s12)
                .child(switch)
                .child(
                    Button::new(
                        "fr-telemetry-details",
                        if open {
                            t!("settings-first-run-telemetry-details-hide-button")
                        } else {
                            t!("settings-first-run-telemetry-details-show-button")
                        },
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.telemetry_details_open = !this.telemetry_details_open;
                        cx.notify();
                    })),
                ),
        )
        .children(details)
        .children(report_link)
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(theme.spacing.s4)
                .child(heartbeat_switch)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("settings-first-run-heartbeat-blurb")),
                ),
        )
        .into_any_element();

    render_step_row(enabled, false, true, title, body, theme)
}
