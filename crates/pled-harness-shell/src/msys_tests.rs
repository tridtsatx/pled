use std::path::Path;

use super::{device, drive_path, msys_to_native, program_arg_to_native, tmp_path};
use brush_core::extensions::Device;

/// (arg, bare drive allowed, expected drive letter and native path)
type Case<'a> = (&'a str, bool, Option<(char, &'a str)>);

#[test]
fn only_a_whole_drive_path_is_translated() {
    let table: &[Case] = &[
        ("/c/Users/x", false, Some(('C', r"c:\Users\x"))),
        ("/D/work/a.rs", false, Some(('D', r"D:\work\a.rs"))),
        ("/c/", false, Some(('C', r"c:\"))),
        ("/c", true, Some(('C', r"C:\"))),
        // `cmd /c`: an option, not a drive.
        ("/c", false, None),
        ("/cd/x", true, None),
        ("/1/x", false, None),
        ("/c/ {print}", false, None),
        ("c/x", false, None),
        ("C:/x", false, None),
        ("/", true, None),
        ("", true, None),
        ("--prefix=/c/x", false, None),
    ];
    for &(arg, bare, expected) in table {
        let got = drive_path(arg, bare);
        let expected = expected.map(|(drive, native)| (drive, native.to_string()));
        assert_eq!(got, expected, "{arg:?} bare={bare}");
    }
}

#[cfg(not(windows))]
#[test]
fn nothing_changes_off_windows() {
    assert_eq!(super::native_arg("/c/Users", true), "/c/Users");
    assert_eq!(super::native_arg("/c", true), "/c");
}

const TEMP: &str = r"C:\Users\me\AppData\Local\Temp";

#[test]
fn tmp_maps_to_the_temporary_directory() {
    let temp = Path::new(TEMP);
    let table: &[(&str, Option<&str>)] = &[
        ("/tmp", Some(TEMP)),
        ("/tmp/", Some(r"C:\Users\me\AppData\Local\Temp\")),
        (
            "/tmp/a/b.txt",
            Some(r"C:\Users\me\AppData\Local\Temp\a\b.txt"),
        ),
        ("/tmpfile", None),
        ("/tmp/a b", None),
        ("tmp/a", None),
        ("/var/tmp/a", None),
    ];
    for &(arg, expected) in table {
        assert_eq!(tmp_path(arg, temp).as_deref(), expected, "{arg:?}");
    }
    // A trailing separator on the directory is not doubled.
    assert_eq!(
        tmp_path("/tmp/x", Path::new(r"C:\T\")).as_deref(),
        Some(r"C:\T\x")
    );
}

#[test]
fn program_arguments_map_whole_words_and_option_values_only() {
    let temp = Path::new(TEMP);
    let drives = |d: char| d == 'C';
    let table: &[(&str, Option<&str>)] = &[
        ("/tmp/x", Some(r"C:\Users\me\AppData\Local\Temp\x")),
        (
            "--out=/tmp/x",
            Some(r"--out=C:\Users\me\AppData\Local\Temp\x"),
        ),
        ("-o=/tmp/x", Some(r"-o=C:\Users\me\AppData\Local\Temp\x")),
        (
            "OUT_DIR=/tmp",
            Some(r"OUT_DIR=C:\Users\me\AppData\Local\Temp"),
        ),
        ("--prefix=/c/x", Some(r"--prefix=c:\x")),
        ("--prefix=/z/x", None),
        // Not an option or a name before the `=`.
        ("a b=/tmp/x", None),
        ("x+=/tmp/x", None),
        ("---x=/tmp/x", None),
        ("s=/tmp/x/g", Some(r"s=C:\Users\me\AppData\Local\Temp\x\g")),
        ("/c", None),
        ("echo /tmp/x", None),
        ("http://h/tmp/x", None),
    ];
    for &(arg, expected) in table {
        assert_eq!(
            program_arg_to_native(arg, temp, drives).as_deref(),
            expected,
            "{arg:?}"
        );
    }
}

#[test]
fn shell_paths_take_a_bare_drive() {
    let temp = Path::new(TEMP);
    assert_eq!(
        msys_to_native("/c", true, temp, |_| true).as_deref(),
        Some(r"C:\")
    );
    assert_eq!(msys_to_native("/c", false, temp, |_| true), None);
    assert_eq!(msys_to_native("/q/x", true, temp, |d| d == 'C'), None);
}

#[test]
fn devices_are_the_unix_device_files() {
    assert_eq!(device("/dev/null"), Some(Device::Null));
    assert_eq!(device("/dev/zero"), Some(Device::Zero));
    assert_eq!(device("/dev/urandom"), Some(Device::Random));
    assert_eq!(device("/dev/random"), Some(Device::Random));
    assert_eq!(device("/dev/tty"), None);
    assert_eq!(device("/dev/stdin"), None);
}
