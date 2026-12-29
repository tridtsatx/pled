//! The strip under an answer: a card per file it handed over (`pled://`), its web links with
//! `Preview`, and the screenshots taken of them. Rows keep a fixed height per state so the
//! virtual list measures them once per change (see `TranscriptView::remeasure_strips`).

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, ObjectFit, SharedString, Window, div, img, px};
use pled_harness_i18n::t;

use super::shot_size::shot_size;
use super::view::{TranscriptView, TranscriptViewEvent};
use super::web_previews::PreviewState;
use crate::files::cards::{CardKind, FileCard, kind_badge, kind_label};
use crate::files::links::{FileKind, preview_blocked};
use crate::icons::{eye_icon, file_text_icon, folder_icon, globe_icon};
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::Button;
use crate::widgets::tooltip::text_tooltip;

type OnUrl = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Width a screenshot under an answer is drawn at; the height follows the browser window's aspect.
const SHOT_W: f32 = 480.0;
/// Characters of a URL shown on its chip.
const URL_CHARS: usize = 56;

struct StripActions {
    /// Follows a link (`pled://…` for a card): the shell decides what opens.
    open: OnUrl,
    preview: OnUrl,
}

impl TranscriptView {
    /// The strip under answer `cell_id`, or `None` when it names no file card or web link.
    pub(super) fn render_link_strip(
        &self,
        cell_id: u64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let links = self.file_links.get(&cell_id).filter(|l| l.has_strip())?;
        let urls: Vec<String> = links
            .cards
            .iter()
            .filter_map(FileCard::preview_url)
            .chain(links.web.iter().cloned())
            .collect();
        let shots: Vec<(String, PreviewState)> = self.web_previews.update(cx, |previews, _| {
            urls.iter()
                .filter_map(|url| previews.state(url).map(|state| (url.clone(), state)))
                .collect()
        });
        let weak = cx.weak_entity();
        let weak_preview = weak.clone();
        let actions = StripActions {
            open: Rc::new(move |link, _, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |_, cx| {
                        cx.emit(TranscriptViewEvent::LinkClicked(link.into()));
                    });
                }
            }),
            preview: Rc::new(move |url, _, cx| {
                if let Some(view) = weak_preview.upgrade() {
                    view.update(cx, |this, cx| {
                        this.web_previews
                            .update(cx, |previews, cx| previews.shoot(url, cx));
                    });
                }
            }),
        };
        let theme = cx.theme();
        let remote = self.remote;
        Some(
            div()
                .id(("transcript-link-strip", cell_id))
                .flex()
                .flex_col()
                .gap(theme.spacing.s6)
                .pt(theme.spacing.s6)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(theme.spacing.s6)
                        .children(
                            links
                                .cards
                                .iter()
                                .enumerate()
                                .map(|(ix, card)| render_card(ix, card, remote, &actions, theme)),
                        )
                        .children(
                            links
                                .web
                                .iter()
                                .enumerate()
                                .map(|(ix, url)| render_web_chip(ix, url, remote, &actions, theme)),
                        ),
                )
                .children(shots.into_iter().enumerate().map(|(ix, (url, state))| {
                    render_shot(ix, url, state, shot_size(SHOT_W), theme)
                }))
                .into_any_element(),
        )
    }
}

fn render_kind_badge(badge: &'static str, kind: FileKind, theme: &Theme) -> AnyElement {
    let (bg, border, fg) = match kind {
        FileKind::Pdf => (theme.red_soft, theme.red.opacity(0.35), theme.red),
        FileKind::Docx => (
            theme.accent_soft,
            theme.accent.opacity(0.35),
            theme.accent_text,
        ),
        FileKind::Pptx => (theme.yellow_soft, theme.yellow.opacity(0.35), theme.yellow),
        FileKind::Xlsx => (theme.green_soft, theme.green.opacity(0.35), theme.green),
        FileKind::Video | FileKind::Audio => {
            (theme.cyan_soft, theme.cyan.opacity(0.35), theme.cyan)
        }
        FileKind::Text | FileKind::Image | FileKind::Html => {
            (theme.surface_2, theme.line, theme.fg_dim)
        }
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .min_w(px(34.0))
        .h(px(28.0))
        .px(theme.spacing.s4)
        .rounded(theme.radii.xs)
        .border(theme.borders.thin)
        .border_color(border)
        .bg(bg)
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.font_sizes.fs_11)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(badge)
        .into_any_element()
}

