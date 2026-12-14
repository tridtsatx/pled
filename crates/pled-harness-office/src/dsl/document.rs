//! Document root, page setup, running furniture, and inline-run parsing for the Office DSL.
//!
//! Ported from plexify `packages/docs-engine/src/parser.ts`.

use crate::ast::{
    Block, DOCUMENT_FONTS, Doc, Footnote, PageNumbers, PageSetup, Run, RunStyle, Running, limits,
};
use crate::error::{OfficeError, ParseDiagnosticCode, ParseErrorCode};
use crate::theme::FONT_STACK_NAMES;

use super::blocks::{is_allowed_block_tag, is_nested_list_tag, parse_block};
use super::dom::{Element, Node};
use super::{Counters, check_text};

pub(crate) fn is_doc_only_tag(tag: &str) -> bool {
    matches!(
        tag,
        "header" | "footer" | "toc" | "figures" | "pagebreak" | "page-break"
    )
}

fn is_deck_only_tag(tag: &str) -> bool {
    matches!(tag, "big-number" | "cards" | "price" | "cta")
}

fn is_allowed_inline_tag(tag: &str) -> bool {
    matches!(tag, "b" | "i" | "u" | "span" | "code" | "footnote")
}

pub(crate) fn is_valid_align(val: &str) -> bool {
    matches!(val, "left" | "center" | "right")
}

pub(crate) fn is_valid_hex_color(val: &str) -> bool {
    let Some(hex) = val.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 3 || hex.len() == 6) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_named_color(val: &str) -> bool {
    matches!(
        val.to_ascii_lowercase().as_str(),
        "black"
            | "white"
            | "red"
            | "green"
            | "blue"
            | "yellow"
            | "orange"
            | "purple"
            | "gray"
            | "grey"
            | "silver"
            | "maroon"
            | "navy"
            | "teal"
            | "olive"
            | "lime"
            | "aqua"
            | "cyan"
            | "magenta"
            | "fuchsia"
    )
}

pub(crate) fn parse_document(el: &Element, counters: &mut Counters) -> Result<Doc, OfficeError> {
    counters.bump_node()?;
    let page = parse_document_page(el)?;
    let mut children = Vec::new();
    let mut header: Option<Running> = None;
    let mut footer: Option<Running> = None;
    let mut had_footnotes_elem = false;

    for child in el.element_children() {
        match child.tag.as_str() {
            "header" => {
                counters.bump_node()?;
                if header.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <header> is allowed per document",
                    ));
                }
                header = Some(parse_running(child, counters)?);
            }
            "footer" => {
                counters.bump_node()?;
                if footer.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <footer> is allowed per document",
                    ));
                }
                footer = Some(parse_running(child, counters)?);
            }
            "footnotes" => {
                had_footnotes_elem = true;
                for note in child.element_children() {
                    if note.tag != "footnote" {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            "<footnotes> requires <footnote> children",
                        ));
                    }
                    let id = note
                        .attr("id")
                        .and_then(|v| v.parse::<u32>().ok())
                        .filter(|&id| id >= 1)
                        .ok_or_else(|| {
                            OfficeError::parse(
                                ParseErrorCode::Grammar,
                                "<footnote id> must be a unique positive integer",
                            )
                        })?;
                    if counters.footnotes.iter().any(|f| f.id == id) {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            "<footnote id> must be a unique positive integer",
                        ));
                    }
                    if counters.footnotes.len() >= limits::MAX_FOOTNOTES {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Limit,
                            format!("too many footnotes (maximum {})", limits::MAX_FOOTNOTES),
                        ));
                    }
                    counters.bump_node()?;
                    let runs = parse_runs_inner(note, counters, true, false)?;
                    counters.footnotes.push(Footnote { id, runs });
                }
            }
            tag if is_deck_only_tag(tag) && !el.preserve_space => {
                counters.warn(
                    format!(
                        "<{tag}> is a slide component, not rendered in <document>, and was ignored"
                    ),
                    ParseDiagnosticCode::ContentDropped,
                );
            }
            _ => {
                children.push(parse_block(child, counters, 0)?);
            }
        }
    }

    if !el.preserve_space {
        children = fold_toc_caption_headings(children);
    }

    let footnotes = if !counters.footnotes.is_empty() || had_footnotes_elem {
        Some(std::mem::take(&mut counters.footnotes))
    } else {
        None
    };

    Ok(Doc::Document {
        children,
        page,
        header,
        footer,
        footnotes,
    })
}

