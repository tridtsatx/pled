use super::*;

#[test]
fn unix_forms_are_absolute_and_unchanged() {
    for path in ["/tmp/a.rs", "//server/share", "/c/x"] {
        assert!(is_model_absolute(path, false), "{path}");
    }
    assert!(!is_model_absolute("src/a.rs", false));
    assert!(!is_model_absolute("C:/x", false), "a drive is Windows-only");
    assert_eq!(model_to_native("/tmp/a.rs", false), "/tmp/a.rs");
    assert_eq!(path_key("/Tmp/A.rs", false), "/Tmp/A.rs");
}

#[test]
fn windows_drive_and_unc_forms() {
    assert!(is_model_absolute("C:\\x", true));
    assert!(is_model_absolute("c:/x", true));
    assert!(
        !is_model_absolute("C:x", true),
        "drive-relative is not absolute"
    );
    assert!(is_model_absolute("\\\\server\\share\\x", true));
    assert!(!is_model_absolute("src\\a.rs", true));
}

#[test]
fn msys_drive_forms_are_windows_absolute() {
    assert!(is_model_absolute("/c/pled/a.rs", true));
    assert!(is_model_absolute("/C/Pled/a.rs", true));
    // On Windows `/usr/local` is a path on the current drive, but still absolute.
    assert!(is_model_absolute("/usr/local", true));
    assert_eq!(
        model_to_native("/c/pled/a.rs", true),
        r"c:\pled\a.rs",
        "the drive letter keeps its case; the rest is untouched"
    );
}

#[test]
fn case_and_separators_fold_into_one_key() {
    assert_eq!(
        path_key(r"C:\Foo\a.rs", true),
        path_key("c:/foo/A.rs", true)
    );
    assert_eq!(path_key(r"C:\Foo\a.rs", true), r"c:\foo\a.rs");
    assert_eq!(
        path_key(r"\\?\C:\Foo\a.rs", true),
        path_key(r"C:\Foo\a.rs", true),
        "the verbatim prefix names the same file"
    );
    assert_eq!(path_key(r"\\?\UNC\srv\share\A", true), r"\\srv\share\a");
}

#[test]
fn keys_do_not_change_on_unix() {
    assert_ne!(path_key("/Foo/a.rs", false), path_key("/foo/a.rs", false));
    assert_eq!(
        path_key_of(Path::new("/Foo/a.rs"), false),
        Path::new("/Foo/a.rs")
    );
    assert_eq!(
        path_key_of(Path::new(r"C:\Foo\a.rs"), true),
        Path::new(r"c:\foo\a.rs")
    );
}
