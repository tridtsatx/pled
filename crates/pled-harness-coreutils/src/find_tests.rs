use std::fs;

use crate::test_util::run_in;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("sub")).expect("mkdir");
    fs::create_dir(dir.path().join("sub/deep")).expect("mkdir");
    fs::write(dir.path().join("a.rs"), "x").expect("write");
    fs::write(dir.path().join("b.txt"), "yy").expect("write");
    fs::write(dir.path().join("sub/c.rs"), "z").expect("write");
    fs::write(dir.path().join("sub/deep/d.rs"), "w").expect("write");
    dir
}

fn find(dir: &tempfile::TempDir, args: &[&str]) -> (Vec<String>, i32) {
    let out = run_in(dir.path(), "find", args, None);
    let lines = out.stdout_lossy().lines().map(String::from).collect();
    (lines, out.code)
}

#[test]
fn find_walks_depth_first() {
    let dir = fixture();
    let (lines, code) = find(&dir, &["."]);
    assert_eq!(code, 0);
    assert_eq!(
        lines,
        [
            ".",
            "./a.rs",
            "./b.txt",
            "./sub",
            "./sub/c.rs",
            "./sub/deep",
            "./sub/deep/d.rs"
        ]
    );
}

#[test]
fn find_filters_by_name_type_and_depth() {
    let dir = fixture();
    let (lines, _) = find(&dir, &[".", "-name", "*.rs"]);
    assert_eq!(lines, ["./a.rs", "./sub/c.rs", "./sub/deep/d.rs"]);
    let (lines, _) = find(&dir, &[".", "-type", "d"]);
    assert_eq!(lines, [".", "./sub", "./sub/deep"]);
    let (lines, _) = find(&dir, &[".", "-maxdepth", "1"]);
    assert_eq!(lines, [".", "./a.rs", "./b.txt", "./sub"]);
    let (lines, _) = find(&dir, &[".", "-mindepth", "2", "-type", "f"]);
    assert_eq!(lines, ["./sub/c.rs", "./sub/deep/d.rs"]);
}

#[test]
fn find_prints_the_start_as_given() {
    let dir = fixture();
    let (lines, _) = find(&dir, &["sub", "-name", "d.rs"]);
    assert_eq!(lines, ["sub/deep/d.rs"]);
    let (lines, _) = find(&dir, &["-name", "a.rs"]);
    assert_eq!(lines, ["./a.rs"]);
}

