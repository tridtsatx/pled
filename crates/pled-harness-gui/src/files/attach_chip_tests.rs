use super::*;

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
