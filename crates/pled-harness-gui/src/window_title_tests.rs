use super::*;

#[test]
fn every_seed_gives_the_product_name_and_a_line() {
    let en = pled_harness_i18n::Localizer::builtin();
    for seed in 0..(LINE_COUNT as u64 * 2) {
        let title = title(seed);
        assert!(title.starts_with("Pled Harness: "), "{title}");
        assert!(title.len() > "Pled Harness: ".len());
    }
    // Lines are short enough for a window list and contain no em-dash.
    for key in LINE_KEYS {
        let line = en.get(key, &[]).unwrap_or_else(|| panic!("{key} in en"));
        assert!(line.len() <= 48, "{line}");
        assert!(!line.contains('\u{2014}'), "{line}");
    }
}

#[test]
fn a_remote_window_names_its_host_first() {
    let title = super::remote_title("vps");
    assert!(title.starts_with("vps (remote)"), "{title}");
    assert!(title.contains(super::PRODUCT));
}
