use super::*;

#[test]
fn the_user_agent_names_product_version_system_and_variant() {
    assert_eq!(
        format_user_agent("Pled-Harness", "1.2.0", "linux", "x86_64", Some("v4")),
        "Pled-Harness/1.2.0 (linux; x86_64-v4)"
    );
    assert_eq!(
        format_user_agent("Pled-Harness", "1.2.0", "macos", "aarch64", None),
        "Pled-Harness/1.2.0 (macos; aarch64)"
    );
    assert_eq!(
        format_user_agent("Pled-Harness", "1.2.0", "linux", "x86_64", Some("")),
        "Pled-Harness/1.2.0 (linux; x86_64)"
    );
    assert!(user_agent().starts_with("Pled-Harness/"));
}
