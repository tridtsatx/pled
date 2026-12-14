//! OPC relationship parts (`*.rels`) and the PPTX slide order they define.
//!
//! A deck's order is the `p:sldIdLst` of `ppt/presentation.xml` resolved through
//! `ppt/_rels/presentation.xml.rels`; file names (`slide7.xml`) carry no order. A
//! slide's notes are whatever its own `.rels` points at with a `notesSlide` type.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::OfficeError;
use crate::ooxml::{self, Zip, attr_value};

const PRESENTATION: &str = "ppt/presentation.xml";
const PRESENTATION_RELS: &str = "ppt/_rels/presentation.xml.rels";

pub(crate) struct Relationship {
    pub id: String,
    pub kind: String,
    pub target: String,
}

pub(crate) fn parse_rels(xml: &str) -> Result<Vec<Relationship>, OfficeError> {
    let mut reader = Reader::from_str(xml);
    let mut rels = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"Relationship" => {
                if attr_value(&e, b"TargetMode").as_deref() == Some("External") {
                    continue;
                }
                if let (Some(id), Some(kind), Some(target)) = (
                    attr_value(&e, b"Id"),
                    attr_value(&e, b"Type"),
                    attr_value(&e, b"Target"),
                ) {
                    rels.push(Relationship { id, kind, target });
                }
            }
            Ok(Event::Eof) => return Ok(rels),
            Err(_) => return Err(OfficeError::Malformed("invalid relationships XML".into())),
            _ => {}
        }
    }
}

/// Resolve a relationship `target` against the directory of the source part.
pub(crate) fn resolve_target(base_dir: &str, target: &str) -> String {
    let target = target.replace('\\', "/");
    let mut parts: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => base_dir.split('/').filter(|s| !s.is_empty()).collect(),
    };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Value of the namespaced `r:id` attribute (the plain `id` attribute is a different one).
fn rel_id_attr(e: &BytesStart<'_>) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.prefix().is_some() && a.key.local_name().as_ref() == b"id")
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn slide_rel_ids(presentation_xml: &str, max_slides: usize) -> Result<Vec<String>, OfficeError> {
    let mut reader = Reader::from_str(presentation_xml);
    let mut ids = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"sldId" => {
                if ids.len() >= max_slides {
                    return Err(OfficeError::Limit(format!(
                        "presentation exceeds {max_slides} slide limit"
                    )));
                }
                if let Some(id) = rel_id_attr(&e) {
                    ids.push(id);
                }
            }
            Ok(Event::Eof) => return Ok(ids),
            Err(_) => return Err(OfficeError::Malformed("invalid presentation XML".into())),
            _ => {}
        }
    }
}

/// Slide part names in presentation order.
pub(crate) fn ordered_slide_parts(
    zip: &mut Zip<'_>,
    budget: &mut u64,
    max_slides: usize,
) -> Result<Vec<String>, OfficeError> {
    let presentation = ooxml::read_xml_with_budget(zip, PRESENTATION, budget)?;
    let rels = parse_rels(&ooxml::read_xml_with_budget(
        zip,
        PRESENTATION_RELS,
        budget,
    )?)?;
    slide_rel_ids(&presentation, max_slides)?
        .iter()
        .map(|rid| {
            rels.iter()
                .find(|r| &r.id == rid)
                .map(|r| resolve_target("ppt", &r.target))
                .ok_or_else(|| OfficeError::Malformed("slide relationship is missing".into()))
        })
        .collect()
}

/// The notes part a slide's own `.rels` points at, if any.
pub(crate) fn notes_part(
    zip: &mut Zip<'_>,
    slide: &str,
    budget: &mut u64,
) -> Result<Option<String>, OfficeError> {
    let (dir, file) = slide.rsplit_once('/').unwrap_or(("", slide));
    let rels_name = format!("{dir}/_rels/{file}.rels");
    let Some(xml) = ooxml::read_optional_xml_with_budget(zip, &rels_name, budget)? else {
        return Ok(None);
    };
    Ok(parse_rels(&xml)?
        .into_iter()
        .find(|r| r.kind.ends_with("/notesSlide"))
        .map(|r| resolve_target(dir, &r.target)))
}

#[cfg(test)]
#[path = "rels_tests.rs"]
mod rels_tests;
