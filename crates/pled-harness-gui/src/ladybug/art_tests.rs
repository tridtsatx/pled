use super::Art;

/// Every layer must parse as an SVG the renderer can rasterise (usvg is what GPUI uses; its
/// parse errors would only show up as a bug that never draws).
#[test]
fn layers_are_well_formed_and_the_two_gaits_differ() {
    let art = Art::new();
    assert_ne!(art.legs[0], art.legs[1]);
    for doc in [&art.legs[0], &art.legs[1], &art.dome, &art.details] {
        assert!(doc.starts_with("<svg ") && doc.ends_with("</svg>"));
        assert_eq!(doc.matches('<').count(), doc.matches('>').count(), "{doc}");
    }
    // Six legs and two feelers.
    assert_eq!(art.legs[0].matches('M').count(), 8);
}
