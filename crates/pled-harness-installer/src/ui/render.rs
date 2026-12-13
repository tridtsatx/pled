//! How the window looks in each stage.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, Window, div, px};
use pled_harness_i18n::t;

use super::style::{self, Kind, button, checkbox, label, mono};
use super::view::{Busy, SetupView, Stage};
use crate::job;
use crate::plan::{Mode, PRODUCT, mib};

impl Render for SetupView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pled-setup")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .p(px(24.0))
            .bg(style::bg())
            .text_color(style::fg())
            .font_family(style::UI_FONT)
            .child(self.header())
            .child(self.dir_row(cx))
            .child(self.options(cx))
            .child(div().flex_1())
            .child(self.status(cx))
            .child(self.footer(cx))
    }
}

impl SetupView {
    fn header(&self) -> AnyElement {
        let (title, detail) = match self.mode {
            Mode::Install => {
                let title = match &self.release {
                    Some(release) => t!(
                        "installer-title-install",
                        version = release.version.as_str()
                    ),
                    None => PRODUCT.to_string(),
                };
                let size = self
                    .release
                    .as_ref()
                    .and_then(|release| release.size)
                    .map(mib)
                    .unwrap_or_default();
                // The build picked: the CPU's, or the baseline one while no AVX2 build is out.
                let variant = self
                    .release
                    .as_ref()
                    .map_or(self.variant, |release| release.variant.as_str());
                let detail = [variant.to_string(), size, self.base().to_string()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                (title, detail)
            }
            Mode::Uninstall => (
                t!("installer-title-uninstall"),
                t!("installer-uninstall-intro"),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                mono(t!("installer-brand"))
                    .text_size(px(11.0))
                    .text_color(style::fg_faint()),
            )
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(style::fg_strong())
                    .child(title),
            )
            .child(mono(detail).text_color(style::fg_dim()))
            .into_any_element()
    }

    fn dir_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let dir = self
            .dir
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        let changeable = self.mode == Mode::Install && !self.busy() && self.stage != Stage::Done;
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(match self.mode {
                Mode::Install => t!("installer-dir-label"),
                Mode::Uninstall => t!("installer-dir-label-uninstall"),
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(
                        mono(dir)
                            .flex_1()
                            .min_w_0()
                            .h(px(28.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .rounded(px(style::RADIUS_SM))
                            .border_1()
                            .border_color(style::line())
                            .bg(style::surface())
                            .text_color(style::fg_strong()),
                    )
                    .when(self.mode == Mode::Install, |row| {
                        row.child(button(
                            "choose-dir",
                            t!("installer-dir-change"),
                            Kind::Secondary,
                            !changeable,
                            cx.listener(|this, _: &ClickEvent, _, cx| this.choose_dir(cx)),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn options(&self, cx: &mut Context<Self>) -> AnyElement {
        let locked = self.busy() || self.stage == Stage::Done;
        let column = div().flex().flex_col().gap(px(4.0));
        match self.mode {
            Mode::Install => column
                .child(checkbox(
                    "opt-shortcut",
                    t!("installer-option-shortcut"),
                    self.shortcut,
                    locked,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.shortcut = !this.shortcut;
                        cx.notify();
                    }),
                ))
                .child(checkbox(
                    "opt-path",
                    t!("installer-option-path"),
                    self.path,
                    locked,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.path = !this.path;
                        cx.notify();
                    }),
                ))
                .child(checkbox(
                    "opt-links",
                    t!("installer-option-links"),
                    self.links,
                    locked,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.links = !this.links;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
            Mode::Uninstall => column
                .child(checkbox(
                    "opt-purge",
                    t!("installer-option-purge"),
                    self.purge,
                    locked || self.data_dirs.is_empty(),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.purge = !this.purge;
                        cx.notify();
                    }),
                ))
                .children(self.data_dirs.iter().map(|dir| {
                    mono(dir.display().to_string())
                        .pl(px(24.0))
                        .text_size(px(11.5))
                        .text_color(style::fg_faint())
                }))
                .into_any_element(),
        }
    }

    fn status(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = self.error.clone() {
            return div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.0))
                        .text_color(style::red())
                        .child(error),
                )
                .child(button(
                    "retry",
                    t!("installer-button-retry"),
                    Kind::Secondary,
                    self.busy(),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.retry(cx)),
                ))
                .into_any_element();
        }
        let (permille, text) = match self.stage {
            Stage::Ready => return div().into_any_element(),
            Stage::Loading => (None, t!("installer-progress-listing", base = self.base())),
            Stage::Busy(Busy::Download { done, total }) => (
                job::permille(done, total),
                match total {
                    Some(total) => t!(
                        "installer-progress-download",
                        done = mib(done),
                        total = mib(total)
                    ),
                    None => t!("installer-progress-download-unknown", done = mib(done)),
                },
            ),
            Stage::Busy(Busy::Verify) => (Some(1000), t!("installer-progress-verify")),
            Stage::Busy(Busy::Place) => (Some(1000), t!("installer-progress-place")),
            Stage::Busy(Busy::Integrate) => (Some(1000), t!("installer-progress-integrate")),
            Stage::Busy(Busy::Remove) => (None, t!("installer-progress-remove")),
            Stage::Done => {
                let text = match self.mode {
                    Mode::Install if self.path => {
                        format!(
                            "{} {}",
                            t!("installer-done-install"),
                            t!("installer-done-path")
                        )
                    }
                    Mode::Install => t!("installer-done-install"),
                    Mode::Uninstall => t!("installer-done-uninstall"),
                };
                return div()
                    .text_size(px(13.0))
                    .text_color(style::green())
                    .child(text)
                    .into_any_element();
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(style::progress_bar(permille))
            .child(mono(text).text_color(style::fg_dim()))
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy();
        let close = |label: String, kind: Kind| {
            button(
                "close",
                label,
                kind,
                busy,
                |_: &ClickEvent, window: &mut Window, _: &mut gpui::App| window.remove_window(),
            )
        };
        let row = div().flex().flex_row().justify_end().gap(px(8.0));
        match (self.mode, self.stage) {
            (Mode::Install, Stage::Done) => row
                .child(close(t!("installer-button-close"), Kind::Secondary))
                .child(button(
                    "launch",
                    t!("installer-button-launch"),
                    Kind::Primary,
                    false,
                    cx.listener(|this, _: &ClickEvent, window, cx| this.launch(window, cx)),
                )),
            (Mode::Install, Stage::Loading | Stage::Ready | Stage::Busy(_)) => row
                .child(close(t!("installer-button-cancel"), Kind::Secondary))
                .child(button(
                    "install",
                    t!("installer-button-install"),
                    Kind::Primary,
                    busy || self.release.is_none() || self.dir.is_none(),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.install(cx)),
                )),
            (Mode::Uninstall, Stage::Done) => {
                row.child(close(t!("installer-button-close"), Kind::Primary))
            }
            (Mode::Uninstall, Stage::Loading | Stage::Ready | Stage::Busy(_)) => row
                .child(close(t!("installer-button-cancel"), Kind::Secondary))
                .child(button(
                    "uninstall",
                    t!("installer-button-uninstall"),
                    Kind::Danger,
                    busy || self.dir.is_none(),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.uninstall(cx)),
                )),
        }
        .into_any_element()
    }
}
