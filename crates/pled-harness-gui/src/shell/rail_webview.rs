//! Live WebView preview detail view inside the Activity rail.

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Pixels, SharedString, canvas, div, px};
use pled_harness_i18n::t;

use crate::icons::{arrow_left_icon, arrow_right_icon, refresh_icon};
use crate::theme::ActiveTheme as _;
use crate::transcript::link_strip::render_shot;
use crate::transcript::shot_size::shot_size;
use crate::webview::{WebViewStatus, is_allowed_preview_url};
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{Button, IconButton};

use super::rail_detail::{RailDetailActions, RailDetailModel};
use super::{UiArg2Callback, UiArgCallback, UiCallback};

const MIN_SHOT_W: f32 = 120.0;

/// Snapshot of the live WebView slot passed into `render_webview_detail`.
pub struct WebViewPanelState {
    pub url: String,
    pub source_file: Option<String>,
    pub loading: bool,
    pub status: WebViewStatus,
    pub visible: bool,
    pub on_bounds: UiArg2Callback<Bounds<Pixels>, bool>,
    pub on_back_nav: UiCallback,
    pub on_forward_nav: UiCallback,
    pub on_reload: UiCallback,
    pub on_devtools: UiCallback,
    pub on_shoot_fallback: UiArgCallback<String>,
}

pub(super) fn render_webview_detail(
    url: &str,
    source_file: Option<&str>,
    model: &RailDetailModel<'_>,
    actions: &RailDetailActions,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let Some(wv) = model.webview.as_ref() else {
        return div().flex_1().into_any_element();
    };
    let active = matches!(wv.status, WebViewStatus::Active);
    let shown_url = if wv.url.is_empty() {
        url
    } else {
        wv.url.as_str()
    };
    let open_external = shown_url.to_owned();
    let url_allowed = is_allowed_preview_url(shown_url);
    let on_back_nav = wv.on_back_nav.clone();
    let on_forward_nav = wv.on_forward_nav.clone();
    let on_reload = wv.on_reload.clone();
    let on_devtools = wv.on_devtools.clone();
    let on_shoot_fallback = wv.on_shoot_fallback.clone();
    let on_source = actions.on_open_link.clone();
    let source_path = source_file
        .map(str::to_owned)
        .or_else(|| wv.source_file.clone());

    let toolbar = div()
        .p(theme.spacing.s8)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s4)
                .when(active, |bar| {
                    bar.child(
                        div()
                            .id("rail-webview-back-wrap")
                            .tooltip(text_tooltip(SharedString::from(t!(
                                "shell-rail-webview-back"
                            ))))
                            .child(
                                IconButton::new(
                                    "rail-webview-back",
                                    arrow_left_icon(theme.fg_dim, px(13.0)),
                                )
                                .small()
                                .on_click(move |_, window, cx| on_back_nav(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .id("rail-webview-forward-wrap")
                            .tooltip(text_tooltip(SharedString::from(t!(
                                "shell-rail-webview-forward"
                            ))))
                            .child(
                                IconButton::new(
                                    "rail-webview-forward",
                                    arrow_right_icon(theme.fg_dim, px(13.0)),
                                )
                                .small()
                                .on_click(move |_, window, cx| on_forward_nav(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .id("rail-webview-reload-wrap")
                            .tooltip(text_tooltip(SharedString::from(t!(
                                "shell-rail-webview-reload"
                            ))))
                            .child(
                                IconButton::new(
                                    "rail-webview-reload",
                                    refresh_icon(theme.fg_dim, px(13.0)),
                                )
                                .small()
                                .on_click(move |_, window, cx| on_reload(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("rail-webview-devtools", t!("shell-rail-webview-devtools"))
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| on_devtools(window, cx)),
                    )
                })
                .when_some(source_path, |bar, path| {
                    let link = crate::files::links::file_url(&path);
                    bar.child(
                        Button::new("rail-webview-source", t!("shell-rail-webview-source"))
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| on_source(link.clone(), window, cx)),
                    )
                })
                .when(url_allowed, |bar| {
                    bar.child(
                        Button::new(
                            "rail-webview-open-browser",
                            t!("shell-rail-webview-open-browser"),
                        )
                        .small()
                        .on_click(move |_, _, cx| cx.open_url(&open_external)),
                    )
                }),
        )
        .child(
            div()
                .id("rail-webview-url")
                .w_full()
                .truncate()
                .px(theme.spacing.s6)
                .py(theme.spacing.s4)
                .rounded(theme.radii.xs)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.surface)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .tooltip(text_tooltip(SharedString::from(shown_url.to_owned())))
                .child(if wv.loading {
                    format!("{} · {shown_url}", t!("shell-rail-webview-loading"))
                } else {
                    shown_url.to_owned()
                }),
        );

    let body: AnyElement = match &wv.status {
        WebViewStatus::Active => {
            let on_bounds = wv.on_bounds.clone();
            let visible = wv.visible;
            let shot_w = (f32::from(model.width)
                - f32::from(theme.borders.thin)
                - 2.0 * f32::from(theme.spacing.s12))
            .max(MIN_SHOT_W);
            let shoot_url = shown_url.to_owned();
            let on_shoot = on_shoot_fallback.clone();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(theme.bg)
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            on_bounds(bounds, visible, window, cx);
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
                .when(!visible, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(theme.bg)
                            .p(theme.spacing.s12)
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s8)
                            .when(url_allowed, |this| {
                                this.child(
                                    Button::new(
                                        "rail-webview-narrow-shot",
                                        t!("shell-rail-file-preview"),
                                    )
                                    .small()
                                    .on_click(
                                        move |_, window, cx| {
                                            on_shoot(shoot_url.clone(), window, cx);
                                        },
                                    ),
                                )
                            })
                            .when_some(model.file_preview.clone(), |this, state| {
                                this.child(render_shot(
                                    0,
                                    shown_url.to_owned(),
                                    state,
                                    shot_size(shot_w),
                                    theme,
                                ))
                            }),
                    )
                })
                .into_any_element()
        }
        WebViewStatus::Fallback(reason) => {
            let shot_w = (f32::from(model.width)
                - f32::from(theme.borders.thin)
                - 2.0 * f32::from(theme.spacing.s12))
            .max(MIN_SHOT_W);
            let shoot_url = shown_url.to_owned();
            div()
                .flex_1()
                .min_h_0()
                .p(theme.spacing.s12)
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .p(theme.spacing.s8)
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.surface)
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(reason.clone()),
                )
                .when(url_allowed, |this| {
                    this.child(
                        Button::new("rail-webview-fallback-shot", t!("shell-rail-file-preview"))
                            .small()
                            .on_click(move |_, window, cx| {
                                on_shoot_fallback(shoot_url.clone(), window, cx);
                            }),
                    )
                    .when_some(model.file_preview.clone(), |this, state| {
                        this.child(render_shot(
                            0,
                            shown_url.to_owned(),
                            state,
                            shot_size(shot_w),
                            theme,
                        ))
                    })
                })
                .into_any_element()
        }
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(body)
        .into_any_element()
}