fn render_card(
    ix: usize,
    card: &FileCard,
    remote: bool,
    actions: &StripActions,
    theme: &Theme,
) -> AnyElement {
    let icon_color = theme.fg_dim;
    let icon: AnyElement = match card.kind {
        CardKind::Dir => folder_icon(icon_color, px(16.0)).into_any_element(),
        CardKind::File(FileKind::Image) => eye_icon(icon_color, px(16.0)).into_any_element(),
        CardKind::File(FileKind::Html) => globe_icon(icon_color, px(16.0)).into_any_element(),
        CardKind::File(FileKind::Text) => file_text_icon(icon_color, px(16.0)).into_any_element(),
        CardKind::File(
            kind @ (FileKind::Pdf
            | FileKind::Docx
            | FileKind::Pptx
            | FileKind::Xlsx
            | FileKind::Video
            | FileKind::Audio),
        ) => {
            if let Some(badge) = kind_badge(kind) {
                render_kind_badge(badge, kind, theme)
            } else {
                file_text_icon(icon_color, px(16.0)).into_any_element()
            }
        }
    };
    let meta = match card.kind {
        CardKind::File(kind) => match kind_label(kind) {
            Some(label) => format!("{} · {label}", card.meta),
            None => card.meta.clone(),
        },
        CardKind::Dir => card.meta.clone(),
    };
    let link = card.link();
    let on_open = actions.open.clone();
    let preview = card
        .preview_url()
        .filter(|url| preview_blocked(url, remote).is_none());
    let on_preview = actions.preview.clone();
    let card_el = div()
        .id(("transcript-file-card", ix))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .w_full()
        .max_w(px(420.0))
        .min_w_0()
        .overflow_hidden()
        .px(theme.spacing.s8)
        .py(theme.spacing.s6)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .tooltip(text_tooltip(SharedString::from(card.path.clone())))
        .child(div().flex_shrink_0().child(icon))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(card.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_dim)
                        .child(meta),
                ),
        )
        .child(
            div().flex_shrink_0().child(
                Button::new(("transcript-file-open", ix), t!("transcript-link-open"))
                    .small()
                    .ghost()
                    .on_click(move |_, window, cx| on_open(link.clone(), window, cx)),
            ),
        )
        .when_some(preview, |this, url| {
            this.child(
                div().flex_shrink_0().child(
                    Button::new(
                        ("transcript-file-preview", ix),
                        t!("transcript-link-preview"),
                    )
                    .small()
                    .ghost()
                    .on_click(move |_, window, cx| on_preview(url.clone(), window, cx)),
                ),
            )
        });
    let drag_path = crate::files::drag::absolute_local_path(&card.path, remote);
    crate::files::drag::attach_external_file_drag(
        card_el,
        drag_path,
        matches!(card.kind, CardKind::Dir),
        !remote,
    )
    .into_any_element()
}

fn render_web_chip(
    ix: usize,
    url: &str,
    remote: bool,
    actions: &StripActions,
    theme: &Theme,
) -> AnyElement {
    let shown: String = if url.chars().count() > URL_CHARS {
        let head: String = url.chars().take(URL_CHARS - 1).collect();
        format!("{head}…")
    } else {
        url.to_owned()
    };
    let blocked = preview_blocked(url, remote);
    let on_preview = actions.preview.clone();
    let target = url.to_owned();
    div()
        .id(("transcript-web-link", ix))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .px(theme.spacing.s8)
        .py(theme.spacing.s4)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .tooltip(text_tooltip(SharedString::from(
            blocked
                .as_deref()
                .map_or_else(|| url.to_owned(), |why| format!("{url}\n{why}")),
        )))
        .child(
            div()
                .flex_shrink_0()
                .child(globe_icon(theme.fg_dim, px(14.0))),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg)
                .child(shown),
        )
        .child(match blocked {
            None => div()
                .flex_shrink_0()
                .child(
                    Button::new(
                        ("transcript-web-preview", ix),
                        t!("transcript-link-preview"),
                    )
                    .small()
                    .ghost()
                    .on_click(move |_, window, cx| on_preview(target.clone(), window, cx)),
                )
                .into_any_element(),
            Some(_) => div()
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(t!("transcript-link-on-host"))
                .into_any_element(),
        })
        .into_any_element()
}

/// A screenshot of `url` (or where its shot stands) in a frame of `size` (see `shot_size`); a
/// click opens the page in the browser.
pub(crate) fn render_shot(
    ix: usize,
    url: String,
    state: PreviewState,
    size: (f32, f32),
    theme: &Theme,
) -> AnyElement {
    let frame = || {
        div()
            .w(px(size.0))
            .max_w_full()
            .h(px(size.1))
            .flex_shrink_0()
            .rounded(theme.radii.sm)
            .overflow_hidden()
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .bg(theme.surface)
    };
    match state {
        PreviewState::Shooting => frame()
            .flex()
            .items_center()
            .justify_center()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_dim)
            .child(t!("transcript-preview-shooting"))
            .into_any_element(),
        PreviewState::Ready(image) => {
            let open = url.clone();
            frame()
                .id(("transcript-web-shot", ix))
                .cursor_pointer()
                .tooltip(text_tooltip(SharedString::from(t!(
                    "transcript-preview-open-browser",
                    url = &url
                ))))
                .on_click(move |_, _, cx| cx.open_url(&open))
                .child(img(image).size_full().object_fit(ObjectFit::Contain))
                .into_any_element()
        }
        PreviewState::Failed(message) => div()
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.red)
            .child(t!("transcript-preview-failed", error = message.as_ref()))
            .into_any_element(),
    }
}
