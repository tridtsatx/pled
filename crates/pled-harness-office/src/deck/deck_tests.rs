use crate::ast::Doc;
use crate::dsl::parse_dsl;
use crate::frames::Frame;

use super::layout_presentation_for_export;

#[test]
fn lays_out_standard_slide_layouts_into_positioned_frames() {
    let xml = r##"
    <presentation theme="ocean" brand="Acme" accent="#ff5500">
      <slide layout="title">
        <eyebrow>Q4</eyebrow>
        <title>Roadmap</title>
        <subtitle>Next quarter</subtitle>
      </slide>
      <slide layout="two-column">
        <title>Compare</title>
        <column><paragraph>Left col</paragraph></column>
        <column><list type="number"><item>One</item><item>Two</item></list></column>
      </slide>
      <slide layout="quote">
        <quote author="Someone">Simplicity scales.</quote>
      </slide>
      <slide layout="content">
        <title>Offer</title>
        <big-number value="99%" label="Uptime"/>
        <cards><card title="Fast">Low latency</card><card title="Safe">Bounded</card></cards>
        <price value="$49" label="Pro"/>
        <cta>Start Now</cta>
      </slide>
    </presentation>
    "##;
    let parsed = parse_dsl(xml).expect("parse deck");
    let laid = layout_presentation_for_export(&parsed.doc);
    let Doc::Presentation { slides, .. } = laid else {
        panic!("expected presentation");
    };
    assert_eq!(slides.len(), 4);
    for (idx, slide) in slides.iter().enumerate() {
        let frames = slide.frames.as_deref().expect("laid out frames");
        assert!(!frames.is_empty(), "slide {idx} should emit frames");
        assert!(
            matches!(frames.first(), Some(Frame::Shape(s)) if s.role == "background"),
            "slide {idx} starts with background shape"
        );
    }
    // Footer appears on slide 2+, not slide 1.
    assert!(
        !slides[0]
            .frames
            .as_ref()
            .unwrap()
            .iter()
            .any(|f| matches!(f, Frame::Text(t) if t.role == "footer-counter"))
    );
    assert!(
        slides[1]
            .frames
            .as_ref()
            .unwrap()
            .iter()
            .any(|f| matches!(f, Frame::Text(t) if t.role == "footer-counter"))
    );
}