fn is_toc_caption(text: &str) -> bool {
    let trimmed = text
        .trim()
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | ':'));
    let lower = trimmed.to_lowercase();
    matches!(lower.as_str(), "содержание" | "оглавление")
}

fn fold_toc_caption_headings(children: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(children.len());
    let mut iter = children.into_iter().peekable();
    while let Some(block) = iter.next() {
        if let Block::Heading { runs, .. } = &block
            && matches!(iter.peek(), Some(Block::Toc { .. }))
        {
            let text: String = runs.iter().map(|r| r.text.as_str()).collect();
            let text = text.trim();
            if is_toc_caption(text) {
                if let Some(Block::Toc { title, .. }) = iter.peek_mut()
                    && title.is_none()
                {
                    let clean = text
                        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | ':'));
                    *title = Some(clean.to_string());
                }
                continue;
            }
        }
        out.push(block);
    }
    out
}

fn parse_document_page(el: &Element) -> Result<Option<PageSetup>, OfficeError> {
    let style = el.attr("style");
    let font = el.attr("font");
    let size_raw = el.attr("size");

    let numeric_attrs = [
        "width-pt",
        "height-pt",
        "margin-top-pt",
        "margin-right-pt",
        "margin-bottom-pt",
        "margin-left-pt",
        "body-size-pt",
        "line-height",
    ];
    let explicit = numeric_attrs.iter().any(|name| el.has_attr(name));
    if explicit {
        if style.is_some() || font.is_some() || size_raw.is_some() {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                "explicit page geometry attributes cannot be combined with style/font/size",
            ));
        }
        let num = |name: &str| -> Result<f32, OfficeError> {
            let raw = el.attr(name).unwrap_or("").trim();
            let v: f32 = raw.parse().map_err(|_| {
                OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("<document {name}> requires a finite number"),
                )
            })?;
            if !v.is_finite() {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("<document {name}> requires a finite number"),
                ));
            }
            Ok(v)
        };
        let mut page = PageSetup {
            width_pt: Some(num("width-pt")?),
            height_pt: Some(num("height-pt")?),
            margin_top_pt: Some(num("margin-top-pt")?),
            margin_right_pt: Some(num("margin-right-pt")?),
            margin_bottom_pt: Some(num("margin-bottom-pt")?),
            margin_left_pt: Some(num("margin-left-pt")?),
            body_size_pt: Some(num("body-size-pt")?),
            line_height: Some(num("line-height")?),
            ..PageSetup::default()
        };
        if let Some(pn) = el.attr("page-numbers") {
            if pn != "gost" {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<document page-numbers> only supports 'gost'",
                ));
            }
            page.page_numbers = Some(PageNumbers::Gost);
        }
        if let Some(ff) = el.attr("font-family") {
            page.font_family = Some(ff.to_string());
        }
        if let Some(ind) = el.attr("first-line-indent-pt") {
            let v: f32 = ind.trim().parse().map_err(|_| {
                OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<document first-line-indent-pt> requires a finite number",
                )
            })?;
            if !v.is_finite() {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<document first-line-indent-pt> requires a finite number",
                ));
            }
            page.first_line_indent_pt = Some(v);
        }
        if let Some(align) = el.attr("text-align") {
            if !matches!(align, "left" | "justify") {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<document text-align> must be 'left' or 'justify'",
                ));
            }
            page.text_align = Some(align.to_string());
        }
        return Ok(Some(page));
    }

    if [
        "page-numbers",
        "font-family",
        "first-line-indent-pt",
        "text-align",
    ]
    .iter()
    .any(|name| el.has_attr(name))
    {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "page options require full explicit page geometry attributes",
        ));
    }

    if let Some(s) = style
        && !matches!(s, "gost" | "free")
    {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<document style=\"{s}\"> must be 'gost' or 'free'"),
        ));
    }
    if style != Some("gost") {
        if font.is_some() || size_raw.is_some() {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                "<document font/size> require style=\"gost\"",
            ));
        }
        return Ok(None);
    }

    let mut page = PageSetup::gost();
    if let Some(f) = font {
        if !DOCUMENT_FONTS.contains(&f) {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!(
                    "<document font=\"{f}\"> must be one of: {}",
                    DOCUMENT_FONTS.join(", ")
                ),
            ));
        }
        page.font_family = Some(f.to_string());
    }
    if let Some(sr) = size_raw {
        let size = sr
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&n| (10..=16).contains(&n));
        let Some(size) = size else {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("<document size=\"{sr}\"> must be an integer from 10 to 16"),
            ));
        };
        page.body_size_pt = Some(size as f32);
    }
    Ok(Some(page))
}

