use pled_harness_types::{UPLOAD_NAME_MAX_BYTES, is_invisible_format};

use super::*;

#[test]
fn a_shown_name_is_one_component_without_controls_or_invisible_characters() {
    assert_eq!(display_name("report.pdf"), "report.pdf");
    assert_eq!(display_name("../../etc/passwd"), "passwd");
    assert_eq!(display_name("C:\\Users\\me\\a.docx"), "a.docx");
    assert_eq!(display_name("a\nb\tc"), "a_b_c");
    assert_eq!(display_name(".bashrc"), ".bashrc");
    assert_eq!(display_name(".."), "file");
    assert_eq!(display_name(""), "file");
    assert_eq!(display_name("dir/"), "file");
    // Real names stay as they are.
    assert_eq!(display_name("отчёт 2026 文档.pdf"), "отчёт 2026 文档.pdf");
    let long = "x".repeat(500);
    assert_eq!(display_name(&long).len(), UPLOAD_NAME_MAX_BYTES);
}

#[test]
fn bidi_overrides_zero_width_and_line_separators_are_dropped_from_the_shown_name() {
    // The classic: a right-to-left override makes `invoicefdp.exe` read as `invoiceexe.pdf`.
    let shown = display_name("invoice\u{202E}fdp.exe");
    assert_eq!(shown, "invoicefdp.exe");
    let nasty = "a\u{200B}b\u{200F}c\u{2028}d\u{2029}e\u{FEFF}f\u{2066}g\u{E0041}h\u{00AD}i.txt";
    let shown = display_name(nasty);
    assert_eq!(shown, "abcdefghi.txt");
    assert!(!shown.chars().any(is_invisible_format));
    // Only invisible characters: nothing is left of the name.
    assert_eq!(display_name("\u{202E}\u{200B}"), "file");
}

#[test]
fn a_stored_name_is_ascii_safe_for_a_shell_and_a_file_manager() {
    for hostile in [
        "x; rm -rf ~",
        "$(touch pwned).txt",
        "`id`.sh",
        "a b'c\"d.txt",
        "a*b?c[d].txt",
        "line\nbreak.txt",
        "tab\there.txt",
        "pipe|amp&.txt",
        "redirect>out<in.txt",
        "back\\slash",
        "отчёт.pdf",
        "résumé.docx",
        "invoice\u{202E}fdp.exe",
        "%PATH%.txt",
        "~user.txt",
        "!history.txt",
    ] {
        let stored = stored_name(hostile);
        assert!(
            stored
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
            "{hostile:?} -> {stored:?}"
        );
        assert!(!stored.starts_with(['-', '.']), "{hostile:?} -> {stored:?}");
        assert!(!stored.is_empty() && stored.len() <= UPLOAD_NAME_MAX_BYTES);
    }
    assert_eq!(stored_name("report.pdf"), "report.pdf");
    assert_eq!(
        stored_name("quarterly report.xlsx"),
        "quarterly_report.xlsx"
    );
    assert_eq!(stored_name("отчёт.pdf"), "_____.pdf");
    assert_eq!(stored_name("../../outside.txt"), "outside.txt");
    assert_eq!(stored_name("archive.tar.gz"), "archive.tar.gz");
}

#[test]
fn a_stored_name_never_starts_like_an_option_or_hides() {
    assert_eq!(stored_name("-rf"), "rf");
    assert_eq!(stored_name("--help.txt"), "help.txt");
    assert_eq!(stored_name("-.pdf"), "file.pdf");
    assert_eq!(stored_name(".bashrc"), "bashrc");
    assert_eq!(stored_name(".env"), "env");
    assert_eq!(stored_name("..."), "file");
    assert_eq!(stored_name(""), "file");
}

#[test]
fn windows_device_names_get_an_underscore_in_front() {
    for (raw, want) in [
        ("CON", "_CON"),
        ("con.txt", "_con.txt"),
        ("NUL.tar.gz", "_NUL.tar.gz"),
        ("Aux.log", "_Aux.log"),
        ("PRN", "_PRN"),
        ("com1", "_com1"),
        ("COM9.txt", "_COM9.txt"),
        ("lpt3.dat", "_lpt3.dat"),
        ("LPT9", "_LPT9"),
        // Not devices.
        ("CONSOLE.txt", "CONSOLE.txt"),
        ("COM10.txt", "COM10.txt"),
        ("COM0", "COM0"),
        ("lpt.txt", "lpt.txt"),
        ("xcon.txt", "xcon.txt"),
    ] {
        assert_eq!(stored_name(raw), want, "{raw}");
    }
}

#[test]
fn a_long_name_keeps_its_extension_and_ends_in_no_dot() {
    let long = format!("{}.pdf", "x".repeat(500));
    let stored = stored_name(&long);
    assert!(stored.len() <= UPLOAD_NAME_MAX_BYTES, "{}", stored.len());
    assert!(stored.ends_with(".pdf"), "{stored}");

    // The cut lands right behind a dot: the dot goes, the extension stays.
    let room = UPLOAD_NAME_MAX_BYTES - ".pdf".len() - 1;
    let tricky = format!("{}.{}.pdf", "a".repeat(room - 1), "b".repeat(20));
    let stored = stored_name(&tricky);
    assert!(stored.ends_with(".pdf"), "{stored}");
    assert!(!stored.contains(".."), "{stored}");
    assert!(stored.len() <= UPLOAD_NAME_MAX_BYTES);
    assert!(display_name(&tricky).ends_with(".pdf"));

    // No usable extension: the cut name does not end in a dot either.
    let dotted = format!(
        "{}.{}",
        "a".repeat(UPLOAD_NAME_MAX_BYTES - 1),
        "b".repeat(300)
    );
    let stored = stored_name(&dotted);
    assert!(!stored.ends_with('.'), "{stored}");
    assert!(stored.len() <= UPLOAD_NAME_MAX_BYTES);

    // A reserved name that is also long still fits.
    let device = format!("con{}", ".x".repeat(200));
    assert!(stored_name(&device).len() <= UPLOAD_NAME_MAX_BYTES);
}
