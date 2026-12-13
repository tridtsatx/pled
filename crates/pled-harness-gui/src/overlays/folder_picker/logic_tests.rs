use std::path::{Path, PathBuf};

use super::logic::{
    Activation, DirEntryItem, activation, completion_text, default_selection, filter_entries,
    initial_text, read_dir_capped, resolve_dir, split_typed, tab_completion,
};

fn item(name: &str, is_dir: bool) -> DirEntryItem {
    DirEntryItem {
        name: name.to_owned(),
        is_dir,
    }
}

fn sample() -> Vec<DirEntryItem> {
    vec![
        item(".git", true),
        item("src", true),
        item("target", true),
        item("Cargo.lock", false),
        item("Cargo.toml", false),
        item(".gitignore", false),
        item("README.md", false),
    ]
}

fn names(entries: &[DirEntryItem], found: &[super::logic::Match]) -> Vec<String> {
    found
        .iter()
        .map(|m| entries[m.index].name.clone())
        .collect()
}

#[test]
fn split_typed_cuts_after_the_last_slash() {
    assert_eq!(split_typed("/home/x/sr"), ("/home/x/", "sr"));
    assert_eq!(split_typed("/home/x/"), ("/home/x/", ""));
    assert_eq!(split_typed("foo"), ("", "foo"));
    assert_eq!(split_typed("~"), ("~/", ""));
    assert_eq!(split_typed("~/pro"), ("~/", "pro"));
}

#[test]
fn resolve_dir_expands_tilde_relative_and_dots() {
    let base = Path::new("/work/proj");
    let home = Path::new("/home/me");
    assert_eq!(
        resolve_dir("~/", base, Some(home)),
        PathBuf::from("/home/me")
    );
    assert_eq!(
        resolve_dir("~/a/b/", base, Some(home)),
        PathBuf::from("/home/me/a/b")
    );
    assert_eq!(
        resolve_dir("/abs/dir/", base, Some(home)),
        PathBuf::from("/abs/dir")
    );
    assert_eq!(
        resolve_dir("", base, Some(home)),
        PathBuf::from("/work/proj")
    );
    assert_eq!(
        resolve_dir("sub/", base, Some(home)),
        PathBuf::from("/work/proj/sub")
    );
    assert_eq!(
        resolve_dir("../x/./y/", base, None),
        PathBuf::from("/work/x/y")
    );
}

#[test]
fn empty_segment_lists_everything_but_dotfiles_in_listing_order() {
    let entries = sample();
    let found = filter_entries(&entries, "");
    assert_eq!(
        names(&entries, &found),
        ["src", "target", "Cargo.lock", "Cargo.toml", "README.md"]
    );
}

#[test]
fn dotfiles_appear_only_when_the_segment_starts_with_a_dot() {
    let entries = sample();
    assert_eq!(
        names(&entries, &filter_entries(&entries, ".")),
        [".git", ".gitignore"]
    );
    assert_eq!(
        names(&entries, &filter_entries(&entries, ".gitI")),
        [".gitignore"]
    );
    assert!(!names(&entries, &filter_entries(&entries, "g")).contains(&".git".to_owned()));
}

#[test]
fn prefix_matches_are_case_insensitive_and_precede_fuzzy_ones() {
    let entries = sample();
    let found = filter_entries(&entries, "car");
    assert_eq!(names(&entries, &found), ["Cargo.lock", "Cargo.toml"]);
    assert_eq!(found[0].highlights, vec![0..3]);
    // `tg` is not a prefix of anything; fuzzy finds `target`.
    assert_eq!(names(&entries, &filter_entries(&entries, "tg")), ["target"]);
    assert!(filter_entries(&entries, "zzz").is_empty());
}

#[test]
fn exact_case_prefix_outranks_a_case_insensitive_one() {
    let entries = vec![
        item("docker", true),
        item("Documents", true),
        item("Downloads", true),
        item("dotfiles", true),
        item("Do", true),
    ];
    // Exact-case prefix (shorter first) before the case-insensitive ones (shorter first).
    assert_eq!(
        names(&entries, &filter_entries(&entries, "Do")),
        ["Do", "Documents", "Downloads", "docker", "dotfiles"]
    );
    assert_eq!(
        names(&entries, &filter_entries(&entries, "do")),
        ["docker", "dotfiles", "Do", "Documents", "Downloads"]
    );
}

#[test]
fn first_match_is_preselected_only_with_a_segment() {
    assert_eq!(default_selection("", 5), 0);
    assert_eq!(default_selection("sr", 0), 0);
    assert_eq!(default_selection("sr", 2), 1);
}

#[test]
fn enter_on_the_first_row_opens_the_listed_directory() {
    let entries = sample();
    let found = filter_entries(&entries, "");
    let dir = Path::new("/home/x/proj");
    assert_eq!(
        activation(0, dir, "/home/x/proj/", &entries, &found),
        Activation::Open(dir.to_path_buf())
    );
}

