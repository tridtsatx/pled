use super::*;

#[test]
fn statm_resident_pages_is_the_second_field() {
    assert_eq!(
        parse_statm_resident_pages("123456 789 12 3 0 4 0\n"),
        Some(789)
    );
    assert_eq!(parse_statm_resident_pages("123456"), None);
    assert_eq!(parse_statm_resident_pages("1 x 3"), None);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn own_process_has_a_plausible_resident_size() {
    let rss = rss_bytes(std::process::id()).expect("rss of this process");
    assert!(rss > 100 * 1024, "{rss}");
    assert!(rss < 64 * 1024 * 1024 * 1024, "{rss}");
}
