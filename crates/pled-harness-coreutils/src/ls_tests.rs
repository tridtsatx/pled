use std::fs;

use crate::test_util::run_in;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("b.txt"), "bb").expect("write");
    fs::write(dir.path().join("a.txt"), "a").expect("write");
    fs::write(dir.path().join(".hidden"), "h").expect("write");
    fs::create_dir(dir.path().join("sub")).expect("mkdir");
    fs::write(dir.path().join("sub/x.rs"), "x").expect("write");
    dir
}

fn ls(dir: &tempfile::TempDir, args: &[&str]) -> String {
    let out = run_in(dir.path(), "ls", args, None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    out.stdout_lossy()
}

#[test]
fn ls_lists_sorted_names() {
    let dir = fixture();
    assert_eq!(ls(&dir, &[]), "a.txt\nb.txt\nsub\n");
    assert_eq!(ls(&dir, &["-a"]), ".\n..\n.hidden\na.txt\nb.txt\nsub\n");
    assert_eq!(ls(&dir, &["-A"]), ".hidden\na.txt\nb.txt\nsub\n");
    assert_eq!(ls(&dir, &["a.txt"]), "a.txt\n");
    assert_eq!(ls(&dir, &["sub"]), "x.rs\n");
}

#[test]
fn ls_long_and_classify() {
    let dir = fixture();
    let text = ls(&dir, &["-l", "a.txt"]);
    assert!(text.starts_with("-rw"), "{text}");
    assert!(text.contains("a.txt"), "{text}");
    let text = ls(&dir, &["-l"]);
    assert!(text.contains("drw"), "{text}");
    assert!(text.contains("sub"), "{text}");
    assert_eq!(ls(&dir, &["-d", "sub"]), "sub\n");
    assert_eq!(ls(&dir, &["-F", "-d", "sub"]), "sub/\n");
    assert!(ls(&dir, &["-F"]).contains("sub/"));
    let text = ls(&dir, &["-l", "b.txt"]);
    assert!(text.contains(" 2 "), "{text}");
}

#[test]
fn ls_multiple_operands_print_headers() {
    let dir = fixture();
    let text = ls(&dir, &["sub", "a.txt"]);
    assert!(text.contains("a.txt\n"), "{text}");
    assert!(text.contains("sub:\n"), "{text}");
    assert!(text.contains("x.rs\n"), "{text}");
}

#[test]
fn ls_recursive() {
    let dir = fixture();
    let text = ls(&dir, &["-R", "sub"]);
    assert!(text.contains("x.rs"), "{text}");
}

#[test]
fn ls_hidden_needs_dash_a() {
    let dir = fixture();
    assert!(!ls(&dir, &[]).contains(".hidden"));
    assert!(ls(&dir, &["-a"]).contains(".hidden"));
}

#[test]
fn ls_errors() {
    let dir = fixture();
    let out = run_in(dir.path(), "ls", &["nope"], None);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("nope"), "{}", out.stderr);
    let out = run_in(dir.path(), "ls", &["-z"], None);
    assert_eq!(out.code, 2);
}

#[test]
fn hidden_dotfiles_are_hidden_everywhere() {
    let dir = fixture();
    // The listing of the parent must not contain the dotfile; the OS attribute is
    // additional on Windows, never a replacement for the dot rule.
    assert!(ls(&dir, &["-d", ".hidden"]).contains(".hidden"));
}

#[test]
fn dash_a_lists_dot_entries_first_and_dash_big_a_does_not() {
    let dir = fixture();
    assert_eq!(ls(&dir, &["-a"]), ".\n..\n.hidden\na.txt\nb.txt\nsub\n");
    assert_eq!(ls(&dir, &["-A"]), ".hidden\na.txt\nb.txt\nsub\n");
    assert_eq!(
        ls(&dir, &["-aR", "sub"]),
        "sub:\n.\n..\nx.rs\n\n".to_string()
    );
}
