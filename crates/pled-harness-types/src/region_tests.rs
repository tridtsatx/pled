use super::is_region_block;

#[test]
fn http_451_is_always_a_block() {
    assert!(is_region_block(Some(451), ""));
    assert!(is_region_block(Some(451), "anything"));
}

#[test]
fn a_403_with_region_wording_is_a_block() {
    assert!(is_region_block(
        Some(403),
        r#"{"code":"permission_denied","message":"Devin is not available in your region."}"#
    ));
    assert!(is_region_block(
        Some(403),
        "Country, region, or territory not supported"
    ));
    assert!(is_region_block(Some(403), "User location is not supported"));
}

#[test]
fn unknown_status_decides_by_the_words() {
    assert!(is_region_block(
        None,
        "Devin is not available in your region."
    ));
    assert!(!is_region_block(None, "invalid api key"));
}

#[test]
fn a_plain_403_or_other_statuses_are_not_blocks() {
    assert!(!is_region_block(Some(403), "invalid api key"));
    assert!(!is_region_block(Some(401), "not available in your region"));
    assert!(!is_region_block(Some(400), "unsupported region id"));
    assert!(!is_region_block(Some(500), "not available in your region"));
}
