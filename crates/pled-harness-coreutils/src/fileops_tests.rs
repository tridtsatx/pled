use std::fs;

use crate::test_util::{ok, run_in, sh};

#[test]
fn mkdir_creates_one_and_many() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(run_in(dir.path(), "mkdir", &["a"], None).code, 0);
    assert!(dir.path().join("a").is_dir());
    assert_eq!(run_in(dir.path(), "mkdir", &["a"], None).code, 1, "exists");
    assert_eq!(run_in(dir.path(), "mkdir", &["-p", "x/y/z"], None).code, 0);
    assert!(dir.path().join("x/y/z").is_dir());
    assert_eq!(run_in(dir.path(), "mkdir", &["-p", "x/y/z"], None).code, 0);
}

#[test]
fn rm_removes_files_and_trees() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("f"), "x").expect("write");
    assert_eq!(run_in(dir.path(), "rm", &["f"], None).code, 0);
    assert!(!dir.path().join("f").exists());
    assert_eq!(run_in(dir.path(), "rm", &["-f", "f"], None).code, 0);
    fs::create_dir_all(dir.path().join("d/e")).expect("mkdir");
    fs::write(dir.path().join("d/e/f"), "x").expect("write");
    assert_eq!(run_in(dir.path(), "rm", &["d"], None).code, 1, "needs -r");
    assert_eq!(run_in(dir.path(), "rm", &["-r", "d"], None).code, 0);
    assert!(!dir.path().join("d").exists());
    assert_eq!(run_in(dir.path(), "rm", &[], None).code, 2);
}

#[test]
fn rm_f_removes_a_readonly_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("ro");
    fs::write(&path, "x").expect("write");
    let mut perms = fs::metadata(&path).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).expect("chmod");
    // Unix removes it anyway (the directory grants the permission); Windows needs -f to
    // clear the readonly attribute, so -f is the portable form and must always work.
    assert_eq!(run_in(dir.path(), "rm", &["-f", "ro"], None).code, 0);
    assert!(!path.exists());
}

#[test]
fn rm_refuses_the_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "rm", &["-rf", "/"], None);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("refusing"), "{}", out.stderr);
}

#[test]
fn cp_copies_files_and_trees() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), "data").expect("write");
    assert_eq!(run_in(dir.path(), "cp", &["a", "b"], None).code, 0);
    assert_eq!(
        fs::read_to_string(dir.path().join("b")).expect("read"),
        "data"
    );
    assert_eq!(
        run_in(dir.path(), "cp", &["a", "b"], None).code,
        1,
        "exists"
    );
    assert_eq!(run_in(dir.path(), "cp", &["-f", "a", "b"], None).code, 0);
    fs::create_dir(dir.path().join("d")).expect("mkdir");
    fs::write(dir.path().join("d/x"), "x").expect("write");
    assert_eq!(
        run_in(dir.path(), "cp", &["d", "e"], None).code,
        1,
        "needs -r"
    );
    assert_eq!(run_in(dir.path(), "cp", &["-r", "d", "e"], None).code, 0);
    assert_eq!(
        fs::read_to_string(dir.path().join("e/x")).expect("read"),
        "x"
    );
    assert_eq!(run_in(dir.path(), "cp", &["a", "d"], None).code, 0);
    assert!(dir.path().join("d/a").exists());
}

#[test]
fn mv_moves_and_refuses_overwrite_without_f() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a"), "1").expect("write");
    fs::write(dir.path().join("b"), "2").expect("write");
    assert_eq!(run_in(dir.path(), "mv", &["a", "b"], None).code, 1);
    assert_eq!(run_in(dir.path(), "mv", &["-f", "a", "b"], None).code, 0);
    assert!(!dir.path().join("a").exists());
    assert_eq!(fs::read_to_string(dir.path().join("b")).expect("read"), "1");
    fs::create_dir(dir.path().join("d")).expect("mkdir");
    assert_eq!(run_in(dir.path(), "mv", &["b", "d"], None).code, 0);
    assert!(dir.path().join("d/b").exists());
}

#[cfg(unix)]
#[test]
fn cp_follows_a_source_symlink_and_rm_removes_the_link() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("real"), "data").expect("write");
    std::os::unix::fs::symlink("real", dir.path().join("link")).expect("symlink");
    assert_eq!(run_in(dir.path(), "cp", &["link", "copy"], None).code, 0);
    assert_eq!(
        fs::read_to_string(dir.path().join("copy")).expect("read"),
        "data"
    );
    assert_eq!(run_in(dir.path(), "rm", &["link"], None).code, 0);
    assert!(!dir.path().join("link").exists());
    assert!(
        dir.path().join("real").exists(),
        "rm removed the target, not the link"
    );
}

#[test]
fn tee_writes_and_passes_through() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "tee", &["out.txt"], Some("hello\n"));
    assert_eq!(out.stdout_lossy(), "hello\n");
    assert_eq!(
        fs::read_to_string(dir.path().join("out.txt")).expect("read"),
        "hello\n"
    );
    run_in(dir.path(), "tee", &["-a", "out.txt"], Some("more\n"));
    assert_eq!(
        fs::read_to_string(dir.path().join("out.txt")).expect("read"),
        "hello\nmore\n"
    );
    assert_eq!(sh("tee", &["x"], None).1, 2);
    assert_eq!(ok("tee", &[], "x"), "x");
}
