use super::*;

#[test]
fn every_key_the_mapping_can_return_has_an_embedded_icon() {
    for key in pled_harness_types::brand::icon_keys() {
        let bytes = brand_svg(key).unwrap_or_else(|| panic!("no embedded icon for {key}"));
        assert!(bytes.starts_with(b"<svg"), "{key}");
        assert!(
            std::str::from_utf8(bytes).is_ok_and(|s| s.contains("currentColor")),
            "{key} is not monochrome"
        );
    }
}

#[test]
fn unknown_keys_have_no_icon() {
    assert!(brand_svg("nope").is_none());
    assert!(brand_svg("../fonts/x").is_none());
}
