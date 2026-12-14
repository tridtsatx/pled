//! Presentation, slide, and `<frames>` JSON parsing for the Office DSL.
//!
//! Ported from plexify `packages/docs-engine/src/parser.ts` and `deck/sourceFrames.ts`.

use serde_json::Value;

use crate::ast::{Block, Doc, LAYOUTS, Slide, ThemeOverrides, limits};
use crate::error::{OfficeError, ParseDiagnosticCode, ParseErrorCode};
use crate::frames::Frame;
use crate::theme::{has_theme, theme_names};

use super::Counters;
use super::blocks::{collapse_whitespace, is_valid_image_src, parse_block};
use super::document::{is_doc_only_tag, is_valid_hex_color, parse_runs};
use super::dom::Element;
use super::lists_tables::parse_bullets;

pub(crate) fn parse_presentation(
    el: &Element,
    counters: &mut Counters,
) -> Result<Doc, OfficeError> {
    let theme = match el.attr("theme").filter(|t| !t.is_empty()) {
        Some(t) => {
            if !has_theme(t) {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!(
                        "unknown theme \"{t}\"; available: {}",
                        theme_names().join(", ")
                    ),
                ));
            }
            Some(t.to_string())
        }
        None => None,
    };

    let mut overrides = ThemeOverrides::default();
    for (attr, slot) in [
        ("bg", &mut overrides.bg),
        ("surface", &mut overrides.surface),
        ("text", &mut overrides.text),
        ("muted", &mut overrides.muted),
        ("accent", &mut overrides.accent),
        ("accent2", &mut overrides.accent2),
    ] {
        if let Some(val) = el.attr(attr).filter(|v| !v.is_empty()) {
            if !is_valid_hex_color(val) {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!(
                        "invalid color {attr}=\"{val}\" on <presentation> (expected #rgb or #rrggbb)"
                    ),
                ));
            }
            *slot = Some(val.to_string());
        }
    }
    let theme_overrides = (!overrides.is_empty()).then_some(overrides);

    let brand = match el.attr("brand") {
        Some(raw) => {
            let b = el.source_text(raw);
            if !b.is_empty() || el.preserve_space {
                if b.chars().count() > 60 {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "<presentation brand> exceeds 60 characters",
                    ));
                }
                Some(b.to_string())
            } else {
                None
            }
        }
        None => None,
    };

    counters.bump_node()?;
    let mut slides = Vec::new();
    for child in el.element_children() {
        if is_doc_only_tag(&child.tag) {
            counters.warn_doc_only(&child.tag);
            continue;
        }
        if child.tag != "slide" {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!(
                    "expected <slide> inside <presentation>, got <{}>",
                    child.tag
                ),
            ));
        }
        if slides.len() >= limits::MAX_SLIDES {
            return Err(OfficeError::parse(
                ParseErrorCode::Limit,
                format!("too many slides (maximum {})", limits::MAX_SLIDES),
            ));
        }
        let slide_no = slides.len() + 1;
        slides.push(parse_slide(child, counters, slide_no)?);
    }

    Ok(Doc::Presentation {
        theme,
        theme_overrides,
        brand,
        slides,
    })
}

fn is_valid_background(bg: &str) -> Result<(), OfficeError> {
    if matches!(bg, "accent" | "accent-gradient") {
        return Ok(());
    }
    if let Some(hex) = bg.strip_prefix("solid:#") {
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(());
        }
    } else if let Some(src) = bg.strip_prefix("image:") {
        if is_valid_image_src(src) {
            return Ok(());
        }
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("invalid background=\"{bg}\": image: requires a valid image source"),
        ));
    }
    Err(OfficeError::parse(
        ParseErrorCode::Grammar,
        format!(
            "invalid background=\"{bg}\" (expected solid:#rrggbb | accent | accent-gradient | image:<src>)"
        ),
    ))
}

