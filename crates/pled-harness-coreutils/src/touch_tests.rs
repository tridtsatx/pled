use std::fs;
use std::time::{Duration, SystemTime};

use chrono::{Local, TimeZone};

use crate::test_util::{run_in, sh};

fn mtime(dir: &tempfile::TempDir, name: &str) -> SystemTime {
    fs::metadata(dir.path().join(name))
        .expect("meta")
        .modified()
        .expect("mtime")
}

fn atime(dir: &tempfile::TempDir, name: &str) -> SystemTime {
    fs::metadata(dir.path().join(name))
        .expect("meta")
        .accessed()
        .expect("atime")
}

fn local(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> SystemTime {
    SystemTime::from(
        Local
            .with_ymd_and_hms(y, mo, d, h, mi, s)
            .earliest()
            .expect("local time"),
    )
}

#[test]
fn touch_creates_and_updates() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(run_in(dir.path(), "touch", &["new"], None).code, 0);
    assert!(dir.path().join("new").exists());
    assert_eq!(
        run_in(dir.path(), "touch", &["-c", "missing"], None).code,
        0
    );
    assert!(!dir.path().join("missing").exists());
    assert_eq!(run_in(dir.path(), "touch", &[], None).code, 2);
}

#[test]
fn stamp_sets_both_times() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(dir.path(), "touch", &["-t", "202401021530.45", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(mtime(&dir, "f"), local(2024, 1, 2, 15, 30, 45));
    assert_eq!(atime(&dir, "f"), local(2024, 1, 2, 15, 30, 45));
    let out = run_in(dir.path(), "touch", &["-t", "9912312359", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(mtime(&dir, "f"), local(1999, 12, 31, 23, 59, 0));
    let out = run_in(dir.path(), "touch", &["-t", "2401021530", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(mtime(&dir, "f"), local(2024, 1, 2, 15, 30, 0));
    for bad in [
        "1",
        "2024010215301",
        "20241301",
        "abcdefgh",
        "202401021530.5",
    ] {
        assert_eq!(
            run_in(dir.path(), "touch", &["-t", bad, "f"], None).code,
            2,
            "{bad}"
        );
    }
}

#[test]
fn date_string_forms() {
    let dir = tempfile::tempdir().expect("tempdir");
    let set = |d: &str| {
        let out = run_in(dir.path(), "touch", &["-d", d, "f"], None);
        assert_eq!(out.code, 0, "{d}: {}", out.stderr);
        mtime(&dir, "f")
    };
    assert_eq!(set("2024-03-04"), local(2024, 3, 4, 0, 0, 0));
    assert_eq!(set("2024-03-04 05:06:07"), local(2024, 3, 4, 5, 6, 7));
    assert_eq!(set("2024-03-04T05:06"), local(2024, 3, 4, 5, 6, 0));
    let utc = SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_528_767);
    assert_eq!(set("2024-03-04T05:06:07Z"), utc);
    assert_eq!(set("2024-03-04 07:06:07+02:00"), utc);
    assert_eq!(set("2024-03-04T07:06:07+0200"), utc);
    assert_eq!(set("@1709528767"), utc);
    assert_eq!(set("@0"), SystemTime::UNIX_EPOCH);
    assert_eq!(
        run_in(dir.path(), "touch", &["-d", "not a date", "f"], None).code,
        2
    );
}

#[test]
fn only_one_of_access_and_modification() {
    let dir = tempfile::tempdir().expect("tempdir");
    run_in(dir.path(), "touch", &["-d", "@1000000000", "f"], None);
    let out = run_in(dir.path(), "touch", &["-m", "-d", "@1500000000", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        mtime(&dir, "f"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000)
    );
    assert_eq!(
        atime(&dir, "f"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    );
    let out = run_in(dir.path(), "touch", &["-a", "-d", "@1600000000", "f"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        mtime(&dir, "f"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000)
    );
    assert_eq!(
        atime(&dir, "f"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000)
    );
}

#[test]
fn reference_file_and_conflicting_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    run_in(dir.path(), "touch", &["-d", "@1234567890", "ref"], None);
    let out = run_in(dir.path(), "touch", &["-r", "ref", "new"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(mtime(&dir, "new"), mtime(&dir, "ref"));
    let out = run_in(dir.path(), "touch", &["-r", "nope", "x"], None);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("failed to get attributes of 'nope'"),
        "{}",
        out.stderr
    );
    assert_eq!(sh("touch", &["-r", "a", "-d", "@1", "x"], None).1, 2);
}

#[test]
fn no_create_leaves_existing_times_alone_when_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run_in(
        dir.path(),
        "touch",
        &["-c", "-t", "202401010000", "gone"],
        None,
    );
    assert_eq!(out.code, 0);
    assert!(!dir.path().join("gone").exists());
    fs::create_dir(dir.path().join("d")).expect("mkdir");
    let out = run_in(dir.path(), "touch", &["-d", "@1000000000", "d"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        mtime(&dir, "d"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    );
}
