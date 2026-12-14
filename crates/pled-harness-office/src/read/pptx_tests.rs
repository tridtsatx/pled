use std::io::{Cursor, Write};

use super::{to_markdown, to_markdown_with_limits};
use crate::error::OfficeError;
use crate::ooxml;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn slide_xml(text: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>
</p:sld>"#
    )
}

fn part(zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>, name: &str, body: &str) {
    zip.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(body.as_bytes()).unwrap();
}

/// Slide `i` lives in `slide{i+1}.xml` with notes in `notesSlide{i+101}.xml`; the deck shows the
/// slides in `order` (indices into `slides`).
fn pptx_ordered(slides: &[(&str, Option<&str>)], order: &[usize]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let ids: String = order
        .iter()
        .map(|i| format!(r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, 10 + i))
        .collect();
    part(
        &mut zip,
        "ppt/presentation.xml",
        &format!(
            r#"<p:presentation xmlns:p="p" xmlns:r="{REL}"><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"#
        ),
    );
    let rels: String = (0..slides.len())
        .map(|i| {
            format!(
                r#"<Relationship Id="rId{}" Type="{REL}/slide" Target="slides/slide{}.xml"/>"#,
                10 + i,
                i + 1
            )
        })
        .collect();
    part(
        &mut zip,
        "ppt/_rels/presentation.xml.rels",
        &format!("<Relationships>{rels}</Relationships>"),
    );
    for (idx, (body, notes)) in slides.iter().enumerate() {
        let n = idx + 1;
        part(
            &mut zip,
            &format!("ppt/slides/slide{n}.xml"),
            &slide_xml(body),
        );
        if let Some(note) = notes {
            part(
                &mut zip,
                &format!("ppt/slides/_rels/slide{n}.xml.rels"),
                &format!(
                    r#"<Relationships><Relationship Id="rId1" Type="{REL}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="{REL}/notesSlide" Target="../notesSlides/notesSlide{}.xml"/></Relationships>"#,
                    n + 100
                ),
            );
            part(
                &mut zip,
                &format!("ppt/notesSlides/notesSlide{}.xml", n + 100),
                &slide_xml(note),
            );
        }
    }
    zip.finish().unwrap().into_inner()
}

fn pptx(slides: &[(&str, Option<&str>)]) -> Vec<u8> {
    let order: Vec<usize> = (0..slides.len()).collect();
    pptx_ordered(slides, &order)
}

#[test]
fn extracts_slides_and_notes_in_order() {
    let bytes = pptx(&[("First", Some("Speaker note")), ("Second", None)]);
    assert_eq!(
        to_markdown(&bytes).unwrap(),
        "## Slide 1\n\nFirst\n\n> Notes: Speaker note\n\n## Slide 2\n\nSecond\n\n"
    );
}

#[test]
fn reordered_deck_follows_the_slide_list_and_notes_follow_their_slide() {
    // File slide1 is shown last; its notes file number matches no position.
    let bytes = pptx_ordered(
        &[
            ("Alpha", Some("note-A")),
            ("Beta", None),
            ("Gamma", Some("note-G")),
        ],
        &[2, 1, 0],
    );
    assert_eq!(
        to_markdown(&bytes).unwrap(),
        "## Slide 1\n\nGamma\n\n> Notes: note-G\n\n## Slide 2\n\nBeta\n\n## Slide 3\n\nAlpha\n\n> Notes: note-A\n\n"
    );
}

#[test]
fn rejects_xml_budget_slide_and_markdown_limits() {
    let bytes = pptx(&[(&"x".repeat(300), None), (&"y".repeat(300), None)]);
    let (entries, slides, xml, md) = (
        ooxml::MAX_ZIP_ENTRIES,
        ooxml::MAX_SLIDES,
        ooxml::MAX_TOTAL_XML_BYTES,
        ooxml::MAX_MARKDOWN_BYTES,
    );
    let err = to_markdown_with_limits(&bytes, entries, 1, xml, md).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");

    let err = to_markdown_with_limits(&bytes, entries, slides, 400, md).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");

    // Two 300-char slides cannot fit a 400-byte markdown cap.
    let err = to_markdown_with_limits(&bytes, entries, slides, xml, 400).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
}