#[test]
fn enter_on_a_folder_drills_in_and_on_a_file_does_nothing() {
    let entries = sample();
    let found = filter_entries(&entries, "");
    let dir = Path::new("/p");
    // row 1 = src (dir), row 3 = Cargo.lock (file)
    assert_eq!(
        activation(1, dir, "/p/", &entries, &found),
        Activation::Drill("/p/src/".to_owned())
    );
    assert_eq!(
        activation(3, dir, "/p/", &entries, &found),
        Activation::Nothing
    );
    assert_eq!(
        activation(99, dir, "/p/", &entries, &found),
        Activation::Nothing
    );
}

#[test]
fn tab_completes_the_selected_match_else_the_first() {
    let entries = sample();
    let found = filter_entries(&entries, "ca");
    // selected row 0 (open this directory) falls back to the first match.
    assert_eq!(
        tab_completion(0, "/p/", &entries, &found).as_deref(),
        Some("/p/Cargo.lock")
    );
    assert_eq!(
        tab_completion(2, "/p/", &entries, &found).as_deref(),
        Some("/p/Cargo.toml")
    );
    let found = filter_entries(&entries, "sr");
    assert_eq!(
        tab_completion(1, "/p/", &entries, &found).as_deref(),
        Some("/p/src/")
    );
    assert_eq!(
        tab_completion(0, "/p/", &entries, &filter_entries(&entries, "zzz")),
        None
    );
}

#[test]
fn completion_text_marks_folders_only() {
    assert_eq!(completion_text("/a/", &item("d", true)), "/a/d/");
    assert_eq!(completion_text("/a/", &item("f.rs", false)), "/a/f.rs");
}

#[test]
fn initial_text_ends_with_exactly_one_slash() {
    assert_eq!(initial_text(Path::new("/home/x/stater")), "/home/x/stater/");
    assert_eq!(initial_text(Path::new("/")), "/");
}

#[test]
fn read_dir_sorts_folders_first_and_caps() {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in ["b.txt", "A.txt", "z_dir", "a_dir"] {
        let path = dir.path().join(name);
        if name.ends_with("dir") {
            std::fs::create_dir(path).expect("mkdir");
        } else {
            std::fs::write(path, "").expect("write");
        }
    }
    let listing = read_dir_capped(dir.path(), 100).expect("read");
    let order: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, ["a_dir", "z_dir", "A.txt", "b.txt"]);
    assert!(!listing.truncated);

    let capped = read_dir_capped(dir.path(), 2).expect("read");
    assert_eq!(capped.entries.len(), 2);
    assert!(capped.truncated);
    assert!(read_dir_capped(&dir.path().join("missing"), 10).is_err());
}

#[test]
fn a_host_offers_its_recent_folders_once() {
    use super::logic::host_folders;
    let rows = host_folders(
        ["/srv/a", "/srv/b", "/srv/a", "/root"]
            .into_iter()
            .map(PathBuf::from),
    );
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["/srv/a", "/srv/b", "/root"]);
    assert!(rows.iter().all(|row| row.is_dir));
    let many = host_folders((0..80).map(|i| PathBuf::from(format!("/p/{i}"))));
    assert_eq!(many.len(), super::logic::MAX_HOST_FOLDERS);
}

#[test]
fn a_host_path_must_be_absolute() {
    use super::logic::host_path;
    assert_eq!(host_path(" /srv/app/ "), Some(PathBuf::from("/srv/app")));
    assert_eq!(
        host_path("/srv/app/../web/."),
        Some(PathBuf::from("/srv/web"))
    );
    assert_eq!(host_path("/"), Some(PathBuf::from("/")));
    for relative in ["", "src", "~/code", "./x"] {
        assert_eq!(host_path(relative), None, "{relative}");
    }
}

#[test]
fn enter_on_a_host_picker_opens_a_folder_and_never_drills() {
    use super::logic::{host_activation, host_folders};
    let rows = host_folders([PathBuf::from("/srv/app"), PathBuf::from("/srv/web")]);
    let found = filter_entries(&rows, "/srv/w");
    assert_eq!(names(&rows, &found), ["/srv/web"]);
    assert_eq!(
        host_activation(1, "/srv/w", &rows, &found),
        Activation::Open(PathBuf::from("/srv/web"))
    );
    // Row 0 is the typed path itself, when it can name a folder on the host.
    assert_eq!(
        host_activation(0, "/srv/new", &rows, &found),
        Activation::Open(PathBuf::from("/srv/new"))
    );
    assert_eq!(
        host_activation(0, "srv", &rows, &found),
        Activation::Nothing
    );
    assert_eq!(
        host_activation(9, "/srv", &rows, &found),
        Activation::Nothing
    );
    // Tab completes a recent folder.
    assert_eq!(
        tab_completion(1, "", &rows, &found).as_deref(),
        Some("/srv/web/")
    );
}
