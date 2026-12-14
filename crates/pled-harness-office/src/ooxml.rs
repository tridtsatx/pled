//! Shared bounded OOXML ZIP and XML helpers.
//!
//! Ported from plexify `apps/converter/src/ooxml.rs`.

use std::io::{Cursor, Read};

use quick_xml::events::{BytesStart, Event};

use crate::error::OfficeError;

/// Maximum input file size accepted by Office readers (20 MiB).
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Decompressed cap per XML part (64 MiB).
pub const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;

/// Total decompressed XML budget across all XML parts read from one package (64 MiB).
pub const MAX_TOTAL_XML_BYTES: u64 = 64 * 1024 * 1024;

/// Hard ceiling on ZIP central-directory entries accepted in an OOXML package.
pub const MAX_ZIP_ENTRIES: usize = 10_000;

/// Hard ceiling on slides enumerated from a PPTX package.
pub const MAX_SLIDES: usize = 500;

/// Maximum declared total uncompressed size in a ZIP archive (100 MiB).
pub const MAX_UNCOMPRESSED_BYTES: u64 = 100 * 1024 * 1024;

/// Maximum compression ratio allowed for ZIP entries over `RATIO_MIN_ENTRY`.
pub const MAX_COMPRESSION_RATIO: u64 = 200;

/// Entries smaller than 64 KiB are exempt from compression-ratio checks.
pub const RATIO_MIN_ENTRY: u64 = 64 * 1024;

pub type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// Enforce the 20 MiB raw input size limit.
pub fn check_file_size(bytes: &[u8]) -> Result<(), OfficeError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(OfficeError::Limit(format!(
            "file is {} bytes, exceeding the {MAX_FILE_BYTES} byte limit",
            bytes.len()
        )));
    }
    Ok(())
}

/// Open a ZIP archive while enforcing entry count, total declared size, and compression ratio.
pub fn open_with_limits(bytes: &[u8], max_entries: usize) -> Result<Zip<'_>, OfficeError> {
    check_file_size(bytes)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| OfficeError::Malformed("invalid zip container".into()))?;
    if zip.len() > max_entries {
        return Err(OfficeError::Limit(format!(
            "archive has {} zip entries, exceeding the {max_entries} entry limit",
            zip.len()
        )));
    }
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        let entry = zip
            .by_index_raw(i)
            .map_err(|_| OfficeError::Malformed("corrupt zip entry header".into()))?;
        let (size, packed) = (entry.size(), entry.compressed_size());
        total = total.saturating_add(size);
        if total > MAX_UNCOMPRESSED_BYTES {
            return Err(OfficeError::Limit(format!(
                "archive declared uncompressed size exceeds {MAX_UNCOMPRESSED_BYTES} bytes"
            )));
        }
        if size >= RATIO_MIN_ENTRY && size > packed.max(1).saturating_mul(MAX_COMPRESSION_RATIO) {
            return Err(OfficeError::Limit(
                "archive entry exceeds compression ratio limit".into(),
            ));
        }
    }
    Ok(zip)
}

pub(crate) fn numbered_slide_parts_with_limit(
    zip: &Zip<'_>,
    max_slides: usize,
) -> Result<Vec<String>, OfficeError> {
    if zip.len() > MAX_ZIP_ENTRIES {
        return Err(OfficeError::Limit("too many zip entries".into()));
    }
    let mut names = Vec::new();
    for name in zip.file_names() {
        let name = name.map_err(|_| OfficeError::Malformed("invalid zip entry name".into()))?;
        if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") {
            if names.len() >= max_slides {
                return Err(OfficeError::Limit(format!(
                    "presentation exceeds {max_slides} slide limit"
                )));
            }
            names.push(name.into_owned());
        }
    }
    names.sort_by_key(|name| {
        name.trim_start_matches("ppt/slides/slide")
            .trim_end_matches(".xml")
            .parse::<usize>()
            .unwrap_or(usize::MAX)
    });
    Ok(names)
}

fn normalise_part_name(name: &str) -> String {
    let name = name.replace('\\', "/");
    name.strip_prefix('/').unwrap_or(&name).to_string()
}

fn read_entry_xml_with_budget<R: Read>(
    entry: &mut R,
    budget: &mut u64,
) -> Result<String, OfficeError> {
    let cap = (*budget).min(MAX_XML_BYTES);
    let mut raw = Vec::new();
    Read::take(entry, cap.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|_| OfficeError::Malformed("failed to read xml part".into()))?;
    let len = raw.len() as u64;
    if len > cap {
        return Err(OfficeError::Limit("xml size limit exceeded".into()));
    }
    *budget -= len;
    let raw = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
    Ok(String::from_utf8_lossy(raw).into_owned())
}

/// Read a required XML part while enforcing the shared decompressed byte budget.
pub fn read_xml_with_budget(
    zip: &mut Zip<'_>,
    name: &str,
    budget: &mut u64,
) -> Result<String, OfficeError> {
    let name = normalise_part_name(name);
    let mut entry = zip
        .by_name(&name)
        .map_err(|_| OfficeError::Malformed("missing required xml part".into()))?;
    read_entry_xml_with_budget(&mut entry, budget)
}

/// Read an optional XML part; returns `Ok(None)` if absent while still propagating size-limit errors.
pub fn read_optional_xml_with_budget(
    zip: &mut Zip<'_>,
    name: &str,
    budget: &mut u64,
) -> Result<Option<String>, OfficeError> {
    let name = normalise_part_name(name);
    let mut entry = match zip.by_name(&name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(OfficeError::Malformed("failed to open xml part".into())),
    };
    read_entry_xml_with_budget(&mut entry, budget).map(Some)
}

/// Append character data and predefined/numeric XML entity references without expanding DTD entities.
pub(crate) fn append_text(event: &Event<'_>, out: &mut String) {
    match event {
        Event::Text(text) => {
            if let Ok(text) = text.decode() {
                out.push_str(&text);
            }
        }
        Event::GeneralRef(reference) => {
            if let Ok(Some(ch)) = reference.resolve_char_ref() {
                out.push(ch);
            } else if let Ok(name) = reference.decode()
                && let Some(text) = quick_xml::escape::resolve_xml_entity(&name)
            {
                out.push_str(text);
            }
        }
        _ => {}
    }
}

pub(crate) fn attr_value(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

#[cfg(test)]
#[path = "ooxml_tests.rs"]
mod ooxml_tests;
