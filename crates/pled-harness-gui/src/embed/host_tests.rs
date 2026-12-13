use super::*;

fn target(path: &str, line: Option<u32>) -> Option<FileTarget> {
    Some(FileTarget {
        path: PathBuf::from(path),
        line,
    })
}

#[test]
fn file_urls_are_decoded_and_keep_their_line() {
    let cwd = Path::new("/work");
    assert_eq!(
        file_link("file:///work/src/a%20b.rs#L12", cwd),
        target("/work/src/a b.rs", Some(12))
    );
    assert_eq!(
        file_link("file://localhost/etc/hosts:3:9", cwd),
        target("/etc/hosts", Some(3))
    );
    assert_eq!(
        file_link("file:///work/x.rs#L7-20", cwd),
        target("/work/x.rs", Some(7))
    );
    assert_eq!(
        file_link("file:///work/x.rs", cwd),
        target("/work/x.rs", None)
    );
}

#[test]
fn plain_paths_must_exist() {
    let dir = tempfile::tempdir().expect("scratch dir");
    std::fs::create_dir(dir.path().join("src")).expect("mkdir");
    std::fs::write(dir.path().join("src/main.rs"), "fn main() {}").expect("write");
    let cwd = dir.path();

    assert_eq!(
        file_link("src/main.rs:42", cwd),
        Some(FileTarget {
            path: cwd.join("src/main.rs"),
            line: Some(42)
        })
    );
    let absolute = cwd.join("src/main.rs");
    assert_eq!(
        file_link(&format!("{}:5:2", absolute.display()), cwd),
        Some(FileTarget {
            path: absolute,
            line: Some(5)
        })
    );
    assert_eq!(file_link("src/missing.rs", cwd), None);
    assert_eq!(file_link("#section", cwd), None);
    assert_eq!(file_link("", cwd), None);
}

#[test]
fn web_links_are_not_files() {
    let cwd = Path::new("/work");
    assert_eq!(file_link("https://example.com/a.rs:3", cwd), None);
    assert_eq!(file_link("mailto:a@b.c", cwd), None);
    assert_eq!(file_link("ssh://host/x", cwd), None);
}

#[test]
fn a_broken_escape_stays_as_written() {
    assert_eq!(percent_decode("a%2"), "a%2");
    assert_eq!(percent_decode("a%zzb"), "a%zzb");
    assert_eq!(percent_decode("%E2%9C%93"), "✓");
}