fn parse_slide(
    el: &Element,
    counters: &mut Counters,
    slide_no: usize,
) -> Result<Slide, OfficeError> {
    counters.bump_node()?;
    let layout = el.attr("layout").unwrap_or("content");
    if !LAYOUTS.contains(&layout) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("unknown slide layout=\"{layout}\""),
        ));
    }
    let background = match el.attr("background").filter(|b| !b.is_empty()) {
        Some(bg) => {
            is_valid_background(bg)?;
            Some(bg.to_string())
        }
        None => None,
    };

    let mut slide = Slide {
        layout: layout.to_string(),
        background,
        eyebrow: None,
        title: None,
        subtitle: None,
        notes: None,
        columns: None,
        body: None,
        frames: None,
    };

    for child in el.element_children() {
        if is_doc_only_tag(&child.tag) && !el.preserve_space {
            counters.warn_doc_only(&child.tag);
            continue;
        }
        match child.tag.as_str() {
            "frames" => {
                if slide.frames.is_some() || child.has_element_children() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one plain-text <frames> element is allowed per slide",
                    ));
                }
                let parsed = parse_source_frames(&child.text_content(), counters)?;
                slide.frames = Some(parsed);
            }
            "title" => {
                if slide.title.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <title> is allowed per slide",
                    ));
                }
                slide.title = Some(parse_runs(child, counters)?);
            }
            "subtitle" => {
                if slide.subtitle.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <subtitle> is allowed per slide",
                    ));
                }
                slide.subtitle = Some(parse_runs(child, counters)?);
            }
            "eyebrow" => {
                if slide.eyebrow.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <eyebrow> is allowed per slide",
                    ));
                }
                let raw = child.text_content();
                let eyebrow = if child.preserve_space {
                    raw
                } else {
                    collapse_whitespace(&raw)
                };
                if eyebrow.chars().count() > 80 {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "<eyebrow> exceeds 80 characters",
                    ));
                }
                if !eyebrow.is_empty() || child.preserve_space {
                    slide.eyebrow = Some(eyebrow);
                }
            }
            "notes" => {
                if slide.notes.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <notes> is allowed per slide",
                    ));
                }
                let raw = child.text_content();
                let notes = child.source_text(&raw);
                super::check_text(notes, "<notes>")?;
                slide.notes = Some(notes.to_string());
            }
            "column" => {
                counters.bump_node()?;
                let mut col_blocks = Vec::new();
                for c in child.element_children() {
                    if is_doc_only_tag(&c.tag) && !child.preserve_space {
                        counters.warn_doc_only(&c.tag);
                        continue;
                    }
                    col_blocks.push(parse_block(c, counters, 1)?);
                }
                if slide.layout == "two-column" {
                    slide.columns.get_or_insert_with(Vec::new).push(col_blocks);
                } else {
                    slide.body.get_or_insert_with(Vec::new).extend(col_blocks);
                }
            }
            "bullets" => {
                slide
                    .body
                    .get_or_insert_with(Vec::new)
                    .push(parse_bullets(child, counters)?);
            }
            _ => {
                slide
                    .body
                    .get_or_insert_with(Vec::new)
                    .push(parse_block(child, counters, 0)?);
            }
        }
    }

    if slide.frames.is_some() {
        if slide.title.is_some()
            || slide.subtitle.is_some()
            || slide.eyebrow.is_some()
            || slide.body.is_some()
            || slide.columns.is_some()
            || slide.background.is_some()
        {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                "<frames> cannot be mixed with other visual slide elements",
            ));
        }
        return Ok(slide);
    }

    if !el.preserve_space {
        mend_slide(&mut slide, slide_no, counters);
    }
    validate_slide_shape(&slide)?;
    warn_layout_drops(&slide, slide_no, counters);
    Ok(slide)
}

fn no_picture_fallback(layout: &str) -> Option<&'static str> {
    match layout {
        "image-left" | "image-right" | "split" => Some("content"),
        "image-full" | "hero" => Some("title"),
        _ => None,
    }
}