#[test]
fn find_matches_size_and_empty() {
    let dir = fixture();
    let (lines, _) = find(&dir, &[".", "-type", "f", "-size", "1c"]);
    assert_eq!(lines, ["./a.rs", "./sub/c.rs", "./sub/deep/d.rs"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-size", "+1c"]);
    assert_eq!(lines, ["./b.txt"]);
    fs::create_dir(dir.path().join("empty")).expect("mkdir");
    let (lines, _) = find(&dir, &[".", "-type", "d", "-empty"]);
    assert_eq!(lines, ["./empty"]);
}

#[test]
fn find_rejects_unsupported_expressions() {
    let dir = fixture();
    for bad in [
        vec![".", "-exec", "rm", "{}", ";"],
        vec![".", "-bogus"],
        vec![".", "-name"],
        vec![".", "-name", "a", "stray"],
        vec![".", "(", "-name", "a"],
        vec![".", "-name", "a", ")"],
        vec![".", "-o"],
        vec![".", "-mtime", "x"],
    ] {
        let (_, code) = find(&dir, &bad);
        assert_eq!(code, 2, "{bad:?}");
    }
}

#[test]
fn find_boolean_operators_and_grouping() {
    let dir = fixture();
    let (lines, _) = find(&dir, &[".", "-name", "a.rs", "-o", "-name", "b.txt"]);
    assert_eq!(lines, ["./a.rs", "./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "!", "-name", "*.rs"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-not", "-name", "*.rs"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-name", "a.rs", "-a", "-type", "f"]);
    assert_eq!(lines, ["./a.rs"]);
    // -a binds tighter than -o: x OR (y AND z)
    let (lines, _) = find(
        &dir,
        &[".", "-name", "b.txt", "-o", "-name", "*.rs", "-type", "d"],
    );
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(
        &dir,
        &[
            ".",
            "(",
            "-name",
            "b.txt",
            "-o",
            "-name",
            "*.rs",
            ")",
            "-type",
            "f",
            "-maxdepth",
            "1",
        ],
    );
    assert_eq!(lines, ["./a.rs", "./b.txt"]);
    let (lines, _) = find(
        &dir,
        &[".", "!", "(", "-type", "d", "-o", "-name", "*.rs", ")"],
    );
    assert_eq!(lines, ["./b.txt"]);
}

#[test]
fn find_actions_suppress_the_implicit_print() {
    let dir = fixture();
    let (lines, _) = find(
        &dir,
        &[
            ".", "-name", "a.rs", "-print", "-o", "-name", "b.txt", "-print",
        ],
    );
    assert_eq!(lines, ["./a.rs", "./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-name", "a.rs", "-print", "-print"]);
    assert_eq!(lines, ["./a.rs", "./a.rs"]);
    let out = run_in(dir.path(), "find", &[".", "-name", "a.rs", "-print0"], None);
    assert_eq!(out.stdout, b"./a.rs\0");
}

#[test]
fn find_prune_skips_a_directory() {
    let dir = fixture();
    let (lines, _) = find(&dir, &[".", "-name", "sub", "-prune", "-o", "-print"]);
    assert_eq!(lines, [".", "./a.rs", "./b.txt"]);
}

#[test]
fn find_time_tests_compare_whole_units() {
    let dir = fixture();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400 + 600);
    let file = fs::File::options()
        .write(true)
        .open(dir.path().join("b.txt"))
        .expect("open");
    file.set_modified(old).expect("mtime");
    drop(file);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mtime", "+2"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mtime", "3"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mtime", "+3"]);
    assert!(lines.is_empty(), "{lines:?}");
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mtime", "-1"]);
    assert_eq!(lines, ["./a.rs", "./sub/c.rs", "./sub/deep/d.rs"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mmin", "+60"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-mmin", "-60"]);
    assert_eq!(lines, ["./a.rs", "./sub/c.rs", "./sub/deep/d.rs"]);
    let (lines, _) = find(
        &dir,
        &[".", "-type", "f", "-mtime", "+2", "-o", "-name", "a.rs"],
    );
    assert_eq!(lines, ["./a.rs", "./b.txt"]);
}

#[test]
fn find_access_time_tests() {
    let dir = fixture();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    let times = fs::FileTimes::new().set_accessed(old);
    let file = fs::File::options()
        .write(true)
        .open(dir.path().join("b.txt"))
        .expect("open");
    file.set_times(times).expect("atime");
    drop(file);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-amin", "+240"]);
    assert_eq!(lines, ["./b.txt"]);
    let (lines, _) = find(&dir, &[".", "-type", "f", "-atime", "0", "-name", "b.txt"]);
    assert_eq!(lines, ["./b.txt"]);
}

#[test]
fn find_delete_removes_files_and_empty_directories() {
    let dir = fixture();
    let out = run_in(dir.path(), "find", &["sub", "-delete"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout.len(), 0);
    assert!(!dir.path().join("sub").exists());
    assert!(dir.path().join("a.rs").exists());
    let out = run_in(dir.path(), "find", &[".", "-name", "*.rs", "-delete"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!dir.path().join("a.rs").exists());
    assert!(dir.path().join("b.txt").exists());
    // the START `.` is never deleted
    let out = run_in(dir.path(), "find", &[".", "-delete"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(dir.path().exists());
    assert!(!dir.path().join("b.txt").exists());
}

#[test]
fn find_delete_reports_non_empty_directories() {
    let dir = fixture();
    let out = run_in(
        dir.path(),
        "find",
        &["sub", "-type", "d", "-name", "sub", "-delete"],
        None,
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("cannot delete sub"), "{}", out.stderr);
    assert!(dir.path().join("sub/c.rs").exists());
}

#[test]
fn find_newer_resolves_against_the_working_directory() {
    let dir = fixture();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
    let file = fs::File::options()
        .write(true)
        .open(dir.path().join("a.rs"))
        .expect("open");
    file.set_modified(past).expect("mtime");
    drop(file);
    let (lines, code) = find(&dir, &[".", "-type", "f", "-newer", "a.rs"]);
    assert_eq!(code, 0);
    assert_eq!(lines, ["./b.txt", "./sub/c.rs", "./sub/deep/d.rs"]);
}

#[test]
fn delete_is_not_a_read_only_invocation() {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(crate::is_read_only_invocation(
        "find",
        &args(&[".", "-name", "x"])
    ));
    assert!(!crate::is_read_only_invocation(
        "find",
        &args(&[".", "-delete"])
    ));
    assert!(!crate::is_read_only_invocation("touch", &args(&["f"])));
    assert!(crate::is_read_only_invocation("seq", &args(&["3"])));
}