fn parse_running(el: &Element, counters: &mut Counters) -> Result<Running, OfficeError> {
    let runs = parse_runs_inner(el, counters, true, false)?;
    let align = match el.attr("align").filter(|a| !a.is_empty()) {
        Some(a) if is_valid_align(a) => Some(a.to_string()),
        Some(a) => {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("<{} align=\"{a}\"> unknown alignment", el.tag),
            ));
        }
        None => None,
    };
    Ok(Running { runs, align })
}

pub(crate) fn parse_runs(el: &Element, counters: &mut Counters) -> Result<Vec<Run>, OfficeError> {
    parse_runs_inner(el, counters, false, false)
}

pub(crate) fn parse_runs_inner(
    el: &Element,
    counters: &mut Counters,
    in_forbidden_footnote_ctx: bool,
    skip_nested_lists: bool,
) -> Result<Vec<Run>, OfficeError> {
    let mut out = Vec::new();
    collect_runs(
        el,
        &RunStyle::default(),
        &mut out,
        0,
        counters,
        in_forbidden_footnote_ctx,
        skip_nested_lists,
    )?;
    if el.preserve_space {
        Ok(out)
    } else {
        Ok(merge_adjacent(out))
    }
}

fn collect_runs(
    el: &Element,
    style: &RunStyle,
    out: &mut Vec<Run>,
    depth: usize,
    counters: &mut Counters,
    in_forbidden_footnote_ctx: bool,
    skip_nested_lists: bool,
) -> Result<(), OfficeError> {
    if depth > limits::MAX_DEPTH {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "inline nesting exceeds maximum depth ({})",
                limits::MAX_DEPTH
            ),
        ));
    }
    for child in &el.children {
        match child {
            Node::Text(text) => {
                if !text.is_empty() {
                    check_text(text, "inline text")?;
                    counters.bump_node()?;
                    out.push(Run {
                        text: text.clone(),
                        style: style.clone(),
                        footnote_id: None,
                    });
                }
            }
            Node::Element(sub) => {
                if skip_nested_lists && depth == 0 && is_nested_list_tag(&sub.tag) {
                    continue;
                }
                if sub.tag == "footnote" {
                    collect_footnote(sub, out, counters, in_forbidden_footnote_ctx)?;
                    continue;
                }
                if !is_allowed_inline_tag(&sub.tag) && !is_allowed_block_tag(&sub.tag) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!("unsupported inline tag <{}>", sub.tag),
                    ));
                }
                if is_allowed_block_tag(&sub.tag) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!("block tag <{}> cannot appear inside inline text", sub.tag),
                    ));
                }
                let next_style = merge_style(style, sub)?;
                if sub.tag == "span" && sub.has_attr("footnote-id") {
                    if !counters.allow_page_furniture {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            "footnote references are only valid inside <document>",
                        ));
                    }
                    let id = sub
                        .attr("footnote-id")
                        .and_then(|v| v.parse::<u32>().ok())
                        .filter(|&id| id >= 1)
                        .ok_or_else(|| {
                            OfficeError::parse(
                                ParseErrorCode::Grammar,
                                "<span footnote-id> requires a positive integer",
                            )
                        })?;
                    let mut marker = Vec::new();
                    collect_runs(
                        sub,
                        &next_style,
                        &mut marker,
                        depth + 1,
                        counters,
                        in_forbidden_footnote_ctx,
                        false,
                    )?;
                    if marker.len() != 1 || marker[0].footnote_id.is_some() {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            "footnote reference span must contain a single text run",
                        ));
                    }
                    let mut m = marker.remove(0);
                    m.footnote_id = Some(id);
                    out.push(m);
                    continue;
                }
                if sub.tag == "span" && sub.children.is_empty() && sub.preserve_space {
                    out.push(Run {
                        text: String::new(),
                        style: next_style,
                        footnote_id: None,
                    });
                    continue;
                }
                collect_runs(
                    sub,
                    &next_style,
                    out,
                    depth + 1,
                    counters,
                    in_forbidden_footnote_ctx,
                    false,
                )?;
            }
        }
    }
    Ok(())
}

