use std::io::Write;

use super::super::install::{InstallError, unpack_with_links};

enum Item<'a> {
    File(&'a str, &'a [u8]),
    Link(&'a str, &'a str),
}

fn archive(items: &[Item]) -> Vec<u8> {
    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        for item in items {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            match item {
                Item::File(path, content) => {
                    header.set_size(content.len() as u64);
                    header.set_cksum();
                    builder
                        .append_data(&mut header, format!("repo/p/{path}"), *content)
                        .expect("file");
                }
                Item::Link(path, target) => {
                    header.set_entry_type(tar::EntryType::Symlink);
                    header.set_size(0);
                    builder
                        .append_link(&mut header, format!("repo/p/{path}"), target)
                        .expect("link");
                }
            }
        }
        builder.finish().expect("finish");
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar_bytes).expect("gz");
    gz.finish().expect("gz finish")
}

fn unpack(items: &[Item], copy: bool) -> (tempfile::TempDir, Result<Vec<String>, InstallError>) {
    let dir = tempfile::tempdir().expect("tempdir");
    // Written names use the native separator; the assertions spell them with `/`.
    let result = unpack_with_links(&archive(items), "p", "p", &dir.path().join("p"), copy)
        .map(|files| files.into_iter().map(|f| f.replace('\\', "/")).collect());
    (dir, result)
}

#[test]
fn links_are_dropped_unless_copying_is_on() {
    let (dir, result) = unpack(
        &[Item::File("a.txt", b"a"), Item::Link("b.txt", "a.txt")],
        false,
    );
    assert_eq!(result.expect("unpack"), ["a.txt"]);
    assert!(!dir.path().join("p/b.txt").exists());
}

#[test]
fn a_link_to_a_file_or_a_directory_becomes_a_copy() {
    let (dir, result) = unpack(
        &[
            // The links come first: their targets are unpacked later in the archive.
            Item::Link("alias.md", "docs/a.md"),
            Item::Link("sub/docs-copy", "../docs"),
            Item::File("docs/a.md", b"hello"),
            Item::File("docs/deep/b.md", b"deep"),
        ],
        true,
    );
    let mut files = result.expect("unpack");
    files.sort();
    assert_eq!(files.len(), 5, "{files:?}");
    let root = dir.path().join("p");
    assert_eq!(
        std::fs::read(root.join("alias.md")).expect("alias"),
        b"hello"
    );
    assert_eq!(
        std::fs::read(root.join("sub/docs-copy/deep/b.md")).expect("dir copy"),
        b"deep"
    );
    assert!(
        !root
            .join("alias.md")
            .symlink_metadata()
            .expect("meta")
            .is_symlink()
    );
}

#[test]
fn a_link_that_leaves_the_plugin_or_names_nothing_is_skipped() {
    let (dir, result) = unpack(
        &[
            Item::File("a.txt", b"a"),
            Item::Link("up.txt", "../outside"),
            Item::Link("abs.txt", "/etc/passwd"),
            Item::Link("gone.txt", "missing.txt"),
        ],
        true,
    );
    assert_eq!(result.expect("unpack"), ["a.txt"]);
    for name in ["up.txt", "abs.txt", "gone.txt"] {
        assert!(!dir.path().join("p").join(name).exists(), "{name}");
    }
}

#[test]
fn a_link_to_its_own_ancestor_is_skipped_instead_of_recursing() {
    let (dir, result) = unpack(
        &[
            Item::File("d/a.txt", b"a"),
            Item::Link("d/loop", ".."),
            Item::Link("d/self", "../d"),
        ],
        true,
    );
    assert_eq!(result.expect("unpack"), ["d/a.txt"]);
    assert!(!dir.path().join("p/d/loop").exists());
    assert!(!dir.path().join("p/d/self").exists());
}

#[test]
fn copies_through_links_count_against_the_file_cap() {
    let mut owned = vec![Item::File("big/x.txt", b"x")];
    let names: Vec<String> = (0..super::super::install::MAX_FILES)
        .map(|i| format!("l{i}"))
        .collect();
    for name in &names {
        owned.push(Item::Link(name, "big"));
    }
    let (_dir, result) = unpack(&owned, true);
    assert!(
        matches!(result, Err(InstallError::TooManyFiles)),
        "{result:?}"
    );
}
