use super::*;

#[test]
fn a_file_a_device_uploaded_is_revealed_never_opened() {
    let dir = tempfile::tempdir().unwrap();
    let uploads = dir.path().join("uploads");
    let stored = uploads.join("ab".repeat(32));
    std::fs::create_dir_all(&stored).unwrap();
    // The name the sender chose would read as a PDF on screen.
    let evil = stored.join("invoicefdp.exe");
    std::fs::write(&evil, b"MZ").unwrap();
    assert_eq!(click_of(&evil, &uploads), ChipClick::Reveal);
    // Gone from the store (evicted): still a path of the store, still never opened.
    assert_eq!(
        click_of(&stored.join("gone.pdf"), &uploads),
        ChipClick::Reveal
    );

    // The user's own files open, also one in a folder that merely starts alike.
    let mine = dir.path().join("report.pdf");
    std::fs::write(&mine, b"%PDF").unwrap();
    assert_eq!(click_of(&mine, &uploads), ChipClick::Open);
    let lookalike = dir.path().join("uploads2/x.pdf");
    std::fs::create_dir_all(lookalike.parent().unwrap()).unwrap();
    std::fs::write(&lookalike, b"%PDF").unwrap();
    assert_eq!(click_of(&lookalike, &uploads), ChipClick::Open);
}

#[cfg(unix)]
#[test]
fn a_link_into_the_store_is_judged_by_where_it_resolves() {
    let dir = tempfile::tempdir().unwrap();
    let real_uploads = dir.path().join("real-uploads");
    std::fs::create_dir_all(&real_uploads).unwrap();
    let evil = real_uploads.join("x.pdf");
    std::fs::write(&evil, b"MZ").unwrap();
    // The store is reached through a link (`~/.local` on some machines): the daemon reports
    // resolved paths, the GUI's own path to the store is the link.
    let linked = dir.path().join("uploads");
    std::os::unix::fs::symlink(&real_uploads, &linked).unwrap();
    assert_eq!(click_of(&evil, &linked), ChipClick::Reveal);
    assert_eq!(
        click_of(&linked.join("x.pdf"), &real_uploads),
        ChipClick::Reveal
    );
}

#[test]
fn every_kind_has_a_mark_and_a_label() {
    for kind in [
        FileKind::Text,
        FileKind::Pdf,
        FileKind::Docx,
        FileKind::Pptx,
        FileKind::Xlsx,
        FileKind::Image,
        FileKind::Archive,
        FileKind::Binary,
        FileKind::Dir,
    ] {
        assert!(!kind_label(kind).is_empty(), "{kind:?}");
        let _ = mark_of(kind);
    }
}

#[test]
fn documents_are_marked_by_their_format_and_the_rest_by_an_icon() {
    assert_eq!(mark_of(FileKind::Pdf), KindMark::Badge("PDF"));
    assert_eq!(mark_of(FileKind::Docx), KindMark::Badge("DOCX"));
    assert_eq!(mark_of(FileKind::Dir), KindMark::Folder);
    assert_eq!(mark_of(FileKind::Image), KindMark::Image);
    assert_eq!(mark_of(FileKind::Archive), KindMark::Archive);
    assert_eq!(mark_of(FileKind::Text), KindMark::Text);
}

#[test]
fn the_meta_line_names_size_and_type() {
    assert_eq!(meta_label(Some(2048), Some(FileKind::Pdf)), "2 KB · PDF");
    assert_eq!(meta_label(None, Some(FileKind::Dir)), "folder");
    assert_eq!(meta_label(Some(5), Some(FileKind::Dir)), "folder");
    assert_eq!(meta_label(None, Some(FileKind::Xlsx)), "XLSX");
    assert_eq!(meta_label(Some(2048), None), "2 KB · file");
    assert_eq!(meta_label(None, None), "file");
}

#[test]
fn a_name_alone_settles_only_what_its_extension_says() {
    assert_eq!(
        kind_of_path(Path::new("/x/report.PDF"), false),
        Some(FileKind::Pdf)
    );
    assert_eq!(kind_of_path(Path::new("/x/main.rs"), false), None);
    assert_eq!(
        kind_of_path(Path::new("/x/inbox"), true),
        Some(FileKind::Dir)
    );
    assert_eq!(kind_of_path(Path::new("/"), false), None);
}