fn subtitle_drawn(layout: &str) -> bool {
    matches!(layout, "title" | "section" | "image-full" | "hero")
}

fn subtitle_into_body(layout: &str) -> bool {
    matches!(
        layout,
        "content" | "image-left" | "image-right" | "split" | "stats"
    )
}

fn has_image(body: Option<&[Block]>) -> bool {
    body.is_some_and(|blocks| blocks.iter().any(|b| matches!(b, Block::Image { .. })))
}

fn mend_slide(slide: &mut Slide, slide_no: usize, counters: &mut Counters) {
    if let Some(fallback) = no_picture_fallback(&slide.layout)
        && !has_image(slide.body.as_deref())
    {
        counters.warn(
            format!(
                "slide {slide_no}: layout=\"{}\" has no <image>; falling back to \"{fallback}\"",
                slide.layout
            ),
            ParseDiagnosticCode::Mended,
        );
        slide.layout = fallback.to_string();
    }
    if subtitle_into_body(&slide.layout)
        && let Some(sub) = slide.subtitle.take()
    {
        let mut new_body = vec![Block::Paragraph {
            align: None,
            runs: sub,
        }];
        if let Some(existing) = slide.body.take() {
            new_body.extend(existing);
        }
        slide.body = Some(new_body);
    }
}

fn validate_slide_shape(slide: &Slide) -> Result<(), OfficeError> {
    if slide.layout == "two-column" && slide.columns.as_ref().map_or(0, Vec::len) != 2 {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "layout=\"two-column\" requires exactly two <column> elements",
        ));
    }
    if slide.layout != "two-column" && slide.columns.is_some() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<column> is only allowed in layout=\"two-column\"",
        ));
    }
    if slide.layout == "quote"
        && !slide
            .body
            .as_deref()
            .is_some_and(|b| b.iter().any(|x| matches!(x, Block::Quote { .. })))
    {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "layout=\"quote\" requires a <quote> block",
        ));
    }
    let stats = slide.body.as_deref().map_or(0, |b| {
        b.iter().filter(|x| matches!(x, Block::Stat { .. })).count()
    });
    if stats > limits::MAX_STATS {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("maximum {} <stat> blocks per slide", limits::MAX_STATS),
        ));
    }
    if slide.layout == "stats" && stats == 0 {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "layout=\"stats\" requires at least one <stat>",
        ));
    }
    if matches!(
        slide.layout.as_str(),
        "image-left" | "image-right" | "image-full" | "split" | "hero"
    ) && !has_image(slide.body.as_deref())
    {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("layout=\"{}\" requires an <image>", slide.layout),
        ));
    }
    Ok(())
}

fn warn_layout_drops(slide: &Slide, slide_no: usize, counters: &mut Counters) {
    let body = slide.body.as_deref().unwrap_or(&[]);
    let mut dropped: Vec<String> = Vec::new();
    if slide.layout == "quote" && slide.title.is_some() {
        dropped.push("<title>".to_string());
    }
    if slide.subtitle.is_some() && !subtitle_drawn(&slide.layout) {
        dropped.push("<subtitle>".to_string());
    }
    match slide.layout.as_str() {
        "two-column" => {
            for tag in unique_tags(body.iter()) {
                dropped.push(format!("<{tag}> outside <column>"));
            }
        }
        "quote" => {
            let first_quote = body.iter().position(|b| matches!(b, Block::Quote { .. }));
            let skipped = body
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != first_quote)
                .map(|(_, b)| b);
            for tag in unique_tags(skipped) {
                dropped.push(format!("<{tag}>"));
            }
        }
        _ => {}
    }
    if !dropped.is_empty() {
        counters.warn(
            format!(
                "slide {slide_no}, layout=\"{}\": {} are not rendered by this layout",
                slide.layout,
                dropped.join(", ")
            ),
            ParseDiagnosticCode::ContentDropped,
        );
    }
}

