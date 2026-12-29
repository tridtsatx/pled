//! Animated generation card and finished preview card for `generate_image` / `generate_video`.
//!
//! Motion contract: shimmer/pulse animations mount strictly while `row.animates(live)` is `true`
//! (a `Running` tool inside an active turn). Stale running rows and finished cards render zero
//! animations and schedule zero timers.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, App, ElementId, FontWeight, MouseButton, ObjectFit,
    SharedString, div, ease_in_out, img, px, relative, svg,
};
use pled_harness_i18n::t;

use crate::files::drag::{absolute_local_path, attach_external_file_drag};
use crate::files::links::file_name;
use crate::icons::image_icon;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::activity::{PULSE_FPS, pulse};
use crate::widgets::tooltip::text_tooltip;
use crate::widgets::{Chip, ChipTone};

use super::tools::ToolExtras;
use super::tools::model::{ToolCallRow, ToolRowStatus, is_media_tool};

/// Maximum number of generated image thumbnails rendered inline per tool row.
pub const MAX_MEDIA_THUMBNAILS: usize = 8;

const SHIMMER_PERIOD: Duration = Duration::from_millis(1600);
const PLAY_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5.5v13l10.5-6.5L8 5.5z"/></svg>"#;

/// Media category produced by a media generation tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCardKind {
    Image,
    Video,
}

impl MediaCardKind {
    /// Classifies `generate_image` or `generate_video` tool names.
    pub fn from_tool_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "generate_image" => Some(Self::Image),
            "generate_video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// Parsed metadata extracted from a media tool call's formatted result or streaming preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaCardMeta {
    pub kind: MediaCardKind,
    pub count: usize,
    pub route: Option<String>,
    pub resolution: Option<String>,
    pub duration_secs: Option<String>,
    pub generation_ms: Option<String>,
    pub cost_usd: Option<String>,
    pub paths: Vec<String>,
    pub revised_prompt: Option<String>,
    pub prompt: Option<String>,
}

/// Parses `format_media_result` output (`Generated N image via route (1024x1024, 5s, 120ms, $0.04)`)
/// and optional summary/prompt context into structured card metadata.
pub fn parse_media_meta(tool_name: &str, output: &str, summary: &str) -> Option<MediaCardMeta> {
    let kind = MediaCardKind::from_tool_name(tool_name)?;
    let mut meta = MediaCardMeta {
        kind,
        count: 0,
        route: None,
        resolution: None,
        duration_secs: None,
        generation_ms: None,
        cost_usd: None,
        paths: Vec::new(),
        revised_prompt: None,
        prompt: clean_prompt(summary),
    };

    let mut in_saved = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Generated ") {
            in_saved = false;
            parse_header_line(rest, &mut meta);
        } else if trimmed == "Saved:" {
            in_saved = true;
        } else if let Some(revised) = trimmed.strip_prefix("Revised prompt:") {
            in_saved = false;
            let revised = revised.trim();
            if !revised.is_empty() {
                meta.revised_prompt = Some(revised.to_owned());
            }
        } else if in_saved
            && let Some(path) = trimmed.strip_prefix("- ")
            && !path.trim().is_empty()
            && meta.paths.len() < MAX_MEDIA_THUMBNAILS
        {
            meta.paths.push(path.trim().to_owned());
        } else {
            in_saved = false;
        }
    }

    if meta.count == 0 {
        meta.count = meta.paths.len();
    }
    Some(meta)
}