fn collect_footnote(
    el: &Element,
    out: &mut Vec<Run>,
    counters: &mut Counters,
    in_forbidden_footnote_ctx: bool,
) -> Result<(), OfficeError> {
    if !counters.allow_page_furniture {
        counters.warn_doc_only("footnote");
        return Ok(());
    }
    if in_forbidden_footnote_ctx {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "nested footnotes and footnotes inside header/footer are not supported",
        ));
    }
    if counters.footnotes.len() >= limits::MAX_FOOTNOTES {
        return Err(OfficeError::parse(
            ParseErrorCode::Limit,
            format!("too many footnotes (maximum {})", limits::MAX_FOOTNOTES),
        ));
    }
    counters.bump_node()?;
    let id = (counters.footnotes.len() + 1) as u32;
    let slot = counters.footnotes.len();
    counters.footnotes.push(Footnote {
        id,
        runs: Vec::new(),
    });
    let runs = parse_runs_inner(el, counters, true, false)?;
    counters.footnotes[slot].runs = runs;
    out.push(Run {
        text: id.to_string(),
        style: RunStyle {
            sup: Some(true),
            ..RunStyle::default()
        },
        footnote_id: Some(id),
    });
    Ok(())
}

fn merge_style(parent: &RunStyle, el: &Element) -> Result<RunStyle, OfficeError> {
    let mut next = parent.clone();
    match el.tag.as_str() {
        "b" => next.bold = Some(true),
        "i" => next.italic = Some(true),
        "u" => next.underline = Some(true),
        "code" => next.mono = Some(true),
        "span" => {
            for (attr, field) in [
                ("bold", &mut next.bold),
                ("italic", &mut next.italic),
                ("underline", &mut next.underline),
                ("mono", &mut next.mono),
                ("sup", &mut next.sup),
            ] {
                if let Some(val) = el.attr(attr) {
                    match val {
                        "true" => *field = Some(true),
                        "false" => *field = Some(false),
                        _ => {
                            return Err(OfficeError::parse(
                                ParseErrorCode::Grammar,
                                format!("<span {attr}> must be 'true' or 'false'"),
                            ));
                        }
                    }
                }
            }
            if let Some(font) = el.attr("font").filter(|f| !f.is_empty()) {
                if font.chars().count() > 64 {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "<span font> exceeds 64 characters",
                    ));
                }
                if !FONT_STACK_NAMES.contains(&font) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!(
                            "unknown font \"{font}\"; allowed: {}",
                            FONT_STACK_NAMES.join(", ")
                        ),
                    ));
                }
                next.font = Some(font.to_string());
            }
            if let Some(size_raw) = el.attr("size").filter(|s| !s.is_empty()) {
                let n: f32 = size_raw.trim().parse().map_err(|_| {
                    OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!("<span size=\"{size_raw}\"> is not a number"),
                    )
                })?;
                if !n.is_finite() || !(4.0..=144.0).contains(&n) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "<span size> must be between 4 and 144 pt",
                    ));
                }
                next.size = Some(n);
            }
            if let Some(color) = el.attr("color").filter(|c| !c.is_empty()) {
                if !is_valid_hex_color(color) && !is_named_color(color) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!(
                            "invalid color \"{color}\" (expected #rgb, #rrggbb, or CSS color name)"
                        ),
                    ));
                }
                next.color = Some(color.to_string());
            }
        }
        _ => {}
    }
    Ok(next)
}

fn merge_adjacent(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        if let Some(prev) = merged.last_mut()
            && prev.footnote_id.is_none()
            && r.footnote_id.is_none()
            && style_equal(&prev.style, &r.style)
        {
            prev.text.push_str(&r.text);
        } else {
            merged.push(r);
        }
    }
    merged
}

fn style_equal(a: &RunStyle, b: &RunStyle) -> bool {
    a.bold.unwrap_or(false) == b.bold.unwrap_or(false)
        && a.italic.unwrap_or(false) == b.italic.unwrap_or(false)
        && a.underline.unwrap_or(false) == b.underline.unwrap_or(false)
        && a.mono.unwrap_or(false) == b.mono.unwrap_or(false)
        && a.sup.unwrap_or(false) == b.sup.unwrap_or(false)
        && a.font.as_deref().unwrap_or("") == b.font.as_deref().unwrap_or("")
        && a.size.unwrap_or(0.0) == b.size.unwrap_or(0.0)
        && a.color.as_deref().unwrap_or("") == b.color.as_deref().unwrap_or("")
}
