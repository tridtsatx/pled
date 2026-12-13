use crate::test_util::{ok, sh};

#[test]
fn xxd_dumps_hex_and_ascii() {
    assert_eq!(
        ok("xxd", &[], "Hello\n"),
        format!("00000000: {:<39}  Hello.\n", "4865 6c6c 6f0a")
    );
    assert_eq!(ok("xxd", &[], ""), "");
}

#[test]
fn xxd_wraps_rows_and_honours_length() {
    let out = ok("xxd", &[], &"a".repeat(20));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[1].starts_with("00000010: "), "{}", lines[1]);
    assert_eq!(
        ok("xxd", &["-l", "2"], "Hello"),
        format!("00000000: {:<39}  He\n", "4865")
    );
}

#[test]
fn xxd_plain_mode_and_unsupported_flags() {
    assert_eq!(ok("xxd", &["-p"], "Hello"), "48656c6c6f\n");
    assert_eq!(sh("xxd", &["-r", "-s", "1"], Some("00")).1, 2);
}

#[test]
fn xxd_reverts_its_own_dump() {
    for input in [
        "Hello\n",
        "",
        "a",
        &"0123456789abcdefXYZ\x00\x01\x7f".repeat(5),
    ] {
        let dump = ok("xxd", &[], input);
        let back = crate::run(
            "xxd",
            &["-r".to_string()],
            Some(dump.as_bytes()),
            std::path::Path::new("."),
        );
        assert_eq!(back.code, 0, "{}", back.stderr);
        assert_eq!(back.stdout, input.as_bytes(), "{dump}");
    }
}

#[test]
fn xxd_reverts_plain_and_odd_dumps() {
    assert_eq!(ok("xxd", &["-r", "-p"], "48656c6c6f0a"), "Hello\n");
    assert_eq!(ok("xxd", &["-r", "-p"], "48 65\n6c 6c\r\n6f"), "Hello");
    assert_eq!(
        ok(
            "xxd",
            &["-r"],
            "00000000: 48 65 6c  Hel\n00000003: 6c6f  lo\n"
        ),
        "Hello"
    );
    // an offset beyond the data is filled with zeros, an earlier one overwrites
    assert_eq!(ok("xxd", &["-r"], "00000002: 4142\n"), "\0\0AB");
    assert_eq!(ok("xxd", &["-r"], "0: 4142\n1: 43\n"), "AC");
    assert_eq!(sh("xxd", &["-r", "-p"], Some("abc")).1, 1);
    assert_eq!(sh("xxd", &["-r", "-p"], Some("zz")).1, 1);
    assert_eq!(sh("xxd", &["-r"], Some("no colon")).1, 1);
}
