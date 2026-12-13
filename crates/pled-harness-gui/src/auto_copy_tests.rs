use super::*;

#[test]
fn copies_only_non_empty_selections_when_enabled() {
    assert_eq!(
        text_to_copy(true, Some("hello".to_owned())),
        Some("hello".to_owned())
    );
    assert_eq!(text_to_copy(true, Some(String::new())), None);
    assert_eq!(text_to_copy(true, None), None);
    assert_eq!(text_to_copy(false, Some("hello".to_owned())), None);
}
