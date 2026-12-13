//! The files source over the project file index.

use pled_harness_types::Config;

use super::rank::{PER_CATEGORY_CAP, empty, rank};
use super::*;
use crate::file_index::FileIndex;

fn index() -> FileIndex {
    FileIndex::from_paths(
        "/repo",
        &[
            "crates/",
            "crates/pled-harness-tui/",
            "crates/pled-harness-tui/src/",
            "crates/pled-harness-tui/src/keys_palette.rs",
            "crates/pled-harness-tui/src/paste.rs",
            "src/a.rs",
        ],
    )
}

/// A state at `/repo` with user dirs under a temp dir, plus `index` when
/// given.
fn state_with(index: Option<FileIndex>) -> (AppState, tempfile::TempDir) {
    let mut state = AppState::new(Config::default(), "test".into(), 120, 23);
    let dir = tempfile::tempdir().expect("tempdir");
    state.paths = pled_harness_config::Paths::under(dir.path());
    state.cwd = std::path::PathBuf::from("/repo");
    if let Some(index) = index {
        state.file_index.finish_walk(index);
    }
    (state, dir)
}

#[test]
fn a_deep_path_ranks_from_the_index_with_its_letters_highlighted() {
    let index = index();
    let (hits, counts) = rank("keys_pal", &[], Some(&index));
    assert_eq!(counts[Category::File.index()], 1);
    let hit = &hits[0];
    let path = "crates/pled-harness-tui/src/keys_palette.rs";
    assert_eq!(hit.target, Target::File(path.into()));
    assert_eq!(hit.label, path);
    assert_eq!(hit.detail, format!("enter inserts @{path} into the prompt"));
    let start = path.find("keys_pal").unwrap();
    assert_eq!(hit.highlights, (start..start + 8).collect::<Vec<_>>());
}

#[test]
fn the_index_is_capped_in_the_list_but_counted_in_full() {
    let paths: Vec<String> = (0..PER_CATEGORY_CAP + 30)
        .map(|i| format!("m{i:03}/mod.rs"))
        .collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let index = FileIndex::from_paths("/repo", &refs);
    let (hits, counts) = rank("mod", &[], Some(&index));
    assert_eq!(counts[Category::File.index()], PER_CATEGORY_CAP + 30);
    assert_eq!(hits.len(), PER_CATEGORY_CAP);
    // The category word lists the files too.
    let (_, counts) = rank("files", &[], Some(&index));
    assert_eq!(counts[Category::File.index()], PER_CATEGORY_CAP + 30);
}

#[test]
fn touched_files_the_index_lists_are_not_listed_twice() {
    let (mut state, _dir) = state_with(Some(index()));
    let read = |path: &str| serde_json::json!({ "path": path });
    state
        .files
        .observe_tool_item("read", &read("/repo/src/a.rs"), 1);
    state
        .files
        .observe_tool_item("read", &read("/elsewhere/b.rs"), 2);
    let all = super::sources::collect(&state, &[]);
    let files: Vec<&str> = all
        .iter()
        .filter(|h| h.target.category() == Category::File)
        .map(|h| h.label.as_str())
        .collect();
    assert_eq!(files, vec!["/elsewhere/b.rs"]);

    let mut search = SearchState::open(&state);
    search.push_str("a.rs", &state);
    let found: Vec<&Target> = search
        .visible()
        .filter(|h| h.target.category() == Category::File)
        .map(|h| &h.target)
        .collect();
    assert_eq!(
        found
            .iter()
            .filter(|t| ***t == Target::File("src/a.rs".into()))
            .count(),
        1,
        "{found:?}"
    );
}

#[test]
fn a_file_opened_from_the_index_stays_a_recent() {
    let index = index();
    let mut recents = Recents::default();
    recents.push(Target::File("src/a.rs".into()));
    recents.push(Target::File("gone.rs".into()));
    let (hits, _) = empty(&[], &recents, Some(&index));
    let targets: Vec<&Target> = hits.iter().map(|h| &h.target).collect();
    assert_eq!(targets, vec![&Target::File("src/a.rs".into())]);
}

#[test]
fn an_index_landing_re_ranks_the_open_search() {
    let (mut state, _dir) = state_with(None);
    crate::keys_search::open(&mut state);
    for c in "paste.rs".chars() {
        crate::keys_search::handle_key(
            &mut state,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(c),
                crossterm::event::KeyModifiers::NONE,
            ),
        );
    }
    let listed = |state: &AppState| match &state.focus {
        crate::state::Focus::Overlay(crate::state::Overlay::Search { search }) => search
            .visible()
            .any(|h| h.target == Target::File("crates/pled-harness-tui/src/paste.rs".into())),
        other => panic!("search closed: {other:?}"),
    };
    assert!(!listed(&state));
    state.file_index.finish_walk(index());
    crate::keys_search::reindex(&mut state);
    assert!(listed(&state));
}
