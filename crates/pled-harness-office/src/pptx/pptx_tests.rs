use std::io::{Cursor, Read};

use crate::dsl::parse_dsl;
use crate::error::OfficeError;

use super::render;

fn names(bytes: &[u8]) -> Vec<String> {
    let z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    z.file_names().map(|n| n.unwrap().into_owned()).collect()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn renders_presentation_with_valid_parts_rels_notes_and_chart() {
    let xml = r#"
    <presentation theme="midnight" brand="Acme">
      <slide layout="title">
        <title>Launch Deck</title>
        <subtitle>Overview</subtitle>
        <notes>Speak clearly</notes>
      </slide>
      <slide layout="content">
        <title>Metrics</title>
        <chart kind="line" title="Growth">
          <labels>Jan, Feb, Mar</labels>
          <series name="ARR">10, 20, 35</series>
        </chart>
      </slide>
    </presentation>
    "#;
    let parsed = parse_dsl(xml).expect("parse deck");
    let out1 = render(&parsed.doc).expect("render pptx");
    let out2 = render(&parsed.doc).expect("deterministic render");
    assert_eq!(out1, out2, "pptx bytes must be deterministic");

    let present = names(&out1);
    assert!(present.contains(&"[Content_Types].xml".to_string()));
    assert!(present.contains(&"ppt/presentation.xml".to_string()));
    assert!(present.contains(&"ppt/slides/slide1.xml".to_string()));
    assert!(present.contains(&"ppt/slides/slide2.xml".to_string()));
    assert!(
        present
            .iter()
            .any(|p| p.starts_with("ppt/media/") && p.ends_with(".png"))
    );
    assert!(part(&out1, "ppt/presentation.xml").contains("cx=\"12192000\" cy=\"6858000\""));
    assert!(part(&out1, "ppt/notesSlides/notesSlide1.xml").contains("Speak clearly"));
    assert!(part(&out1, "ppt/_rels/presentation.xml.rels").contains("slides/slide2.xml"));
}

#[test]
fn rejects_stage1_diagram_and_formula_on_slides() {
    let xml = r#"
    <presentation>
      <slide layout="content">
        <title>Math</title>
        <formula>a^2 + b^2 = c^2</formula>
      </slide>
    </presentation>
    "#;
    let parsed = parse_dsl(xml).expect("parse deck");
    assert!(matches!(
        render(&parsed.doc),
        Err(OfficeError::UnsupportedNode(_))
    ));
}
