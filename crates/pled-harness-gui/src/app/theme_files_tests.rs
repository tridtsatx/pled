use super::*;

const ZED: &str = r##"{"themes":[
  {"name":"One Dark","appearance":"dark","style":{"editor.background":"#282c33ff","text":"#dce0e5ff"}},
  {"name":"One Light","appearance":"light","style":{"editor.background":"#fafafaff","text":"#383a41ff"}}
]}"##;

#[test]
fn import_writes_one_new_file_per_variant_and_never_overwrites() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = ThemeDir::new(temp.path().join("themes"));
    let source = temp.path().join("one.json");
    std::fs::write(&source, ZED).expect("write fixture");

    let first = import_file(&dir, &source).expect("imports");
    let names: Vec<_> = first.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["One Dark", "One Light"]);
    assert!(first[0].1.ends_with("one-dark.toml"));

    let second = import_file(&dir, &source).expect("imports again");
    assert!(
        second[0].1.ends_with("one-dark-2.toml"),
        "{:?}",
        second[0].1
    );
    let listed: Vec<_> = dir.list().into_iter().map(|t| t.id).collect();
    assert!(listed.contains(&"one-dark".to_owned()));
    assert!(listed.contains(&"one-light-2".to_owned()));
}

#[test]
fn import_rejects_bad_and_oversized_files_with_a_message() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = ThemeDir::new(temp.path().join("themes"));
    let bad = temp.path().join("bad.json");
    std::fs::write(&bad, "[]").expect("write");
    assert!(matches!(
        import_file(&dir, &bad),
        Err(ThemeError::Import(_))
    ));
    let huge = temp.path().join("huge.json");
    std::fs::write(&huge, vec![b' '; MAX_ZED_FILE_BYTES as usize + 1]).expect("write");
    assert!(matches!(
        import_file(&dir, &huge),
        Err(ThemeError::Invalid(_))
    ));
    let missing = temp.path().join("missing.json");
    assert!(matches!(
        import_file(&dir, &missing),
        Err(ThemeError::Read { .. })
    ));
}
