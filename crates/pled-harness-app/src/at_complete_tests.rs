use std::fs;
use tempfile::tempdir;

use super::*;

fn paths(candidates: &[AtCandidate]) -> Vec<&str> {
    candidates.iter().map(|c| c.path.as_str()).collect()
}

#[test]
fn test_complete_at_path_respects_gitignore() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // Create files
    fs::write(root.join("visible.rs"), "pub fn foo() {}").unwrap();
    fs::write(root.join("ignored.log"), "secret log").unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    fs::create_dir(root.join(".git")).unwrap();

    let index = FileIndex::build(root);
    let candidates = complete_at_path("", &index);
    let paths = paths(&candidates);

    assert!(paths.contains(&"visible.rs"));
    assert!(!paths.contains(&"ignored.log"));
    assert!(!paths.contains(&".git/"));
    assert!(complete_at_path("ignored", &index).is_empty());
}

#[test]
fn test_complete_at_path_directories_suffix() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();
    fs::write(root.join("README.md"), "# Hello").unwrap();

    let index = FileIndex::build(root);
    let candidates = complete_at_path("", &index);
    // The bare `@` lists the top level, directories first.
    assert_eq!(paths(&candidates), vec!["src/", "README.md"]);
    assert!(candidates[0].is_dir);

    // An accepted directory lists what is under it, not itself.
    let sub_candidates = complete_at_path("src/", &index);
    assert_eq!(paths(&sub_candidates), vec!["src/main.rs"]);
    assert!(!sub_candidates[0].is_dir);
}

#[test]
fn a_fuzzy_query_finds_paths_at_any_depth() {
    let index = FileIndex::from_paths(
        "/repo",
        &[
            "crates/",
            "crates/pled-harness-tui/",
            "crates/pled-harness-tui/src/",
            "crates/pled-harness-tui/src/keys.rs",
            "crates/pled-harness-tui/src/keys_palette.rs",
            "crates/pled-harness-tui/src/keys_palette_tests.rs",
            "crates/pled-harness-tui/src/paste.rs",
        ],
    );
    let candidates = complete_at_path("keys_pal", &index);
    assert_eq!(
        paths(&candidates),
        vec![
            "crates/pled-harness-tui/src/keys_palette.rs",
            "crates/pled-harness-tui/src/keys_palette_tests.rs",
        ]
    );
    // Letters spread over the path match too; directories are candidates.
    let candidates = complete_at_path("tuisrc", &index);
    assert_eq!(candidates[0].path, "crates/pled-harness-tui/src/");
    assert!(candidates[0].is_dir);
}

#[test]
fn test_complete_at_path_capped() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    for i in 0..50 {
        fs::write(root.join(format!("file_{i:02}.txt")), "").unwrap();
    }

    let index = FileIndex::build(root);
    assert_eq!(complete_at_path("file_", &index).len(), MAX_AT_CANDIDATES);
    assert_eq!(complete_at_path("", &index).len(), MAX_AT_CANDIDATES);
}
