//! Block-level DSL parsing: headings, paragraphs, images, figures, and slide blocks.
//!
//! Ported from plexify `packages/docs-engine/src/parser.ts`.

use crate::ast::{Block, Card, limits};
use crate::error::{OfficeError, ParseDiagnosticCode, ParseErrorCode};

use super::document::{is_valid_align, parse_runs};
use super::dom::Element;
use super::lists_tables::{parse_chart, parse_list_like, parse_table};
use super::{Counters, check_text};

pub(crate) fn is_allowed_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "document"
            | "presentation"
            | "slide"
            | "frames"
            | "heading"
            | "paragraph"
            | "list"
            | "item"
            | "table"
            | "row"
            | "cell"
            | "title"
            | "bullets"
            | "subtitle"
            | "notes"
            | "column"
            | "image"
            | "chart"
            | "diagram"
            | "formula"
            | "labels"
            | "series"
            | "quote"
            | "stat"
            | "eyebrow"
            | "big-number"
            | "cards"
            | "card"
            | "price"
            | "cta"
            | "header"
            | "footer"
            | "toc"
            | "figures"
            | "pagebreak"
            | "page-break"
    )
}

pub(crate) fn is_nested_list_tag(tag: &str) -> bool {
    matches!(tag, "list" | "bullets")
}

pub(crate) fn is_valid_image_src(src: &str) -> bool {
    if src.is_empty()
        || src
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b == b'\\' || b == 0x7f)
    {
        return false;
    }
    if let Some(rest) = src
        .strip_prefix("http://")
        .or_else(|| src.strip_prefix("https://"))
    {
        return !rest.is_empty();
    }
    if let Some(id) = src.strip_prefix("attachment:") {
        return id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    }
    if let Some(key) = src.strip_prefix("/api/storage/proxy?key=") {
        return !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'));
    }
    if let Some(rest) = src.strip_prefix("data:image/")
        && let Some((mime, b64)) = rest.split_once(";base64,")
    {
        return matches!(mime, "png" | "jpeg" | "jpg" | "gif" | "webp" | "bmp")
            && !b64.is_empty()
            && b64.len() <= 34_000_000
            && b64
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    }
    false
}

fn is_valid_diagram_type(val: &str) -> bool {
    let bytes = val.as_bytes();
    (2..=40).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn is_valid_formula_number(val: &str) -> bool {
    let mut rest = val;
    let mut chars = rest.chars();
    if let Some(first) = chars.next()
        && matches!(first, 'А'..='Я' | 'A'..='Z')
        && let Some(after_dot) = chars.as_str().strip_prefix('.')
    {
        rest = after_dot;
    }
    if rest.is_empty() {
        return false;
    }
    rest.split('.')
        .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn parse_block(
    el: &Element,
    counters: &mut Counters,
    depth: usize,
) -> Result<Block, OfficeError> {
    if depth > limits::MAX_DEPTH {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "block nesting exceeds maximum depth ({})",
                limits::MAX_DEPTH
            ),
        ));
    }
    counters.bump_node()?;
    match el.tag.as_str() {
        "heading" => parse_heading(el, counters, 1),
        "title" => parse_heading(el, counters, 2),
        "paragraph" => parse_paragraph(el, counters),
        "list" => parse_list_like(el, counters, 0, true),
        "bullets" => parse_list_like(el, counters, 0, false),
        "table" => parse_table(el, counters),
        "image" => parse_image(el, counters),
        "chart" => {
            if el.has_attr("type") && !el.has_attr("kind") {
                parse_chart_spec(el, counters)
            } else {
                parse_chart(el)
            }
        }
        "diagram" => parse_diagram(el, counters),
        "formula" => parse_formula(el),
        "quote" => {
            let runs = parse_runs(el, counters)?;
            let author = el.attr("author").map(str::to_string);
            Ok(Block::Quote { runs, author })
        }
        "stat" => parse_stat(el),
        "big-number" => parse_big_number(el),
        "cards" => parse_cards(el, counters),
        "price" => parse_price(el),
        "cta" => parse_cta(el),
        "toc" => parse_toc(el, counters),
        "figures" => parse_figures(el),
        "pagebreak" | "page-break" => Ok(Block::PageBreak),
        other => Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("unsupported block tag <{other}>"),
        )),
    }
}

fn parse_heading(
    el: &Element,
    counters: &mut Counters,
    default_level: u8,
) -> Result<Block, OfficeError> {
    let level = match el.attr("level") {
        None => default_level,
        Some(raw) => match raw.trim() {
            "1" => 1,
            "2" => 2,
            "3" => 3,
            _ => {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("<{} level=\"{raw}\"> must be 1, 2, or 3", el.tag),
                ));
            }
        },
    };
    Ok(Block::Heading {
        level,
        runs: parse_runs(el, counters)?,
    })
}

