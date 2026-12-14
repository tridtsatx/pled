//! XML DSL → canonical AST parser.
//!
//! Ported from plexify `packages/docs-engine/src/parser.ts`, `workbook.ts`,
//! and `deck/sourceFrames.ts`.

mod blocks;
mod document;
mod dom;
mod lists_tables;
mod presentation;
pub(crate) mod workbook;

use crate::ast::{Doc, Footnote, limits};
use crate::error::{OfficeError, ParseDiagnostic, ParseDiagnosticCode, ParseErrorCode};

use self::dom::Element;

/// Successful DSL parse output: canonical AST plus any non-fatal diagnostics.
#[derive(Debug, Clone)]
pub struct ParseOutput {
    pub doc: Doc,
    pub diagnostics: Vec<ParseDiagnostic>,
}

impl ParseOutput {
    pub fn warnings(&self) -> Vec<&str> {
        self.diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect()
    }

    pub fn has_blocking_diagnostics(&self) -> bool {
        self.diagnostics.iter().any(|d| d.blocking)
    }

    /// Fail when the source holds content the output would silently drop.
    pub fn ensure_nothing_dropped(&self) -> Result<(), OfficeError> {
        let dropped: Vec<&str> = self
            .diagnostics
            .iter()
            .filter(|d| d.blocking)
            .map(|d| d.message.as_str())
            .collect();
        if dropped.is_empty() {
            return Ok(());
        }
        Err(OfficeError::Validation(format!(
            "content would be dropped from the output: {}",
            dropped.join("; ")
        )))
    }
}

/// Per-parse mutable counters and diagnostic sink.
pub(crate) struct Counters {
    pub images: usize,
    pub diagrams: usize,
    pub nodes: usize,
    pub footnotes: Vec<Footnote>,
    pub allow_page_furniture: bool,
    pub diagnostics: Vec<ParseDiagnostic>,
}

impl Counters {
    fn new(allow_page_furniture: bool) -> Self {
        Self {
            images: 0,
            diagrams: 0,
            nodes: 0,
            footnotes: Vec::new(),
            allow_page_furniture,
            diagnostics: Vec::new(),
        }
    }

    pub fn warn(&mut self, message: impl Into<String>, code: ParseDiagnosticCode) {
        let message = message.into();
        if self.diagnostics.iter().any(|d| d.message == message) {
            return;
        }
        self.diagnostics.push(ParseDiagnostic {
            code,
            message,
            blocking: code == ParseDiagnosticCode::ContentDropped,
        });
    }

    pub fn warn_doc_only(&mut self, tag: &str) {
        self.warn(
            format!(
                "<{tag}> is not supported in presentations (headers, footers, footnotes, TOC, figures, and page breaks belong only in <document>) and was ignored"
            ),
            ParseDiagnosticCode::ContentDropped,
        );
    }

    pub fn bump_node(&mut self) -> Result<(), OfficeError> {
        self.nodes += 1;
        if self.nodes > limits::MAX_NODES {
            return Err(OfficeError::parse(
                ParseErrorCode::Limit,
                format!("too many nodes in document (maximum {})", limits::MAX_NODES),
            ));
        }
        Ok(())
    }
}

pub(crate) fn check_text(value: &str, where_label: &str) -> Result<(), OfficeError> {
    if value.chars().count() > limits::MAX_TEXT_LEN {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "text too long in {where_label} (maximum {} characters)",
                limits::MAX_TEXT_LEN
            ),
        ));
    }
    Ok(())
}

/// Parse an Office DSL XML string (`<document>`, `<presentation>`, or `<workbook>`).
pub fn parse_dsl(source: &str) -> Result<ParseOutput, OfficeError> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "DSL input is empty",
        ));
    }

    let escaped = escape_bare_markup(trimmed);
    let root = dom::parse_xml(&escaped)?;

    match root.tag.as_str() {
        "workbook" => {
            let doc = workbook::parse_workbook(&root)?;
            Ok(ParseOutput {
                doc,
                diagnostics: Vec::new(),
            })
        }
        "document" => {
            let mut counters = Counters::new(true);
            diagnose_source(&root, &root.tag, &mut counters)?;
            let doc = document::parse_document(&root, &mut counters)?;
            Ok(ParseOutput {
                doc,
                diagnostics: counters.diagnostics,
            })
        }
        "presentation" => {
            let mut counters = Counters::new(false);
            diagnose_source(&root, &root.tag, &mut counters)?;
            let doc = presentation::parse_presentation(&root, &mut counters)?;
            Ok(ParseOutput {
                doc,
                diagnostics: counters.diagnostics,
            })
        }
        other => Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("root tag must be <document>, <presentation>, or <workbook>, got <{other}>"),
        )),
    }
}

