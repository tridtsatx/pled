//! Minimal owned XML DOM built with `quick-xml` for the Office DSL parser.

use std::collections::HashSet;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::{OfficeError, ParseErrorCode};

const MAX_DOM_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub(crate) enum Node {
    Element(Element),
    Text(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Element {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub preserve_space: bool,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }

    pub fn element_children(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(el) => Some(el),
            Node::Text(_) => None,
        })
    }

    pub fn has_element_children(&self) -> bool {
        self.children.iter().any(|n| matches!(n, Node::Element(_)))
    }

    pub fn has_direct_nonblank_text(&self) -> bool {
        self.children.iter().any(|n| match n {
            Node::Text(t) => !t.trim().is_empty(),
            Node::Element(_) => false,
        })
    }

    pub fn text_content(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(t) => out.push_str(t),
                Node::Element(el) => el.collect_text(out),
            }
        }
    }

    pub fn source_text<'a>(&self, value: &'a str) -> &'a str {
        if self.preserve_space {
            value
        } else {
            value.trim()
        }
    }
}

fn build_element(
    e: &BytesStart<'_>,
    decoder: quick_xml::Decoder,
    parent_preserve: bool,
) -> Result<Element, OfficeError> {
    let tag = std::str::from_utf8(e.name().as_ref())
        .map_err(|err| {
            OfficeError::parse(
                ParseErrorCode::XmlSyntax,
                format!("invalid UTF-8 tag: {err}"),
            )
        })?
        .to_string();

    let mut attrs = Vec::new();
    let mut seen = HashSet::new();
    let mut preserve_space = parent_preserve;

    for attr_res in e.attributes() {
        let attr = attr_res.map_err(|err| {
            OfficeError::parse(
                ParseErrorCode::XmlSyntax,
                format!("malformed XML attribute: {err}"),
            )
        })?;
        let key = std::str::from_utf8(attr.key.as_ref())
            .map_err(|err| {
                OfficeError::parse(
                    ParseErrorCode::XmlSyntax,
                    format!("invalid UTF-8 attribute name: {err}"),
                )
            })?
            .to_string();
        if !seen.insert(key.clone()) {
            return Err(OfficeError::parse(
                ParseErrorCode::XmlSyntax,
                format!("duplicate attribute '{key}' on <{tag}>"),
            ));
        }
        let val = attr
            .decoded_and_normalized_value(Default::default(), decoder)
            .map_err(|err| {
                OfficeError::parse(
                    ParseErrorCode::XmlSyntax,
                    format!("invalid entity in attribute '{key}': {err}"),
                )
            })?
            .into_owned();
        if key == "xml:space" {
            preserve_space = val == "preserve";
        }
        attrs.push((key, val));
    }

    Ok(Element {
        tag,
        attrs,
        children: Vec::new(),
        preserve_space,
    })
}

fn push_text(stack: &mut [Element], chunk: &str) -> Result<(), OfficeError> {
    if chunk.is_empty() {
        return Ok(());
    }
    if let Some(top) = stack.last_mut() {
        if let Some(Node::Text(last)) = top.children.last_mut() {
            last.push_str(chunk);
        } else {
            top.children.push(Node::Text(chunk.to_string()));
        }
        Ok(())
    } else if chunk.trim().is_empty() {
        Ok(())
    } else {
        Err(OfficeError::parse(
            ParseErrorCode::XmlSyntax,
            "unexpected character data outside root element",
        ))
    }
}

/// Parse well-formed XML into an owned DOM tree. Rejects DTDs, unclosed tags, and multiple roots.
pub(crate) fn parse_xml(xml: &str) -> Result<Element, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if stack.is_empty() && root.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::XmlSyntax,
                        "multiple root elements in XML document",
                    ));
                }
                if stack.len() >= MAX_DOM_DEPTH {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!("XML nesting exceeds maximum depth ({MAX_DOM_DEPTH})"),
                    ));
                }
                let parent_preserve = stack.last().is_some_and(|el| el.preserve_space);
                stack.push(build_element(&e, reader.decoder(), parent_preserve)?);
            }
            Ok(Event::Empty(e)) => {
                if stack.is_empty() && root.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::XmlSyntax,
                        "multiple root elements in XML document",
                    ));
                }
                let parent_preserve = stack.last().is_some_and(|el| el.preserve_space);
                let el = build_element(&e, reader.decoder(), parent_preserve)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(el));
                } else {
                    root = Some(el);
                }
            }
            Ok(Event::End(_)) => {
                let Some(finished) = stack.pop() else {
                    return Err(OfficeError::parse(
                        ParseErrorCode::XmlSyntax,
                        "unexpected closing XML tag",
                    ));
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(finished));
                } else {
                    root = Some(finished);
                }
            }
            Ok(Event::Text(t)) => {
                let decoded = t.decode().map_err(|err| {
                    OfficeError::parse(
                        ParseErrorCode::XmlSyntax,
                        format!("invalid XML text: {err}"),
                    )
                })?;
                push_text(&mut stack, &decoded)?;
            }
            Ok(Event::CData(c)) => {
                let decoded = c.decode().map_err(|err| {
                    OfficeError::parse(
                        ParseErrorCode::XmlSyntax,
                        format!("invalid XML CDATA: {err}"),
                    )
                })?;
                push_text(&mut stack, &decoded)?;
            }
            Ok(Event::GeneralRef(reference)) => {
                if let Ok(Some(ch)) = reference.resolve_char_ref() {
                    let mut buf = [0u8; 4];
                    push_text(&mut stack, ch.encode_utf8(&mut buf))?;
                } else {
                    let name = reference.decode().map_err(|err| {
                        OfficeError::parse(
                            ParseErrorCode::XmlSyntax,
                            format!("invalid XML entity reference: {err}"),
                        )
                    })?;
                    let Some(resolved) = quick_xml::escape::resolve_xml_entity(&name) else {
                        return Err(OfficeError::parse(
                            ParseErrorCode::XmlSyntax,
                            format!("unknown XML entity '&{name};'"),
                        ));
                    };
                    push_text(&mut stack, resolved)?;
                }
            }
            Ok(Event::DocType(_)) => {
                return Err(OfficeError::parse(
                    ParseErrorCode::XmlSyntax,
                    "DOCTYPE declarations are not allowed",
                ));
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(OfficeError::parse(
                    ParseErrorCode::XmlSyntax,
                    format!("XML syntax error: {err}"),
                ));
            }
        }
    }

    if let Some(unclosed) = stack.last() {
        return Err(OfficeError::parse(
            ParseErrorCode::XmlSyntax,
            format!("unclosed XML tag <{}>", unclosed.tag),
        ));
    }

    root.ok_or_else(|| OfficeError::parse(ParseErrorCode::Grammar, "empty XML document"))
}
