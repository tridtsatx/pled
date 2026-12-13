use std::os::unix::fs::symlink;

use super::*;

fn fake_bundle(root: &Path) -> PathBuf {
    let bin = root.join("Pled.app/Contents/MacOS/pled");
    std::fs::create_dir_all(bin.parent().expect("parent")).expect("mkdir");
    std::fs::write(&bin, "x").expect("write");
    bin
}

#[test]
fn user_install_creates_the_directory_and_is_found_by_the_scan() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = fake_bundle(dir.path());
    let home = dir.path().join("home");
    let link = home.join(".local/bin/pled");

    assert_eq!(scan(&bin, None, Some(&home)), CliStatus::Missing);
    assert_eq!(link_in_home(&bin, &home), Outcome::Done(link.clone()));
    assert_eq!(std::fs::read_link(&link).expect("link"), bin);
    assert_eq!(
        scan(&bin, None, Some(&home)),
        CliStatus::Installed {
            at: link.clone(),
            links: vec![link]
        }
    );
}

#[test]
fn installing_again_replaces_a_link_but_not_a_real_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = fake_bundle(dir.path());
    let home = dir.path().join("home");
    let link = home.join(".local/bin/pled");
    std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");

    symlink(dir.path().join("gone"), &link).expect("dangling");
    assert_eq!(link_in_home(&bin, &home), Outcome::Done(link.clone()));
    assert_eq!(link_in_home(&bin, &home), Outcome::Done(link.clone()));

    std::fs::remove_file(&link).expect("rm");
    std::fs::write(&link, "someone else's pled").expect("write");
    assert!(matches!(link_in_home(&bin, &home), Outcome::Failed(_)));
    assert_eq!(
        std::fs::read_to_string(&link).expect("read"),
        "someone else's pled"
    );
}

#[test]
fn a_foreign_pled_on_the_path_is_reported_and_left_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = fake_bundle(dir.path());
    let bindir = dir.path().join("bin");
    std::fs::create_dir_all(&bindir).expect("mkdir");
    std::fs::write(bindir.join("pled"), "other").expect("write");
    let path_var = std::env::join_paths([&bindir]).expect("join");
    assert_eq!(
        scan(&bin, Some(&path_var), None),
        CliStatus::Other(bindir.join("pled"))
    );
}

#[test]
fn remove_deletes_the_links_and_tolerates_a_missing_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = fake_bundle(dir.path());
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    symlink(&bin, &a).expect("link");
    assert_eq!(remove(&[a.clone(), b]), Ok(()));
    assert!(!a.exists());
    assert!(bin.exists());
}
