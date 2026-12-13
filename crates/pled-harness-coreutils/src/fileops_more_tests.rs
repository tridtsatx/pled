use std::fs;

use crate::test_util::run_in;

#[test]
fn rmdir_removes_empty_directories_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("a/b")).expect("mkdir");
    fs::write(dir.path().join("a/f"), "x").expect("write");
    let out = run_in(dir.path(), "rmdir", &["a/b"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!dir.path().join("a/b").exists());
    let out = run_in(dir.path(), "rmdir", &["a"], None);
    assert_eq!(out.code, 1);
    assert_eq!(
        out.stderr,
        "rmdir: failed to remove 'a': Directory not empty\n"
    );
    let out = run_in(
        dir.path(),
        "rmdir",
        &["--ignore-fail-on-non-empty", "a"],
        None,
    );
    assert_eq!((out.code, out.stderr.len()), (0, 0));
    let out = run_in(dir.path(), "rmdir", &["nope"], None);
    assert_eq!(
        out.stderr,
        "rmdir: failed to remove 'nope': No such file or directory\n"
    );
    let out = run_in(dir.path(), "rmdir", &["a/f"], None);
    assert_eq!(out.code, 1);
    assert!(dir.path().join("a/f").exists());
    assert_eq!(run_in(dir.path(), "rmdir", &[], None).code, 2);
}

#[test]
fn rmdir_parents_and_verbose() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("x/y/z")).expect("mkdir");
    let out = run_in(dir.path(), "rmdir", &["-pv", "x/y/z"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        out.stdout_lossy(),
        "rmdir: removing directory, 'x/y/z'\nrmdir: removing directory, 'x/y'\nrmdir: removing directory, 'x'\n"
    );
    assert!(!dir.path().join("x").exists());
    fs::create_dir_all(dir.path().join("p/q")).expect("mkdir");
    fs::write(dir.path().join("p/keep"), "x").expect("write");
    let out = run_in(dir.path(), "rmdir", &["-p", "p/q"], None);
    assert_eq!(out.code, 1, "parent is not empty");
    assert!(!dir.path().join("p/q").exists());
}

#[test]
fn ln_makes_hard_and_symbolic_links() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("t"), "data").expect("write");
    let out = run_in(dir.path(), "ln", &["t", "hard"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        fs::read_to_string(dir.path().join("hard")).expect("read"),
        "data"
    );
    let out = run_in(dir.path(), "ln", &["t", "hard"], None);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr
            .contains("failed to create hard link 'hard' -> 't': File exists"),
        "{}",
        out.stderr
    );
    let out = run_in(dir.path(), "ln", &["-f", "t", "hard"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);

    // Symbolic links need a privilege on Windows; the hard-link path above covers it there.
    if cfg!(unix) {
        let out = run_in(dir.path(), "ln", &["-sv", "t", "soft"], None);
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert_eq!(out.stdout_lossy(), "'soft' -> 't'\n");
        assert_eq!(
            fs::read_link(dir.path().join("soft"))
                .expect("link")
                .to_string_lossy(),
            "t"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("soft")).expect("read"),
            "data"
        );
        // dangling targets are fine for -s
        assert_eq!(
            run_in(dir.path(), "ln", &["-s", "missing", "dangling"], None).code,
            0
        );
    }
}

#[test]
fn ln_into_a_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("d")).expect("mkdir");
    fs::write(dir.path().join("a"), "1").expect("write");
    fs::write(dir.path().join("b"), "2").expect("write");
    let out = run_in(dir.path(), "ln", &["a", "b", "d"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(dir.path().join("d/a").exists() && dir.path().join("d/b").exists());
    let out = run_in(dir.path(), "ln", &["a", "b", "a"], None);
    assert_eq!(out.code, 1);
    assert_eq!(run_in(dir.path(), "ln", &[], None).code, 2);
    assert_eq!(run_in(dir.path(), "ln", &["-x", "a", "z"], None).code, 2);
}

fn created(out: &crate::UtilOutput) -> String {
    out.stdout_lossy().trim_end().to_string()
}

#[test]
fn mktemp_creates_files_and_directories() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "mktemp", &["job.XXXXXX"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let name = created(&out);
    assert!(
        name.starts_with("job.") && name.len() == "job.XXXXXX".len(),
        "{name}"
    );
    assert!(!name.ends_with("XXXXXX"));
    assert!(dir.path().join(&name).is_file());
    let out = run_in(
        dir.path(),
        "mktemp",
        &["-d", "dir.XXXX", "--suffix=.d"],
        None,
    );
    let name = created(&out);
    assert!(
        name.ends_with(".d") && dir.path().join(&name).is_dir(),
        "{name} {}",
        out.stderr
    );
    let a = created(&run_in(dir.path(), "mktemp", &["x.XXXXXXXX"], None));
    let b = created(&run_in(dir.path(), "mktemp", &["x.XXXXXXXX"], None));
    assert_ne!(a, b);
}

#[test]
fn mktemp_with_p_uses_the_given_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("t")).expect("mkdir");
    let target = dir.path().join("t");
    let target_text = target.to_string_lossy().replace('\\', "/");
    let out = run_in(dir.path(), "mktemp", &["-p", &target_text, "f.XXX"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let path = created(&out);
    assert!(path.starts_with(&format!("{target_text}/f.")), "{path}");
    assert!(std::path::Path::new(&path).is_file());
    let out = run_in(
        dir.path(),
        "mktemp",
        &[&format!("--tmpdir={target_text}")],
        None,
    );
    let path = created(&out);
    assert!(path.contains("/tmp."), "{path}");
    assert!(std::path::Path::new(&path).is_file());
    fs::remove_file(path).expect("cleanup");
}

#[test]
fn mktemp_dry_run_default_template_and_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "mktemp", &["-u", "q.XXX"], None);
    assert_eq!(out.code, 0);
    assert!(!dir.path().join(created(&out)).exists());
    assert_eq!(run_in(dir.path(), "mktemp", &["bad.XX"], None).code, 2);
    assert_eq!(
        run_in(dir.path(), "mktemp", &["-p", "x", "a/b.XXX"], None).code,
        2
    );
    assert_eq!(
        run_in(dir.path(), "mktemp", &["a.XXX", "b.XXX"], None).code,
        2
    );
    let out = run_in(dir.path(), "mktemp", &["missing/f.XXX"], None);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr
            .contains("failed to create file via template 'missing/f.XXX'"),
        "{}",
        out.stderr
    );
}

#[cfg(unix)]
#[test]
fn mktemp_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let name = created(&run_in(dir.path(), "mktemp", &["p.XXXXXX"], None));
    let mode = fs::metadata(dir.path().join(&name))
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let name = created(&run_in(dir.path(), "mktemp", &["-d", "p.XXXXXX"], None));
    let mode = fs::metadata(dir.path().join(&name))
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}