fn parse_paragraph(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let align = match el.attr("align").filter(|a| !a.is_empty()) {
        Some(a) if is_valid_align(a) => Some(a.to_string()),
        Some(a) => {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("<paragraph align=\"{a}\"> unknown alignment"),
            ));
        }
        None => None,
    };
    Ok(Block::Paragraph {
        align,
        runs: parse_runs(el, counters)?,
    })
}

fn parse_toc(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let raw = el.attr("levels").unwrap_or("3");
    let max_level = match raw.trim() {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        _ => {
            let best = raw
                .chars()
                .filter_map(|c| match c {
                    '1' => Some(1u8),
                    '2' => Some(2u8),
                    '3' => Some(3u8),
                    _ => None,
                })
                .max()
                .unwrap_or(3);
            counters.warn(
                format!("<toc levels=\"{raw}\">: expected 1, 2, or 3; using {best}"),
                ParseDiagnosticCode::Mended,
            );
            best
        }
    };
    let title = match el.attr("title") {
        Some(t) => {
            check_text(t, "<toc title>")?;
            Some(t.to_string())
        }
        None => None,
    };
    Ok(Block::Toc { title, max_level })
}

fn parse_figures(el: &Element) -> Result<Block, OfficeError> {
    let title = match el.attr("title") {
        Some(t) => {
            check_text(t, "<figures title>")?;
            Some(t.to_string())
        }
        None => None,
    };
    Ok(Block::Figures { title })
}

fn parse_image(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let src = el.attr("src").filter(|s| !s.is_empty()).ok_or_else(|| {
        OfficeError::parse(ParseErrorCode::Grammar, "<image> requires src attribute")
    })?;
    if !is_valid_image_src(src) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "<image src=\"{src}\"> must be https://…, http://…, data:image/…;base64,…, attachment:<uuid>, or /api/storage/proxy?key=…"
            ),
        ));
    }
    counters.images += 1;
    if counters.images > limits::MAX_IMAGES {
        return Err(OfficeError::parse(
            ParseErrorCode::Limit,
            format!("too many images (maximum {})", limits::MAX_IMAGES),
        ));
    }
    let fit = el.attr("fit").unwrap_or("cover");
    if !matches!(fit, "cover" | "contain") {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<image fit=\"{fit}\"> must be 'cover' or 'contain'"),
        ));
    }
    let max_width_pt = match el.attr("max-width-pt") {
        Some(raw) => {
            let v = raw
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0);
            let Some(v) = v else {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<image max-width-pt> requires a positive number",
                ));
            };
            Some(v)
        }
        None => None,
    };
    let alt = match el.attr("alt") {
        Some(a) => {
            check_text(a, "<image alt>")?;
            Some(a.to_string())
        }
        None => None,
    };
    let credit = match el.attr("credit") {
        Some(raw) => {
            let c = el.source_text(raw);
            if c.chars().count() > 160 {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    "<image credit> exceeds 160 characters",
                ));
            }
            Some(c.to_string())
        }
        None => None,
    };
    Ok(Block::Image {
        src: src.to_string(),
        fit: Some(fit.to_string()),
        alt,
        max_width_pt,
        credit,
    })
}

fn parse_diagram(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let diagram_type = el.attr("type").unwrap_or("").trim();
    if !is_valid_diagram_type(diagram_type) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<diagram type=\"{diagram_type}\"> requires a valid diagram type"),
        ));
    }
    let raw = el.text_content();
    let spec = el.source_text(&raw);
    if spec.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<diagram type=\"{diagram_type}\"> body cannot be empty"),
        ));
    }
    if spec.chars().count() > limits::MAX_DIAGRAM_SPEC_LEN {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "<diagram> spec exceeds {} characters",
                limits::MAX_DIAGRAM_SPEC_LEN
            ),
        ));
    }
    counters.diagrams += 1;
    if counters.diagrams > limits::MAX_DIAGRAMS {
        return Err(OfficeError::parse(
            ParseErrorCode::Limit,
            format!("too many diagrams (maximum {})", limits::MAX_DIAGRAMS),
        ));
    }
    Ok(Block::Diagram {
        diagram_type: diagram_type.to_string(),
        spec: spec.to_string(),
    })
}

