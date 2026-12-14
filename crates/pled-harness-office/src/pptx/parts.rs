//! Static OOXML package scaffolding and manifests for `.pptx`.
//!
//! Ported from plexify `apps/converter/src/pptx/parts.rs`.

use std::fmt::Write as _;

use super::color::escape_xml;

pub const THEME1: &str = include_str!("parts/theme1.xml");
pub const SLIDE_MASTER1: &str = include_str!("parts/slideMaster1.xml");
pub const NOTES_MASTER1: &str = include_str!("parts/notesMaster1.xml");
pub const SLIDE_LAYOUT1: &str = include_str!("parts/slideLayout1.xml");
pub const PRES_PROPS: &str = include_str!("parts/presProps.xml");
pub const TABLE_STYLES: &str = include_str!("parts/tableStyles.xml");
pub const VIEW_PROPS: &str = include_str!("parts/viewProps.xml");
const DEFAULT_TEXT_STYLE: &str = include_str!("parts/defaultTextStyle.xml");

const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const FIXED_TIMESTAMP: &str = "2000-01-01T00:00:00Z";

pub fn content_types(slides: usize) -> String {
    let mut s = String::with_capacity(2048 + slides * 220);
    s.push_str(XML_DECL);
    s.push_str(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
         <Default Extension=\"jpg\" ContentType=\"image/jpg\"/>\
         <Default Extension=\"png\" ContentType=\"image/png\"/>\
         <Default Extension=\"gif\" ContentType=\"image/gif\"/>\
         <Default Extension=\"svg\" ContentType=\"image/svg+xml\"/>",
    );
    let mut over = |part: &str, ct: &str| {
        let _ = write!(
            s,
            "<Override PartName=\"{part}\" ContentType=\"application/vnd.openxmlformats-{ct}\"/>"
        );
    };
    over(
        "/ppt/presentation.xml",
        "officedocument.presentationml.presentation.main+xml",
    );
    over(
        "/ppt/slideMasters/slideMaster1.xml",
        "officedocument.presentationml.slideMaster+xml",
    );
    over(
        "/ppt/slideLayouts/slideLayout1.xml",
        "officedocument.presentationml.slideLayout+xml",
    );
    over(
        "/ppt/notesMasters/notesMaster1.xml",
        "officedocument.presentationml.notesMaster+xml",
    );
    for i in 1..=slides {
        over(
            &format!("/ppt/slides/slide{i}.xml"),
            "officedocument.presentationml.slide+xml",
        );
        over(
            &format!("/ppt/notesSlides/notesSlide{i}.xml"),
            "officedocument.presentationml.notesSlide+xml",
        );
    }
    over(
        "/ppt/presProps.xml",
        "officedocument.presentationml.presProps+xml",
    );
    over(
        "/ppt/viewProps.xml",
        "officedocument.presentationml.viewProps+xml",
    );
    over("/ppt/theme/theme1.xml", "officedocument.theme+xml");
    over(
        "/ppt/tableStyles.xml",
        "officedocument.presentationml.tableStyles+xml",
    );
    over("/docProps/core.xml", "package.core-properties+xml");
    over(
        "/docProps/app.xml",
        "officedocument.extended-properties+xml",
    );
    s.push_str("</Types>");
    s
}

pub fn root_rels() -> String {
    format!(
        "{XML_DECL}<Relationships xmlns=\"{REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/extended-properties\" Target=\"docProps/app.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
         <Relationship Id=\"rId3\" Type=\"{REL_TYPE}/officeDocument\" Target=\"ppt/presentation.xml\"/>\
         </Relationships>"
    )
}

pub fn presentation(slides: usize, page: (i64, i64)) -> String {
    let (cx, cy) = page;
    let sld_ids: String = (0..slides)
        .map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 256 + i, i + 2))
        .collect();
    let notes_rid = slides + 2;
    format!(
        "{XML_DECL}<p:presentation \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:r=\"{REL_TYPE}\" \
         xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" \
         saveSubsetFonts=\"1\" autoCompressPictures=\"0\">\
         <p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
         <p:sldIdLst>{sld_ids}</p:sldIdLst>\
         <p:notesMasterIdLst><p:notesMasterId r:id=\"rId{notes_rid}\"/></p:notesMasterIdLst>\
         <p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"{cy}\" cy=\"{cx}\"/>\
         {DEFAULT_TEXT_STYLE}</p:presentation>"
    )
}

pub fn presentation_rels(slides: usize) -> String {
    let mut s = format!("{XML_DECL}<Relationships xmlns=\"{REL_NS}\">");
    let _ = write!(
        s,
        "<Relationship Id=\"rId1\" Type=\"{REL_TYPE}/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>"
    );
    for i in 1..=slides {
        let rid = i + 1;
        let _ = write!(
            s,
            "<Relationship Id=\"rId{rid}\" Type=\"{REL_TYPE}/slide\" Target=\"slides/slide{i}.xml\"/>"
        );
    }
    let n = slides + 2;
    let _ = write!(
        s,
        "<Relationship Id=\"rId{n}\" Type=\"{REL_TYPE}/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/presProps\" Target=\"presProps.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/viewProps\" Target=\"viewProps.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/theme\" Target=\"theme/theme1.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/tableStyles\" Target=\"tableStyles.xml\"/>\
         </Relationships>",
        n + 1,
        n + 2,
        n + 3,
        n + 4
    );
    s
}