fn unique_tags<'a>(blocks: impl Iterator<Item = &'a Block>) -> Vec<&'static str> {
    let mut out = Vec::new();
    for b in blocks {
        let tag = b.dsl_tag();
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// Validate and deserialize `<frames>[...]</frames>` JSON under the shared deck budgets.
fn parse_source_frames(text: &str, counters: &mut Counters) -> Result<Vec<Frame>, OfficeError> {
    if text.len() > 40_000_000 {
        return Err(OfficeError::parse(
            ParseErrorCode::Limit,
            "slide <frames> exceeds size limit",
        ));
    }
    let val: Value = serde_json::from_str(text).map_err(|err| {
        OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("invalid <frames> JSON: {err}"),
        )
    })?;
    let arr = val.as_array().ok_or_else(|| {
        OfficeError::parse(ParseErrorCode::Grammar, "<frames> JSON must be an array")
    })?;
    for entry in arr {
        validate_frame_value(entry, counters)?;
    }
    let frames: Vec<Frame> = serde_json::from_value(val).map_err(|err| {
        OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("invalid slide frame object: {err}"),
        )
    })?;
    Ok(frames)
}

fn validate_frame_value(val: &Value, counters: &mut Counters) -> Result<(), OfficeError> {
    counters.bump_node()?;
    let obj = val.as_object().ok_or_else(|| {
        OfficeError::parse(ParseErrorCode::Grammar, "frame entry must be an object")
    })?;
    let kind = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
        OfficeError::parse(ParseErrorCode::Grammar, "frame missing string 'type'")
    })?;
    let allowed: &[&str] = match kind {
        "text" => &["type", "x", "y", "w", "h", "role", "paras", "anchor"],
        "image" => &[
            "type",
            "x",
            "y",
            "w",
            "h",
            "role",
            "src",
            "fit",
            "alt",
            "radius",
            "srcWidth",
            "srcHeight",
        ],
        "shape" => &[
            "type", "x", "y", "w", "h", "role", "fill", "opacity", "radius", "gradient",
        ],
        "table" => &[
            "type",
            "x",
            "y",
            "w",
            "h",
            "role",
            "colWidths",
            "rowHeights",
            "rows",
            "border",
            "padding",
        ],
        "chart" => &["type", "x", "y", "w", "h", "role", "chart", "colors"],
        "figure" => &["type", "x", "y", "w", "h", "role", "block"],
        other => {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("unsupported frame type '{other}'"),
            ));
        }
    };
    if let Some(bad) = obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("unsupported field '{bad}' in '{kind}' frame"),
        ));
    }
    for (coord, min) in [("x", -9600.0), ("y", -9600.0), ("w", 0.0), ("h", 0.0)] {
        let v = obj.get(coord).and_then(Value::as_f64).ok_or_else(|| {
            OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("frame missing numeric '{coord}'"),
            )
        })?;
        if !v.is_finite() || v < min || v > 9600.0 {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("frame '{coord}' outside supported bounds"),
            ));
        }
    }
    match kind {
        "image" => {
            counters.images += 1;
            if counters.images > limits::MAX_IMAGES {
                return Err(OfficeError::parse(
                    ParseErrorCode::Limit,
                    format!("too many images (maximum {})", limits::MAX_IMAGES),
                ));
            }
            let src = obj.get("src").and_then(Value::as_str).unwrap_or("");
            if !is_valid_image_src(src) {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "unsafe or invalid image source in <frames>",
                ));
            }
            let fit = obj.get("fit").and_then(Value::as_str).unwrap_or("");
            if !matches!(fit, "cover" | "contain") {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "image frame fit must be 'cover' or 'contain'",
                ));
            }
        }
        "figure" => {
            counters.diagrams += 1;
            if counters.diagrams > limits::MAX_DIAGRAMS {
                return Err(OfficeError::parse(
                    ParseErrorCode::Limit,
                    format!("too many figures (maximum {})", limits::MAX_DIAGRAMS),
                ));
            }
        }
        _ => {}
    }
    Ok(())
}
