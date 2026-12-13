use std::fs;
use std::path::Path;
use std::time::Duration;

use super::*;

fn tree(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for file in files {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    dir
}

fn paths(index: &FileIndex) -> Vec<&str> {
    index.paths().iter().map(|p| &**p).collect()
}

#[test]
fn the_walk_lists_the_whole_tree_sorted_with_directories_suffixed() {
    let dir = tree(&["src/ui/keys_palette.rs", "README.md", ".github/ci.yml"]);
    fs::write(dir.path().join(".gitignore"), "*.log\ntarget/\n").unwrap();
    fs::write(dir.path().join("debug.log"), "").unwrap();
    fs::create_dir_all(dir.path().join("target/debug")).unwrap();
    fs::write(dir.path().join("target/debug/bin"), "").unwrap();
    fs::create_dir_all(dir.path().join(".git/objects")).unwrap();
    fs::write(dir.path().join(".git/HEAD"), "").unwrap();

    let index = FileIndex::build(dir.path());
    assert_eq!(index.root(), dir.path());
    // Ignored paths and `.git` are out; dotfiles are in.
    assert_eq!(
        paths(&index),
        vec![
            ".github/",
            ".github/ci.yml",
            ".gitignore",
            "README.md",
            "src/",
            "src/ui/",
            "src/ui/keys_palette.rs",
        ]
    );
    assert!(index.contains("src/ui/keys_palette.rs"));
    assert!(index.contains("src/"));
    assert!(!index.contains("src"));
    assert!(!index.contains("debug.log"));
}

#[test]
fn the_walk_stops_at_the_entry_cap_and_the_time_budget() {
    let names: Vec<String> = (0..30).map(|i| format!("f{i:02}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dir = tree(&refs);
    assert_eq!(
        FileIndex::build_capped(dir.path(), 10, WALK_BUDGET).len(),
        10
    );
    assert!(FileIndex::build_capped(dir.path(), MAX_ENTRIES, Duration::ZERO).is_empty());
    assert_eq!(FileIndex::build(dir.path()).len(), 30);
}

#[test]
fn a_missing_root_is_an_empty_index() {
    let index = FileIndex::build(Path::new("/nonexistent/pled/file-index"));
    assert!(index.is_empty());
}

#[test]
fn top_keeps_the_best_few_and_counts_every_match() {
    let index = FileIndex::from_paths(
        "/r",
        &[
            "a/long/name.rs",
            "b.rs",
            "name.rs",
            "other.txt",
            "x/name.rs",
        ],
    );
    let score = |p: &str| p.ends_with(".rs").then(|| u32::from(p.contains("name")));
    let (hits, total) = index.top(2, score);
    assert_eq!(total, 4);
    // Equal scores: the shorter path first.
    assert_eq!(hits, vec![(1, "name.rs"), (1, "x/name.rs")]);
    let (all, _) = index.top(10, score);
    assert_eq!(
        all.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
        vec!["name.rs", "x/name.rs", "a/long/name.rs", "b.rs"]
    );
    assert_eq!(index.top(0, score), (vec![], 4));
}

#[test]
fn an_opening_asks_for_one_walk_and_a_missing_index_asks_until_it_lands() {
    let cwd = Path::new("/repo");
    let mut state = FileIndexState::default();
    // Nothing open: nothing walks.
    assert_eq!(state.claim_walk(cwd, false), None);
    // The opening walks once; staying open does not walk again.
    assert_eq!(state.claim_walk(cwd, true), Some(cwd.to_path_buf()));
    assert_eq!(state.claim_walk(cwd, true), None);
    state.finish_walk(FileIndex::from_paths("/repo", &["a.rs"]));
    assert!(state.ready_for(cwd).is_some());
    assert_eq!(state.claim_walk(cwd, true), None);
    // Closed and opened again: a refresh.
    assert_eq!(state.claim_walk(cwd, false), None);
    assert_eq!(state.claim_walk(cwd, true), Some(cwd.to_path_buf()));
    // A second opening while that walk runs waits for it, then walks.
    assert_eq!(state.claim_walk(cwd, false), None);
    assert_eq!(state.claim_walk(cwd, true), None);
    state.finish_walk(FileIndex::from_paths("/repo", &["a.rs"]));
    assert_eq!(state.claim_walk(cwd, true), Some(cwd.to_path_buf()));
    state.finish_walk(FileIndex::from_paths("/repo", &["a.rs"]));
    // Another cwd has no index: it walks while in use.
    let other = Path::new("/other");
    assert!(state.ready_for(other).is_none());
    assert_eq!(state.claim_walk(other, true), Some(other.to_path_buf()));
}

#[test]
fn a_finished_turn_walks_again_only_while_the_index_is_in_use() {
    let cwd = Path::new("/repo");
    let mut state = FileIndexState::default();
    assert_eq!(state.claim_walk(cwd, true), Some(cwd.to_path_buf()));
    state.finish_walk(FileIndex::from_paths("/repo", &[]));
    state.turn_ended();
    assert_eq!(state.claim_walk(cwd, true), Some(cwd.to_path_buf()));
    state.finish_walk(FileIndex::from_paths("/repo", &[]));
    assert_eq!(state.claim_walk(cwd, false), None);
    state.turn_ended();
    assert_eq!(state.claim_walk(cwd, false), None);
}
