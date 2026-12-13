#[cfg(unix)]
use std::os::unix::fs::symlink;

use super::*;

fn project_with(content: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".pled")).unwrap();
    std::fs::write(dir.path().join(PROJECT_FILE_REL), content).unwrap();
    dir
}

#[test]
fn missing_file_is_none() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load_project_file(dir.path()).unwrap().is_none());
}

#[test]
fn parses_every_list_and_hashes_the_bytes() {
    let text = br#"
deny_read = ["secrets"]
deny_write = ["docs/generated"]
allow_read = ["../assets"]
allow_write = ["../sibling"]
network_allow = ["crates.io"]
"#;
    let dir = project_with(text);
    let file = load_project_file(dir.path()).unwrap().unwrap();
    assert_eq!(file.rules.deny_read, ["secrets"]);
    assert_eq!(file.rules.deny_write, ["docs/generated"]);
    assert_eq!(file.rules.allow_read, ["../assets"]);
    assert_eq!(file.rules.allow_write, ["../sibling"]);
    assert_eq!(file.rules.network_allow, ["crates.io"]);
    assert!(file.rules.widens());
    assert_eq!(file.sha256.len(), 64);
    assert!(file.sha256.bytes().all(|b| b.is_ascii_hexdigit()));

    let same = load_project_file(project_with(text).path())
        .unwrap()
        .unwrap();
    assert_eq!(same.sha256, file.sha256);
    let edited = load_project_file(project_with(b"deny_read = []\n").path())
        .unwrap()
        .unwrap();
    assert_ne!(edited.sha256, file.sha256);
}

#[test]
fn narrowing_only_file_does_not_widen() {
    let dir = project_with(b"deny_read = [\"secrets\"]\n");
    let file = load_project_file(dir.path()).unwrap().unwrap();
    assert!(!file.rules.widens());
    assert!(!ProjectRules::default().widens());
}

#[test]
fn unknown_keys_are_an_error_not_silently_dropped() {
    let dir = project_with(b"deny_reads = [\"secrets\"]\n");
    let err = load_project_file(dir.path()).unwrap_err();
    assert!(matches!(err, ProjectFileError::Parse { .. }), "{err}");
    assert!(err.to_string().contains("line 1"), "{err}");
}

#[test]
fn parse_error_carries_no_source_excerpt() {
    let dir = project_with(b"allow_write = [\"TOPSECRETVALUE\"\n");
    let err = load_project_file(dir.path()).unwrap_err();
    assert!(!err.to_string().contains("TOPSECRETVALUE"), "{err}");
}

#[cfg(unix)]
#[test]
fn a_symlinked_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.toml");
    std::fs::write(&outside, "allow_write = [\"/\"]\n").unwrap();
    std::fs::create_dir_all(dir.path().join("p/.pled")).unwrap();
    symlink(&outside, dir.path().join("p").join(PROJECT_FILE_REL)).unwrap();
    assert!(matches!(
        load_project_file(&dir.path().join("p")),
        Err(ProjectFileError::NotRegular { .. })
    ));
}

#[test]
fn a_directory_in_its_place_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(PROJECT_FILE_REL)).unwrap();
    assert!(matches!(
        load_project_file(dir.path()),
        Err(ProjectFileError::NotRegular { .. })
    ));
}

#[test]
fn oversized_and_non_utf8_files_are_refused() {
    let big = vec![b'#'; MAX_PROJECT_FILE_BYTES as usize + 1];
    assert!(matches!(
        load_project_file(project_with(&big).path()),
        Err(ProjectFileError::TooLarge { .. })
    ));
    let at_limit = vec![b'#'; MAX_PROJECT_FILE_BYTES as usize];
    assert!(load_project_file(project_with(&at_limit).path()).is_ok());
    assert!(matches!(
        load_project_file(project_with(&[0xff, 0xfe, 0x00]).path()),
        Err(ProjectFileError::NotUtf8 { .. })
    ));
}