pub fn slide_master_rels() -> String {
    format!(
        "{XML_DECL}<Relationships xmlns=\"{REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{REL_TYPE}/theme\" Target=\"../theme/theme1.xml\"/>\
         </Relationships>"
    )
}

pub fn slide_layout_rels() -> String {
    format!(
        "{XML_DECL}<Relationships xmlns=\"{REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/>\
         </Relationships>"
    )
}

pub fn notes_master_rels() -> String {
    format!(
        "{XML_DECL}<Relationships xmlns=\"{REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/theme\" Target=\"../theme/theme1.xml\"/>\
         </Relationships>"
    )
}

pub fn slide_rels(index: usize, media: &[String]) -> String {
    let mut s = format!("{XML_DECL}<Relationships xmlns=\"{REL_NS}\">");
    for (i, name) in media.iter().enumerate() {
        let rid = i + 1;
        let escaped = escape_xml(name);
        let _ = write!(
            s,
            "<Relationship Id=\"rId{rid}\" Type=\"{REL_TYPE}/image\" Target=\"../media/{escaped}\"/>"
        );
    }
    let n = media.len();
    let _ = write!(
        s,
        "<Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>\
         <Relationship Id=\"rId{}\" Type=\"{REL_TYPE}/notesSlide\" Target=\"../notesSlides/notesSlide{index}.xml\"/>\
         </Relationships>",
        n + 1,
        n + 2
    );
    s
}

pub fn notes_slide(index: usize, notes: &str) -> String {
    let escaped = escape_xml(notes);
    format!(
        "{XML_DECL}<p:notes xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:r=\"{REL_TYPE}\" \
         xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree>\
         <p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/>\
         <p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/>\
         <p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr>\
         </p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>\
         <a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{escaped}</a:t></a:r>\
         <a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></p:txBody></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Slide Number Placeholder 3\"/>\
         <p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph type=\"sldNum\" sz=\"quarter\" idx=\"10\"/></p:nvPr></p:nvSpPr><p:spPr/>\
         <p:txBody><a:bodyPr/><a:lstStyle/><a:p>\
         <a:fld id=\"{{F7021451-1387-4CA6-816F-3879F97B5CBC}}\" type=\"slidenum\">\
         <a:rPr lang=\"en-US\"/><a:t>{index}</a:t></a:fld><a:endParaRPr lang=\"en-US\"/></a:p>\
         </p:txBody></p:sp></p:spTree></p:cSld>\
         <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
    )
}

pub fn notes_slide_rels(index: usize) -> String {
    format!(
        "{XML_DECL}<Relationships xmlns=\"{REL_NS}\">\
         <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{REL_TYPE}/slide\" Target=\"../slides/slide{index}.xml\"/>\
         </Relationships>"
    )
}

pub fn app_props(slides: usize) -> String {
    let titles: String = (1..=slides)
        .map(|i| format!("<vt:lpstr>Slide {i}</vt:lpstr>"))
        .collect();
    let total_parts = slides + 3;
    format!(
        "{XML_DECL}<Properties \
         xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" \
         xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">\
         <TotalTime>0</TotalTime><Words>0</Words>\
         <Application>Pled</Application>\
         <PresentationFormat>On-screen Show (16:9)</PresentationFormat>\
         <Paragraphs>0</Paragraphs><Slides>{slides}</Slides><Notes>{slides}</Notes>\
         <HiddenSlides>0</HiddenSlides><MMClips>0</MMClips><ScaleCrop>false</ScaleCrop>\
         <HeadingPairs><vt:vector size=\"6\" baseType=\"variant\">\
         <vt:variant><vt:lpstr>Fonts Used</vt:lpstr></vt:variant><vt:variant><vt:i4>2</vt:i4></vt:variant>\
         <vt:variant><vt:lpstr>Theme</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant>\
         <vt:variant><vt:lpstr>Slide Titles</vt:lpstr></vt:variant>\
         <vt:variant><vt:i4>{slides}</vt:i4></vt:variant></vt:vector></HeadingPairs>\
         <TitlesOfParts><vt:vector size=\"{total_parts}\" baseType=\"lpstr\">\
         <vt:lpstr>Arial</vt:lpstr><vt:lpstr>Calibri</vt:lpstr><vt:lpstr>Office Theme</vt:lpstr>\
         {titles}</vt:vector></TitlesOfParts>\
         <Company>Pled</Company><LinksUpToDate>false</LinksUpToDate><SharedDoc>false</SharedDoc>\
         <HyperlinksChanged>false</HyperlinksChanged><AppVersion>16.0000</AppVersion></Properties>"
    )
}

pub fn core_props() -> String {
    format!(
        "{XML_DECL}<cp:coreProperties \
         xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>Presentation</dc:title><dc:creator>Pled</dc:creator>\
         <cp:lastModifiedBy>Pled</cp:lastModifiedBy><cp:revision>1</cp:revision>\
         <dcterms:created xsi:type=\"dcterms:W3CDTF\">{FIXED_TIMESTAMP}</dcterms:created>\
         <dcterms:modified xsi:type=\"dcterms:W3CDTF\">{FIXED_TIMESTAMP}</dcterms:modified>\
         </cp:coreProperties>"
    )
}
