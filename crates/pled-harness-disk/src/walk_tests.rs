use std::fs;
use std::path::Path;
use std::time::Duration;

use super::{Budget, Tally, walk};
use crate::Limits;

fn limits() -> Limits {
    Limits {
        max_entries: 1_000,
        max_depth: 8,
        budget: Duration::from_secs(30),
    }
}

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().expect("test paths have a parent")).expect("mkdir");
    fs::write(path, vec![7u8; bytes]).expect("write");
}

fn walked(root: &Path, limits: &Limits) -> Tally {
    walk(root, &mut Budget::new(limits))
}

#[test]
fn a_tree_is_summed_by_files_and_allocated_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("a.bin"), 10_000);
    write(&dir.path().join("sub/b.bin"), 20_000);
    write(&dir.path().join("sub/deep/c.bin"), 30_000);
    let tally = walked(dir.path(), &limits());
    assert_eq!(tally.files, 3);
    assert!(!tally.partial);
    // Allocation rounds up to blocks and counts directories: never below the lengths.
    assert!(tally.bytes >= 60_000, "{}", tally.bytes);
}

#[test]
fn a_missing_root_is_empty_and_not_partial() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        walked(&dir.path().join("nope"), &limits()),
        Tally::default()
    );
}

#[test]
fn a_file_root_counts_itself() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("pled");
    write(&file, 5_000);
    let tally = walked(&file, &limits());
    assert_eq!(tally.files, 1);
    assert!(tally.bytes >= 5_000);
}

#[cfg(unix)]
#[test]
fn a_symlink_is_counted_as_itself_and_never_entered() {
    let outside = tempfile::tempdir().expect("tempdir");
    write(&outside.path().join("big.bin"), 1_000_000);
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("own.bin"), 100);
    std::os::unix::fs::symlink(outside.path(), dir.path().join("dir-link")).expect("symlink");
    std::os::unix::fs::symlink(outside.path().join("big.bin"), dir.path().join("file-link"))
        .expect("symlink");
    let tally = walked(dir.path(), &limits());
    assert_eq!(
        tally.files, 3,
        "the file and the two links, nothing behind them"
    );
    assert!(tally.bytes < 100_000, "{}", tally.bytes);
    assert!(!tally.partial);
}

/// A junction needs no privilege (a symlink does), and is what a Windows profile is full of.
#[cfg(windows)]
#[test]
fn a_junction_is_counted_as_itself_and_never_entered() {
    let outside = tempfile::tempdir().expect("tempdir");
    write(&outside.path().join("big.bin"), 1_000_000);
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("own.bin"), 100);
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.path().join("dir-link"))
        .arg(outside.path())
        .output()
        .expect("cmd");
    assert!(status.status.success(), "mklink /J: {status:?}");
    let tally = walked(dir.path(), &limits());
    assert_eq!(
        tally.files, 2,
        "the file and the junction, nothing behind it"
    );
    assert!(tally.bytes < 100_000, "{}", tally.bytes);
    assert!(!tally.partial);
}
#[test]
fn the_entry_cap_stops_the_walk_and_flags_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    for i in 0..50 {
        write(&dir.path().join(format!("f{i}")), 10);
    }
    let capped = Limits {
        max_entries: 10,
        ..limits()
    };
    let mut budget = Budget::new(&capped);
    let tally = walk(dir.path(), &mut budget);
    assert!(tally.partial);
    assert!(tally.files <= 10, "{}", tally.files);
    assert!(budget.exhausted());
    // The cap is shared: the next walk does not start over.
    assert!(walk(dir.path(), &mut budget).partial);
}

#[test]
fn exactly_the_cap_is_not_partial() {
    let dir = tempfile::tempdir().expect("tempdir");
    for i in 0..5 {
        write(&dir.path().join(format!("f{i}")), 10);
    }
    let tally = walked(
        dir.path(),
        &Limits {
            max_entries: 5,
            ..limits()
        },
    );
    assert_eq!(tally.files, 5);
    assert!(!tally.partial);
}

#[test]
fn the_depth_cap_flags_what_it_did_not_enter() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("a/b/c/d/deep.bin"), 10);
    write(&dir.path().join("a/top.bin"), 10);
    let tally = walked(
        dir.path(),
        &Limits {
            max_depth: 2,
            ..limits()
        },
    );
    assert!(tally.partial);
    assert_eq!(tally.files, 1, "only what sits within two levels");
}

#[test]
fn an_exhausted_time_budget_flags_the_walk() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(&dir.path().join("a"), 10);
    let tally = walked(
        dir.path(),
        &Limits {
            budget: Duration::ZERO,
            ..limits()
        },
    );
    assert!(tally.partial);
}