fn clean_prompt(summary: &str) -> Option<String> {
    let trimmed = summary.trim();
    if trimmed.is_empty() || trimmed.starts_with('{') {
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_header_line(rest: &str, meta: &mut MediaCardMeta) {
    if let Some(count_str) = rest.split_whitespace().next()
        && let Ok(count) = count_str.parse::<usize>()
    {
        meta.count = count;
    }
    let Some((_, after_via)) = rest.split_once(" via ") else {
        return;
    };
    let (route_raw, details_raw) = match after_via.split_once(" (") {
        Some((route, tail)) => (route, tail.strip_suffix(')').unwrap_or(tail)),
        None => (after_via, ""),
    };
    let route = route_raw.trim();
    if !route.is_empty() {
        meta.route = Some(route.to_owned());
    }
    for part in details_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if is_resolution(part) {
            meta.resolution = Some(part.to_owned());
        } else if part.ends_with("ms") && part[..part.len() - 2].bytes().all(|b| b.is_ascii_digit())
        {
            meta.generation_ms = Some(part.to_owned());
        } else if part.ends_with('s') && part[..part.len() - 1].bytes().all(|b| b.is_ascii_digit())
        {
            meta.duration_secs = Some(part.to_owned());
        } else if part.starts_with('$') {
            meta.cost_usd = Some(part.to_owned());
        }
    }
}

fn is_resolution(token: &str) -> bool {
    let Some((w, h)) = token.split_once('x') else {
        return false;
    };
    !w.is_empty()
        && !h.is_empty()
        && w.bytes().all(|b| b.is_ascii_digit())
        && h.bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` when `row` represents a `generate_image` or `generate_video` tool row.
pub fn is_media_row(row: &ToolCallRow) -> bool {
    is_media_tool(&row.name)
}

/// Renders the media generation card with collapsed-row indentation for `ToolRow`.
pub fn render_media_card(
    id: &ElementId,
    row: &ToolCallRow,
    live: bool,
    nested: bool,
    extras: Option<&ToolExtras>,
    cx: &mut App,
) -> Option<AnyElement> {
    let inner = render_media_card_inner(id, row, live, extras, cx)?;
    let theme = cx.theme();
    Some(
        div()
            .w_full()
            .min_w_0()
            .mt(theme.spacing.s2)
            .mb(theme.spacing.s8)
            .pl(if nested { px(44.0) } else { px(28.0) })
            .child(inner)
            .into_any_element(),
    )
}

/// Renders the media generation card without outer row indentation (for expanded tool bodies).
///
/// - While `Running`: shimmer progress frame (animated strictly when `row.animates(live)`).
/// - When `Ok`: static image thumbnail grid or crisp video badge card with click-to-open and
///   outbound drag-and-drop via [`attach_external_file_drag`].
pub fn render_media_card_inner(
    id: &ElementId,
    row: &ToolCallRow,
    live: bool,
    extras: Option<&ToolExtras>,
    cx: &mut App,
) -> Option<AnyElement> {
    let meta = parse_media_meta(&row.name, &row.output, &row.summary)?;
    let theme = cx.theme().clone();
    let animated = row.animates(live);

    let inner = match row.status {
        ToolRowStatus::Running => render_running_card(id, &meta, animated, &theme),
        ToolRowStatus::Ok => render_done_card(id, &meta, extras, &theme),
        ToolRowStatus::Failed | ToolRowStatus::Backgrounded | ToolRowStatus::Denied => {
            return None;
        }
    };

    Some(inner)
}

fn render_running_card(
    id: &ElementId,
    meta: &MediaCardMeta,
    animated: bool,
    theme: &Theme,
) -> AnyElement {
    let (frame_w, frame_h, label, icon_el): (f32, f32, String, AnyElement) = match meta.kind {
        MediaCardKind::Image => (
            264.0,
            156.0,
            t!("transcript-media-generating-image"),
            image_icon(theme.accent_text, px(18.0)).into_any_element(),
        ),
        MediaCardKind::Video => (
            296.0,
            166.0,
            t!("transcript-media-generating-video"),
            play_emblem(theme.cyan, px(18.0)),
        ),
    };

    let shimmer_base = div()
        .relative()
        .w_full()
        .max_w(px(frame_w))
        .h(px(frame_h))
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line_strong)
        .bg(theme.surface_2)
        .overflow_hidden();

    let card_frame: AnyElement = if animated {
        let wave = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(0.45))
            .bg(theme.accent.opacity(0.10))
            .with_animation(
                (id.clone(), "media-shimmer"),
                Animation::new(SHIMMER_PERIOD)
                    .repeat_synced()
                    .with_max_fps(PULSE_FPS),
                |el, delta| el.left(relative(-0.45 + ease_in_out(delta) * 1.9)),
            );
        let center_label = pulse(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme.spacing.s6)
                .child(icon_el)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.fg_dim)
                        .child(label),
                ),
            (id.clone(), "media-label-pulse"),
        );
        shimmer_base
            .child(wave)
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(center_label),
            )
            .into_any_element()
    } else {
        shimmer_base
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme.spacing.s6)
            .child(icon_el)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(label),
            )
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s6)
        .child(card_frame)
        .when_some(meta.prompt.clone(), |this, prompt| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_w(px(frame_w + 120.0))
                    .truncate()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(prompt),
            )
        })
        .into_any_element()
}

fn render_done_card(
    id: &ElementId,
    meta: &MediaCardMeta,
    extras: Option<&ToolExtras>,
    theme: &Theme,
) -> AnyElement {
    let on_open_file = extras.and_then(|e| e.on_open_file.clone());
    let is_local = on_open_file.is_some();

    let body: AnyElement = match meta.kind {
        MediaCardKind::Image => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(theme.spacing.s8)
            .children(meta.paths.iter().enumerate().map(|(ix, raw_path)| {
                let path = raw_path.clone();
                let drag_path = absolute_local_path(&path, !is_local);
                let name = file_name(&path).to_owned();
                let tip = SharedString::from(path.clone());
                let tile = div()
                    .id((id.clone(), format!("media-img-{ix}")))
                    .w(px(220.0))
                    .h(px(164.0))
                    .rounded(theme.radii.md)
                    .border(theme.borders.thin)
                    .border_color(theme.line_strong)
                    .bg(theme.surface)
                    .overflow_hidden()
                    .tooltip(text_tooltip(tip));

                let tile = if let Some(abs) = drag_path.clone().filter(|p| p.is_file()) {
                    tile.child(img(abs).size_full().object_fit(ObjectFit::Cover))
                } else {
                    tile.flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(theme.spacing.s6)
                        .px(theme.spacing.s8)
                        .child(image_icon(theme.fg_dim, px(22.0)))
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(name),
                        )
                };

                let tile = attach_external_file_drag(tile, drag_path, false, is_local);
                if let Some(open) = on_open_file.clone() {
                    tile.cursor_pointer()
                        .hover(|s| s.border_color(theme.accent_line))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| open(&path, window, cx))
                        .into_any_element()
                } else {
                    tile.into_any_element()
                }
            }))
            .into_any_element(),
        MediaCardKind::Video => div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .children(meta.paths.iter().enumerate().map(|(ix, raw_path)| {
                let path = raw_path.clone();
                let drag_path = absolute_local_path(&path, !is_local);
                let name = file_name(&path).to_owned();
                let card = div()
                    .id((id.clone(), format!("media-vid-{ix}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s12)
                    .w_full()
                    .min_w_0()
                    .max_w(px(440.0))
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .rounded(theme.radii.md)
                    .border(theme.borders.thin)
                    .border_color(theme.line_strong)
                    .bg(theme.surface)
                    .tooltip(text_tooltip(SharedString::from(path.clone())))
                    .child(
                        div()
                            .size(px(44.0))
                            .flex_shrink_0()
                            .rounded(theme.radii.sm)
                            .border(theme.borders.thin)
                            .border_color(theme.cyan.opacity(0.35))
                            .bg(theme.cyan_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(play_emblem(theme.cyan, px(18.0))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme.spacing.s2)
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme.font_sizes.fs_13)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(theme.spacing.s4)
                                    .child(Chip::new("VIDEO").tone(ChipTone::Cyan).mono(true))
                                    .when_some(meta.resolution.clone(), |d, res| {
                                        d.child(Chip::new(res).tone(ChipTone::Neutral).mono(true))
                                    })
                                    .when_some(meta.duration_secs.clone(), |d, secs| {
                                        d.child(Chip::new(secs).tone(ChipTone::Neutral).mono(true))
                                    }),
                            ),
                    );
                let card = attach_external_file_drag(card, drag_path, false, is_local);
                if let Some(open) = on_open_file.clone() {
                    card.cursor_pointer()
                        .hover(|s| s.bg(theme.hover).border_color(theme.accent_line))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| open(&path, window, cx))
                        .into_any_element()
                } else {
                    card.into_any_element()
                }
            }))
            .into_any_element(),
    };

    let meta_chips = render_meta_strip(meta, theme);

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(theme.spacing.s6)
        .when(!meta.paths.is_empty(), |this| this.child(body))
        .children(meta_chips)
        .when_some(meta.revised_prompt.clone(), |this, revised| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_w(px(520.0))
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(t!("transcript-media-revised-prompt", prompt = revised)),
            )
        })
        .into_any_element()
}

fn render_meta_strip(meta: &MediaCardMeta, theme: &Theme) -> Option<AnyElement> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(route) = &meta.route {
        parts.push(route.clone());
    }
    if meta.kind == MediaCardKind::Image
        && let Some(res) = &meta.resolution
    {
        parts.push(res.clone());
    }
    if let Some(ms) = &meta.generation_ms {
        parts.push(ms.clone());
    }
    if let Some(cost) = &meta.cost_usd {
        parts.push(cost.clone());
    }
    if parts.is_empty() {
        return None;
    }
    Some(
        div()
            .min_w_0()
            .font_family(theme.fonts.mono.clone())
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .child(parts.join(" · "))
            .into_any_element(),
    )
}

fn play_emblem(color: gpui::Hsla, size: gpui::Pixels) -> AnyElement {
    svg()
        .data(PLAY_SVG)
        .size(size)
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_image_and_video_results() {
        let img_out = "Generated 2 images via openai/gpt-image-1 (1024x1024, 1450ms, $0.0800)\nSaved:\n- /tmp/a.png\n- /tmp/b.png\nRevised prompt: warm sunset";
        let meta = parse_media_meta("generate_image", img_out, "sunset").expect("image meta");
        assert_eq!(meta.kind, MediaCardKind::Image);
        assert_eq!(meta.count, 2);
        assert_eq!(meta.route.as_deref(), Some("openai/gpt-image-1"));
        assert_eq!(meta.resolution.as_deref(), Some("1024x1024"));
        assert_eq!(meta.duration_secs, None);
        assert_eq!(meta.generation_ms.as_deref(), Some("1450ms"));
        assert_eq!(meta.cost_usd.as_deref(), Some("$0.0800"));
        assert_eq!(meta.paths, vec!["/tmp/a.png", "/tmp/b.png"]);
        assert_eq!(meta.revised_prompt.as_deref(), Some("warm sunset"));
        assert_eq!(meta.prompt.as_deref(), Some("sunset"));

        let vid_out =
            "Generated 1 video via openai/sora-2 (1280x720, 8s, 32000ms)\nSaved:\n- /tmp/clip.mp4";
        let vmeta =
            parse_media_meta("generate_video", vid_out, "{\"prompt\":\"x\"}").expect("video meta");
        assert_eq!(vmeta.kind, MediaCardKind::Video);
        assert_eq!(vmeta.resolution.as_deref(), Some("1280x720"));
        assert_eq!(vmeta.duration_secs.as_deref(), Some("8s"));
        assert_eq!(vmeta.generation_ms.as_deref(), Some("32000ms"));
        assert_eq!(vmeta.paths, vec!["/tmp/clip.mp4"]);
        assert_eq!(vmeta.prompt, None);
    }

    #[test]
    fn ignores_non_media_tools() {
        assert_eq!(parse_media_meta("bash", "ok", "ls"), None);
    }
}