fn parse_chart_spec(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let chart_type = el.attr("type").unwrap_or("").trim();
    if !is_valid_diagram_type(chart_type) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<chart type=\"{chart_type}\"> requires a valid chart type"),
        ));
    }
    let raw = el.text_content();
    let spec = el.source_text(&raw);
    if spec.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<chart type=\"{chart_type}\"> body cannot be empty"),
        ));
    }
    if spec.chars().count() > limits::MAX_CHART_SPEC_LEN {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "<chart> spec exceeds {} characters",
                limits::MAX_CHART_SPEC_LEN
            ),
        ));
    }
    counters.diagrams += 1;
    if counters.diagrams > limits::MAX_DIAGRAMS {
        return Err(OfficeError::parse(
            ParseErrorCode::Limit,
            format!(
                "too many diagrams and chart specs (maximum {})",
                limits::MAX_DIAGRAMS
            ),
        ));
    }
    Ok(Block::ChartSpec {
        chart_type: chart_type.to_string(),
        spec: spec.to_string(),
    })
}

fn parse_formula(el: &Element) -> Result<Block, OfficeError> {
    let raw = el.text_content();
    let latex = el.source_text(&raw);
    if latex.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<formula> body cannot be empty",
        ));
    }
    check_text(latex, "<formula>")?;
    let number = match el.attr("number").map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => {
            if !is_valid_formula_number(n) {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("<formula number=\"{n}\"> must look like 1, 2.3, or A.1"),
                ));
            }
            Some(n.to_string())
        }
        None => None,
    };
    Ok(Block::Formula {
        latex: latex.to_string(),
        number,
    })
}

fn parse_stat(el: &Element) -> Result<Block, OfficeError> {
    let value = el.attr("value").filter(|v| !v.is_empty());
    let label = el.attr("label").filter(|v| !v.is_empty());
    let (Some(value), Some(label)) = (value, label) else {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<stat> requires value and label attributes",
        ));
    };
    check_text(value, "<stat value>")?;
    check_text(label, "<stat label>")?;
    Ok(Block::Stat {
        value: value.to_string(),
        label: label.to_string(),
    })
}

fn parse_big_number(el: &Element) -> Result<Block, OfficeError> {
    let value = el
        .attr("value")
        .map(|v| el.source_text(v))
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            OfficeError::parse(
                ParseErrorCode::Grammar,
                "<big-number> requires value attribute",
            )
        })?;
    if value.chars().count() > 24 {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<big-number value> must be at most 24 characters",
        ));
    }
    let label = match el.attr("label") {
        Some(raw) => {
            let l = el.source_text(raw);
            check_text(l, "<big-number label>")?;
            Some(l.to_string())
        }
        None => None,
    };
    Ok(Block::BigNumber {
        value: value.to_string(),
        label,
    })
}

fn parse_cards(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let mut cards = Vec::new();
    for c in el.element_children() {
        if c.tag != "card" {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("expected <card> inside <cards>, got <{}>", c.tag),
            ));
        }
        counters.bump_node()?;
        let runs = parse_runs(c, counters)?;
        let title = match c.attr("title") {
            Some(raw) => {
                let t = c.source_text(raw);
                check_text(t, "<card title>")?;
                Some(t.to_string())
            }
            None => None,
        };
        if title.as_deref().unwrap_or("").is_empty()
            && runs.iter().all(|r| r.text.trim().is_empty())
        {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                "<card> cannot be empty: provide title or body text",
            ));
        }
        cards.push(Card { title, runs });
    }
    if cards.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<cards> requires at least one <card>",
        ));
    }
    if cards.len() > limits::MAX_CARDS {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("maximum {} <card> items in <cards>", limits::MAX_CARDS),
        ));
    }
    Ok(Block::Cards { cards })
}

fn parse_price(el: &Element) -> Result<Block, OfficeError> {
    let value = el
        .attr("value")
        .map(|v| el.source_text(v))
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            OfficeError::parse(ParseErrorCode::Grammar, "<price> requires value attribute")
        })?;
    check_text(value, "<price value>")?;
    let label = match el.attr("label") {
        Some(raw) => {
            let l = el.source_text(raw);
            check_text(l, "<price label>")?;
            Some(l.to_string())
        }
        None => None,
    };
    Ok(Block::Price {
        value: value.to_string(),
        label,
    })
}

fn parse_cta(el: &Element) -> Result<Block, OfficeError> {
    let raw = el.text_content();
    let text = if el.preserve_space {
        raw
    } else {
        collapse_whitespace(&raw)
    };
    if text.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<cta> cannot be empty",
        ));
    }
    if text.chars().count() > 80 {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<cta> must be at most 80 characters",
        ));
    }
    Ok(Block::Cta { text })
}
