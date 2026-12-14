use super::{parse_rels, resolve_target, slide_rel_ids};

#[test]
fn targets_resolve_relative_to_the_source_directory() {
    assert_eq!(
        resolve_target("ppt", "slides/slide2.xml"),
        "ppt/slides/slide2.xml"
    );
    assert_eq!(
        resolve_target("ppt/slides", "../notesSlides/notesSlide3.xml"),
        "ppt/notesSlides/notesSlide3.xml"
    );
    assert_eq!(
        resolve_target("ppt/slides", "/ppt/slides/slide1.xml"),
        "ppt/slides/slide1.xml"
    );
}

#[test]
fn slide_ids_come_from_the_namespaced_attribute_in_list_order() {
    let xml = r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst>
        <p:sldId id="300" r:id="rId9"/><p:sldId id="256" r:id="rId2"/></p:sldIdLst></p:presentation>"#;
    assert_eq!(slide_rel_ids(xml, 10).unwrap(), ["rId9", "rId2"]);
    assert!(slide_rel_ids(xml, 1).is_err());
}

#[test]
fn external_relationships_are_skipped() {
    let xml = r#"<Relationships>
        <Relationship Id="rId1" Type="t/hyperlink" Target="https://x" TargetMode="External"/>
        <Relationship Id="rId2" Type="t/slide" Target="slides/slide1.xml"/></Relationships>"#;
    let rels = parse_rels(xml).unwrap();
    assert_eq!(rels.len(), 1);
    assert_eq!(rels[0].id, "rId2");
}
