use std::ffi::OsString;
use std::os::unix::fs::symlink;

use super::*;

#[test]
fn bundle_binary_is_recognised_by_its_layout() {
    assert!(is_bundle_binary(Path::new(
        "/Applications/Pled.app/Contents/MacOS/pled"
    )));
    assert!(is_bundle_binary(Path::new(
        "/Users/a b/Apps/Pled Harness.app/Contents/MacOS/pled"
    )));
    assert!(!is_bundle_binary(Path::new("/usr/local/bin/pled")));
    assert!(!is_bundle_binary(Path::new(
        "/Applications/Pled.app/Contents/Resources/pled"
    )));
    assert!(!is_bundle_binary(Path::new(
        "/Applications/Pled/Contents/MacOS/pled"
    )));
    assert!(!is_bundle_binary(Path::new("/target/release/pled")));
    assert!(!is_bundle_binary(Path::new("pled")));
}

#[test]
fn candidates_start_with_the_known_links_and_have_no_duplicates() {
    let path = OsString::from("/opt/homebrew/bin:/usr/local/bin:relative/bin:/home/u/.local/bin");
    let got = candidate_links(Some(&path), Some(Path::new("/home/u")));
    let want: Vec<PathBuf> = [
        "/usr/local/bin/pled",
        "/home/u/.local/bin/pled",
        "/opt/homebrew/bin/pled",
    ]
    .map(PathBuf::from)
    .into();
    assert_eq!(got, want);
    assert_eq!(
        candidate_links(None, None),
        vec![PathBuf::from(SYSTEM_LINK)]
    );
}

#[test]
fn sh_quote_survives_quotes_spaces_and_dollars() {
    assert_eq!(
        sh_quote("/Applications/Pled Harness.app"),
        "'/Applications/Pled Harness.app'"
    );
    assert_eq!(sh_quote("it's"), r"'it'\''s'");
    assert_eq!(sh_quote("$(rm -rf ~)`x`"), "'$(rm -rf ~)`x`'");
    assert_eq!(sh_quote(""), "''");
}

#[test]
fn applescript_quote_escapes_backslash_and_double_quote() {
    assert_eq!(applescript_quote("plain"), r#""plain""#);
    assert_eq!(applescript_quote(r#"a"b\c"#), r#""a\"b\\c""#);
    assert_eq!(applescript_quote("a\nb\tc\r"), r#""a\nb\tc\r""#);
}

#[test]
fn install_script_quotes_for_applescript_and_sh() {
    let script = admin_install_script(
        Path::new("/Applications/Pl\"ed's.app/Contents/MacOS/pled"),
        Path::new(SYSTEM_LINK),
    );
    assert_eq!(
        script.as_deref(),
        Some(
            r#"do shell script "mkdir -p '/usr/local/bin' && ln -sfn '/Applications/Pl\"ed'\\''s.app/Contents/MacOS/pled' '/usr/local/bin/pled'" with administrator privileges"#
        )
    );
}

#[test]
fn remove_script_is_one_rm() {
    assert_eq!(
        admin_remove_script(Path::new("/usr/local/bin/pled")).as_deref(),
        Some(r#"do shell script "rm -f '/usr/local/bin/pled'" with administrator privileges"#)
    );
}

#[test]
fn non_utf8_paths_make_no_script() {
    use std::os::unix::ffi::OsStrExt;
    let bad = Path::new(std::ffi::OsStr::from_bytes(b"/a/\xff/pled"));
    assert_eq!(admin_install_script(bad, Path::new(SYSTEM_LINK)), None);
    assert_eq!(admin_remove_script(bad), None);
}

#[test]
fn cancelled_prompt_is_told_from_a_failure() {
    assert!(osascript_cancelled(
        "0:83: execution error: User canceled. (-128)\n"
    ));
    assert!(!osascript_cancelled(
        "execution error: ln: Permission denied (1)"
    ));
}

#[test]
fn classify_tells_ours_other_and_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("Pled.app/Contents/MacOS/pled");
    std::fs::create_dir_all(bin.parent().expect("parent")).expect("mkdir");
    std::fs::write(&bin, "x").expect("write");
    let other = dir.path().join("other-pled");
    std::fs::write(&other, "y").expect("write");

    let ours_link = dir.path().join("ours");
    symlink(&bin, &ours_link).expect("link");
    let other_link = dir.path().join("elsewhere");
    symlink(&other, &other_link).expect("link");
    let dangling = dir.path().join("dangling");
    symlink(dir.path().join("gone"), &dangling).expect("link");

    assert_eq!(
        classify(&ours_link, &bin),
        Some(Entry::Ours {
            path: ours_link.clone(),
            symlink: true
        })
    );
    assert_eq!(
        classify(&bin, &bin),
        Some(Entry::Ours {
            path: bin.clone(),
            symlink: false
        })
    );
    assert_eq!(classify(&other_link, &bin), Some(Entry::Other(other_link)));
    assert_eq!(classify(&other, &bin), Some(Entry::Other(other)));
    assert_eq!(classify(&dangling, &bin), None);
    assert_eq!(classify(&dir.path().join("missing"), &bin), None);
}

#[test]
fn status_prefers_ours_and_lists_only_symlinks_to_remove() {
    let ours = |p: &str, symlink| Entry::Ours {
        path: p.into(),
        symlink,
    };
    let other = |p: &str| Entry::Other(p.into());
    assert_eq!(status_from(vec![]), CliStatus::Missing);
    assert_eq!(
        status_from(vec![other("/a/pled")]),
        CliStatus::Other("/a/pled".into())
    );
    assert_eq!(
        status_from(vec![
            other("/a/pled"),
            ours("/b/pled", true),
            ours("/c/pled", false)
        ]),
        CliStatus::Installed {
            at: "/b/pled".into(),
            links: vec!["/b/pled".into()]
        }
    );
}

#[test]
fn offer_only_when_never_asked_and_nothing_is_there() {
    assert!(should_offer(false, &CliStatus::Missing));
    assert!(!should_offer(true, &CliStatus::Missing));
    assert!(!should_offer(false, &CliStatus::Other("/a/pled".into())));
    assert!(!should_offer(
        false,
        &CliStatus::Installed {
            at: "/a/pled".into(),
            links: vec![]
        }
    ));
}
