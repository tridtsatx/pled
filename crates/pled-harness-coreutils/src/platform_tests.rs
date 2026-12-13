use std::path::Path;

use super::{display, is_hidden, join_display, separators, sort_names};

#[test]
fn display_keeps_unix_paths() {
    assert_eq!(display(Path::new("/tmp/a b.txt")), "/tmp/a b.txt");
    assert_eq!(join_display("/tmp", "x"), "/tmp/x");
    assert_eq!(join_display("/", "x"), "/x");
    assert_eq!(join_display("rel", "x"), "rel/x");
    assert_eq!(join_display("", "x"), "x");
}

#[test]
fn hidden_is_a_leading_dot_everywhere() {
    assert!(is_hidden(Path::new("."), ".git".as_ref()));
    assert!(!is_hidden(Path::new("."), "readme.md".as_ref()));
}

#[test]
fn sort_names_is_case_insensitive_on_windows() {
    let mut names = vec![
        "b.txt".to_string(),
        "A.txt".to_string(),
        "a.txt".to_string(),
    ];
    sort_names(&mut names);
    // Case-folded order on Windows (NTFS), byte order elsewhere; same result here.
    assert_eq!(names, ["A.txt", "a.txt", "b.txt"]);
}

#[test]
fn separators_follow_the_os() {
    if cfg!(windows) {
        assert_eq!(separators(), &['/', '\\']);
    } else {
        assert_eq!(separators(), &['/']);
    }
}
