//! Post-pack DOCX ZIP patching for OOXML features `docx-rs` cannot emit directly:
//! footnote separators and table-cell footnote registration, `<w:tblHeader/>`,
//! `CT_SectPr` header/footer reference order, and unique `w14:paraId` values.
//!
//! Ported from plexify `apps/converter/src/docx.rs`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};

use crate::ast::Run;
use crate::error::OfficeError;

use super::{Notes, normalize_color};

const SEPARATOR_FOOTNOTE_ID: i32 = -1;
const CONTINUATION_FOOTNOTE_ID: i32 = 0;

const FOOTNOTES_PART: &str = "/word/footnotes.xml";
const FOOTNOTES_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml";
const FOOTNOTES_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const FOOTNOTES_REL_ID: &str = "rId8";

const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

pub(crate) fn repack(
    bytes: Vec<u8>,
    notes: &Notes<'_>,
    running: bool,
    headers: bool,
) -> Result<Vec<u8>, OfficeError> {
    let mut src = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| OfficeError::Render(format!("docx repack open failed: {e}")))?;
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let file_opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o755);
    let dir_opts = zip::write::SimpleFileOptions::default();

    let notes_used = notes.is_used();
    let part = footnotes_part(notes);
    let mut wrote_footnotes = false;
    for i in 0..src.len() {
        let mut entry = src
            .by_index(i)
            .map_err(|e| OfficeError::Render(format!("docx repack entry failed: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| OfficeError::Render(format!("docx repack entry name failed: {e}")))?
            .into_owned();
        if entry.is_dir() {
            out.add_directory(name.trim_end_matches('/'), dir_opts)
                .map_err(|e| OfficeError::Render(format!("docx repack dir failed: {e}")))?;
            continue;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        let patched = match name.as_str() {
            "word/footnotes.xml" if notes_used => {
                wrote_footnotes = true;
                Some(part.clone().into_bytes())
            }
            "[Content_Types].xml" if notes_used => declare_footnotes_part(&data),
            "word/_rels/document.xml.rels" if notes_used => relate_footnotes_part(&data),
            "word/settings.xml" if notes_used => declare_footnote_separators(&data),
            "word/document.xml" => {
                let headed = if headers {
                    repeat_table_headers(&data)
                } else {
                    None
                };
                let input = headed.as_deref().unwrap_or(&data);
                let ordered = if running {
                    order_section_references(input)
                } else {
                    None
                };
                let base = ordered.as_deref().unwrap_or(input);
                unique_para_ids(base).or(ordered).or(headed)
            }
            _ => None,
        };
        out.start_file(name.as_str(), file_opts)
            .map_err(|e| OfficeError::Render(format!("docx repack start_file failed: {e}")))?;
        out.write_all(patched.as_deref().unwrap_or(&data))?;
    }
    if notes_used && !wrote_footnotes {
        out.start_file("word/footnotes.xml", file_opts)
            .map_err(|e| OfficeError::Render(format!("docx repack footnotes failed: {e}")))?;
        out.write_all(part.as_bytes())?;
    }
    out.finish()
        .map(|c| c.into_inner())
        .map_err(|e| OfficeError::Render(format!("docx repack finish failed: {e}")))
}

fn repeat_table_headers(data: &[u8]) -> Option<Vec<u8>> {
    const TBL: &str = "<w:tbl>";
    const FIRST_ROW: &str = "<w:tr><w:trPr>";
    let s = std::str::from_utf8(data).ok()?;
    let mut out = String::with_capacity(s.len() + 64);
    let mut rest = s;
    let mut changed = false;
    while let Some(i) = rest.find(TBL) {
        let start = i + TBL.len();
        let end = rest[start..]
            .find("</w:tbl>")
            .map_or(rest.len(), |e| start + e);
        let table = &rest[start..end];
        out.push_str(&rest[..start]);
        match table.find(FIRST_ROW) {
            Some(at) if table.matches("<w:tr>").count() > 1 => {
                let cut = at + FIRST_ROW.len();
                out.push_str(&table[..cut]);
                out.push_str("<w:tblHeader />");
                out.push_str(&table[cut..]);
                changed = true;
            }
            _ => out.push_str(table),
        }
        rest = &rest[end..];
    }
    if !changed {
        return None;
    }
    out.push_str(rest);
    Some(out.into_bytes())
}

pub(crate) fn order_section_references(data: &[u8]) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(data).ok()?;
    let open = s.rfind("<w:sectPr>")?;
    let body_start = open + "<w:sectPr>".len();
    let end = s[body_start..].find("</w:sectPr>")? + body_start;
    let inner = &s[body_start..end];

    let mut refs = String::new();
    let mut rest = String::with_capacity(inner.len());
    let mut tail = inner;
    while let Some(i) = [
        tail.find("<w:headerReference "),
        tail.find("<w:footerReference "),
    ]
    .into_iter()
    .flatten()
    .min()
    {
        let Some(close) = tail[i..].find("/>") else {
            break;
        };
        let close = i + close + "/>".len();
        rest.push_str(&tail[..i]);
        refs.push_str(&tail[i..close]);
        tail = &tail[close..];
    }
    if refs.is_empty() {
        return None;
    }
    rest.push_str(tail);
    Some(format!("{}{refs}{rest}{}", &s[..body_start], &s[end..]).into_bytes())
}

fn footnotes_part(notes: &Notes<'_>) -> String {
    let mut s = String::with_capacity(1024);
    s.push_str(XML_DECL);
    let _ = write!(s, "<w:footnotes xmlns:w=\"{W_NS}\">");
    for (id, kind, mark) in [
        (SEPARATOR_FOOTNOTE_ID, "separator", "<w:separator />"),
        (
            CONTINUATION_FOOTNOTE_ID,
            "continuationSeparator",
            "<w:continuationSeparator />",
        ),
    ] {
        let _ = write!(
            s,
            "<w:footnote w:type=\"{kind}\" w:id=\"{id}\"><w:p><w:pPr>\
             <w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\" /></w:pPr>\
             <w:r>{mark}</w:r></w:p></w:footnote>"
        );
    }
    for (id, runs) in notes.bodies() {
        let _ = write!(
            s,
            "<w:footnote w:id=\"{id}\"><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\" /></w:pPr>\
             <w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\" /></w:rPr><w:footnoteRef /></w:r>\
             <w:r><w:t xml:space=\"preserve\"> </w:t></w:r>"
        );
        for r in *runs {
            s.push_str(&footnote_run_xml(r));
        }
        s.push_str("</w:p></w:footnote>");
    }
    s.push_str("</w:footnotes>");
    s
}

fn footnote_run_xml(r: &Run) -> String {
    let s = &r.style;
    let mut pr = String::new();
    if let Some(font) = &s.font {
        let f = escape_xml(font);
        let _ = write!(pr, "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" />");
    } else if s.mono.unwrap_or(false) {
        pr.push_str("<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" />");
    }
    if s.bold.unwrap_or(false) {
        pr.push_str("<w:b /><w:bCs />");
    }
    if s.italic.unwrap_or(false) {
        pr.push_str("<w:i /><w:iCs />");
    }
    if let Some(hex) = s.color.as_deref().and_then(normalize_color) {
        let _ = write!(pr, "<w:color w:val=\"{hex}\" />");
    }
    if let Some(size) = s.size {
        let half_points = (size * 2.0) as usize;
        let _ = write!(
            pr,
            "<w:sz w:val=\"{half_points}\" /><w:szCs w:val=\"{half_points}\" />"
        );
    }
    if s.underline.unwrap_or(false) {
        pr.push_str("<w:u w:val=\"single\" />");
    }
    if s.sup.unwrap_or(false) {
        pr.push_str("<w:vertAlign w:val=\"superscript\" />");
    }
    let text = escape_xml(&r.text);
    format!("<w:r><w:rPr>{pr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

pub(crate) fn unique_para_ids(data: &[u8]) -> Option<Vec<u8>> {
    const KEY: &str = "w14:paraId=\"";
    let s = std::str::from_utf8(data).ok()?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut next: u32 = 0x0001_0000;
    let mut changed = false;
    while let Some(i) = rest.find(KEY) {
        let start = i + KEY.len();
        let Some(len) = rest[start..].find('"') else {
            break;
        };
        let id = &rest[start..start + len];
        out.push_str(&rest[..start]);
        if seen.insert(id.to_string()) {
            out.push_str(id);
        } else {
            loop {
                next += 1;
                let candidate = format!("{next:08x}");
                if seen.insert(candidate.clone()) {
                    out.push_str(&candidate);
                    break;
                }
            }
            changed = true;
        }
        rest = &rest[start + len..];
    }
    if !changed {
        return None;
    }
    out.push_str(rest);
    Some(out.into_bytes())
}

fn declare_footnotes_part(data: &[u8]) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(data).ok()?;
    if s.contains(FOOTNOTES_PART) || !s.contains("</Types>") {
        return None;
    }
    let decl = format!(
        "<Override PartName=\"{FOOTNOTES_PART}\" ContentType=\"{FOOTNOTES_CONTENT_TYPE}\" /></Types>"
    );
    Some(s.replacen("</Types>", &decl, 1).into_bytes())
}

fn relate_footnotes_part(data: &[u8]) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(data).ok()?;
    if s.contains(FOOTNOTES_REL_TYPE) || !s.contains("</Relationships>") {
        return None;
    }
    let rel = format!(
        "<Relationship Id=\"{FOOTNOTES_REL_ID}\" Type=\"{FOOTNOTES_REL_TYPE}\" \
         Target=\"footnotes.xml\" /></Relationships>"
    );
    Some(s.replacen("</Relationships>", &rel, 1).into_bytes())
}

fn declare_footnote_separators(data: &[u8]) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(data).ok()?;
    if s.contains("<w:footnotePr>") {
        return None;
    }
    let pr = format!(
        "<w:footnotePr><w:footnote w:id=\"{SEPARATOR_FOOTNOTE_ID}\" />\
         <w:footnote w:id=\"{CONTINUATION_FOOTNOTE_ID}\" /></w:footnotePr>"
    );
    for anchor in ["<w:compat>", "</w:settings>"] {
        if s.contains(anchor) {
            return Some(s.replacen(anchor, &format!("{pr}{anchor}"), 1).into_bytes());
        }
    }
    None
}

pub(crate) fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}
