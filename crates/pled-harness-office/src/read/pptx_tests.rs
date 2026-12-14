use std::io::{Cursor, Write};

use super::{to_markdown, to_markdown_with_limits};
use crate::error::OfficeError;
use crate::ooxml;

fn slide_xml(text: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>
</p:sld>"#
    )
}

fn pptx(slides: &[(&str, Option<&str>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (idx, (body, notes)) in slides.iter().enumerate() {
        let n = idx + 1;
        zip.start_file(format!("ppt/slides/slide{n}.xml"), opts)
            .unwrap();
        zip.write_all(slide_xml(body).as_bytes()).unwrap();
        if let Some(note) = notes {
            zip.start_file(format!("ppt/notesSlides/notesSlide{n}.xml"), opts)
                .unwrap();
            zip.write_all(slide_xml(note).as_bytes()).unwrap();
        }
    }
    zip.finish().unwrap().into_inner()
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
fn rejects_xml_budget_and_slide_limit() {
    let bytes = pptx(&[(&"x".repeat(300), None), (&"y".repeat(300), None)]);
    let err = to_markdown_with_limits(
        &bytes,
        ooxml::MAX_ZIP_ENTRIES,
        1,
        ooxml::MAX_TOTAL_XML_BYTES,
    )
    .unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");

    let err = to_markdown_with_limits(&bytes, ooxml::MAX_ZIP_ENTRIES, ooxml::MAX_SLIDES, 400)
        .unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
}