/// Escape bare `&` and bare `<` in text/attributes plus all `<` inside `<diagram>`, `<formula>`,
/// and JSON `<chart type="...">` bodies so strict XML parsing matches plexify's parser.
pub(crate) fn escape_bare_markup(input: &str) -> String {
    let body_escaped = escape_raw_bodies(input);
    let mut out = String::with_capacity(body_escaped.len());
    let bytes = body_escaped.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'&' if !starts_xml_entity(&body_escaped[i..]) => {
                out.push_str("&amp;");
                i += 1;
            }
            b'<' => {
                let next = bytes.get(i + 1).copied();
                let starts_markup =
                    matches!(next, Some(b'A'..=b'Z' | b'a'..=b'z' | b'/' | b'!' | b'?'));
                if starts_markup {
                    out.push('<');
                } else {
                    out.push_str("&lt;");
                }
                i += 1;
            }
            _ => {
                let ch = body_escaped[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn starts_xml_entity(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('&') else {
        return false;
    };
    let Some(semi) = rest.find(';') else {
        return false;
    };
    let name = &rest[..semi];
    if matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
        return true;
    }
    if let Some(hex) = name.strip_prefix("#x") {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(dec) = name.strip_prefix('#') {
        return !dec.is_empty() && dec.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

/// Escape `<` inside `<diagram>...</diagram>`, `<formula>...</formula>`, and
/// `<chart type="...">(without kind=)...</chart>` bodies before XML parsing.
fn escape_raw_bodies(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let tail = &rest[lt..];
        let matched = match_raw_open_tag(tail);
        let Some((open_end, close_tag)) = matched else {
            out.push('<');
            rest = &tail[1..];
            continue;
        };
        let open_slice = &tail[..open_end];
        let after_open = &tail[open_end..];
        if let Some(close_pos) = after_open.find(close_tag) {
            out.push_str(open_slice);
            let body = &after_open[..close_pos];
            out.push_str(&body.replace('<', "&lt;"));
            out.push_str(close_tag);
            rest = &after_open[close_pos + close_tag.len()..];
        } else {
            out.push_str(open_slice);
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

fn match_raw_open_tag(s: &str) -> Option<(usize, &'static str)> {
    for (tag, close) in [
        ("diagram", "</diagram>"),
        ("formula", "</formula>"),
        ("chart", "</chart>"),
    ] {
        let Some(after_name) = s.strip_prefix('<').and_then(|r| r.strip_prefix(tag)) else {
            continue;
        };
        let boundary = after_name.as_bytes().first().copied();
        if !matches!(boundary, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            continue;
        }
        let gt = find_tag_end(s)?;
        if gt >= 2 && s.as_bytes()[gt - 1] == b'/' {
            // Self-closing tag has no body.
            return None;
        }
        if tag == "chart" {
            let header = &s[..=gt];
            let has_type = has_attr_token(header, "type=");
            let has_kind = has_attr_token(header, "kind=");
            if !has_type || has_kind {
                return None;
            }
        }
        return Some((gt + 1, close));
    }
    None
}

fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

fn has_attr_token(tag_header: &str, attr_eq: &str) -> bool {
    let mut rest = tag_header;
    while let Some(pos) = rest.find(attr_eq) {
        if pos > 0 && rest.as_bytes()[pos - 1].is_ascii_whitespace() {
            return true;
        }
        rest = &rest[pos + attr_eq.len()..];
    }
    false
}

fn allowed_attrs_for(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "document" => &[
            "style",
            "font",
            "size",
            "width-pt",
            "height-pt",
            "margin-top-pt",
            "margin-right-pt",
            "margin-bottom-pt",
            "margin-left-pt",
            "body-size-pt",
            "line-height",
            "page-numbers",
            "font-family",
            "first-line-indent-pt",
            "text-align",
        ],
        "presentation" => &[
            "theme", "brand", "bg", "surface", "text", "muted", "accent", "accent2",
        ],
        "slide" => &["layout", "background"],
        "heading" | "title" => &["level"],
        "paragraph" | "header" | "footer" => &["align"],
        "list" | "bullets" => &["type"],
        "image" => &["src", "fit", "alt", "credit", "max-width-pt"],
        "chart" => &["kind", "type", "title"],
        "series" => &["name"],
        "diagram" => &["type"],
        "formula" => &["number"],
        "quote" => &["author"],
        "stat" | "big-number" | "price" => &["value", "label"],
        "card" | "figures" => &["title"],
        "toc" => &["title", "levels"],
        "span" => &[
            "font",
            "size",
            "color",
            "bold",
            "italic",
            "underline",
            "mono",
            "sup",
            "footnote-id",
        ],
        "footnote" => &["id"],
        _ => return None,
    })
}

fn is_container_tag(tag: &str) -> bool {
    matches!(
        tag,
        "document"
            | "presentation"
            | "slide"
            | "column"
            | "list"
            | "bullets"
            | "table"
            | "row"
            | "cards"
            | "footnotes"
    )
}

fn is_plain_text_tag(tag: &str) -> bool {
    matches!(
        tag,
        "notes" | "eyebrow" | "series" | "stat" | "big-number" | "price" | "cta"
    )
}

fn is_void_text_tag(tag: &str) -> bool {
    matches!(
        tag,
        "image" | "stat" | "big-number" | "price" | "toc" | "figures" | "pagebreak" | "page-break"
    )
}

fn diagnose_source(
    el: &Element,
    root_tag: &str,
    counters: &mut Counters,
) -> Result<(), OfficeError> {
    diagnose_element(el, None, root_tag, counters)
}

fn diagnose_element(
    el: &Element,
    parent_tag: Option<&str>,
    root_tag: &str,
    counters: &mut Counters,
) -> Result<(), OfficeError> {
    let allowed = allowed_attrs_for(&el.tag).unwrap_or(&[]);
    for (name, val) in &el.attrs {
        // Inline `data:` image payloads can exceed the prose text limit; bound them by image cap.
        let is_data_image_attr = (el.tag == "image" && name == "src" && val.starts_with("data:"))
            || (el.tag == "slide" && name == "background" && val.starts_with("image:data:"));
        if is_data_image_attr {
            if val.len() > 34_000_128 {
                return Err(OfficeError::parse(
                    ParseErrorCode::Limit,
                    "embedded data: image exceeds size limit",
                ));
            }
        } else {
            check_text(val, &format!("attribute {}.{}", el.tag, name))?;
        }
        if name != "xml:space" && !allowed.contains(&name.as_str()) {
            counters.warn(
                format!(
                    "attribute <{} {name}> is not supported and will be ignored",
                    el.tag
                ),
                ParseDiagnosticCode::Ignored,
            );
        }
    }

    if is_container_tag(&el.tag) && el.has_direct_nonblank_text() {
        counters.warn(
            format!(
                "text directly inside <{}> is not rendered; place it inside a text block",
                el.tag
            ),
            ParseDiagnosticCode::ContentDropped,
        );
    }
    if is_plain_text_tag(&el.tag) && el.has_element_children() {
        counters.warn(
            format!("nested markup inside <{}> is not supported", el.tag),
            ParseDiagnosticCode::ContentDropped,
        );
    }
    if is_void_text_tag(&el.tag) && !el.text_content().trim().is_empty() {
        counters.warn(
            format!(
                "text inside <{}> is not rendered; use attributes or a separate paragraph",
                el.tag
            ),
            ParseDiagnosticCode::ContentDropped,
        );
    }
    if root_tag == "presentation" && el.tag == "span" && el.has_attr("size") {
        counters.warn(
            "<span size> is controlled by slide layout and has no effect on slides",
            ParseDiagnosticCode::Ignored,
        );
    }
    if el.tag == "title" && parent_tag == Some("slide") && el.has_attr("level") {
        counters.warn(
            "<title level> has no effect on a slide title",
            ParseDiagnosticCode::Ignored,
        );
    }

    for child in el.element_children() {
        diagnose_element(child, Some(&el.tag), root_tag, counters)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "dsl_tests.rs"]
mod dsl_tests;
