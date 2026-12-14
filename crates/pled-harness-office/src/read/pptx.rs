//! PPTX → Markdown reader.
//!
//! Each slide becomes a `## Slide N` heading; text frames in slide and notes
//! XML parts are extracted under shared ZIP/XML budgets.
//!
//! Ported from plexify `apps/converter/src/parse_pptx.rs`.

use std::fmt::Write as _;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::OfficeError;
use crate::ooxml::{self, append_text};
use crate::rels;

pub fn to_markdown(bytes: &[u8]) -> Result<String, OfficeError> {
    to_markdown_with_limits(
        bytes,
        ooxml::MAX_ZIP_ENTRIES,
        ooxml::MAX_SLIDES,
        ooxml::MAX_TOTAL_XML_BYTES,
        ooxml::MAX_MARKDOWN_BYTES,
    )
}

pub(crate) fn to_markdown_with_limits(
    bytes: &[u8],
    max_entries: usize,
    max_slides: usize,
    mut xml_budget: u64,
    max_markdown: usize,
) -> Result<String, OfficeError> {
    let mut zip = ooxml::open_with_limits(bytes, max_entries)?;
    let slide_names = rels::ordered_slide_parts(&mut zip, &mut xml_budget, max_slides)?;

    let mut out = String::new();
    for (i, name) in slide_names.iter().enumerate() {
        let slide_num = i + 1;
        let _ = writeln!(out, "## Slide {slide_num}\n");
        let xml = ooxml::read_xml_with_budget(&mut zip, name, &mut xml_budget)?;
        let body = extract_text(&xml)?;
        if !body.trim().is_empty() {
            out.push_str(body.trim_end());
            out.push_str("\n\n");
        }

        if let Some(notes_name) = rels::notes_part(&mut zip, name, &mut xml_budget)?
            && let Some(nxml) =
                ooxml::read_optional_xml_with_budget(&mut zip, &notes_name, &mut xml_budget)?
        {
            let notes = extract_text(&nxml)?;
            let trimmed = notes.trim();
            if !trimmed.is_empty() {
                out.push_str("> Notes: ");
                out.push_str(&trimmed.replace('\n', " "));
                out.push_str("\n\n");
            }
        }
        ooxml::check_markdown_len(out.len(), max_markdown)?;
    }

    if out.is_empty() {
        out.push_str("[Empty presentation]\n");
    }
    Ok(out)
}

fn extract_text(xml: &str) -> Result<String, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut out = String::new();
    let mut current_para = String::new();
    let mut in_text = false;

    loop {
        match &reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"t" => in_text = true,
                b"p" => {
                    if !current_para.trim().is_empty() {
                        out.push_str(current_para.trim_end());
                        out.push('\n');
                    }
                    current_para.clear();
                }
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" => {
                    if !current_para.trim().is_empty() {
                        out.push_str(current_para.trim_end());
                        out.push('\n');
                    }
                    current_para.clear();
                }
                _ => {}
            },
            Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) if in_text => {
                append_text(e, &mut current_para);
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                return Err(OfficeError::Malformed("invalid pptx slide XML".into()));
            }
            _ => {}
        }
    }

    if !current_para.trim().is_empty() {
        out.push_str(current_para.trim_end());
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
#[path = "pptx_tests.rs"]
mod pptx_tests;
