use super::*;

fn stat(path: &str, kind: PathKind, bytes: u64, entries: u32, capped: bool) -> PathStat {
    PathStat {
        asked: path.into(),
        path: path.into(),
        kind,
        bytes,
        entries,
        entries_capped: capped,
    }
}

#[test]
fn a_card_shows_kind_name_and_size() {
    let card = FileCard::from_stat(
        &stat("/w/site/index.html", PathKind::File, 2048, 0, false),
        Some(42),
    );
    assert_eq!(card.name, "index.html");
    assert_eq!(card.kind, CardKind::File(FileKind::Html));
    assert_eq!(card.meta, "2.0 KiB");
    assert_eq!(card.link(), "file:///w/site/index.html#L42");
    assert_eq!(
        card.preview_url().as_deref(),
        Some("file:///w/site/index.html")
    );

    let shot = FileCard::from_stat(&stat("/w/shot.png", PathKind::File, 10, 0, false), None);
    assert_eq!(shot.link(), "file:///w/shot.png");
    assert_eq!(shot.kind, CardKind::File(FileKind::Image));
    assert_eq!(shot.preview_url(), None);
}

#[test]
fn a_folder_card_counts_its_items() {
    assert_eq!(
        FileCard::from_stat(&stat("/w/out", PathKind::Dir, 0, 1, false), None).meta,
        "1 item"
    );
    assert_eq!(
        size_label(&stat("/w/out", PathKind::Dir, 0, 3, false)),
        "3 items"
    );
    assert_eq!(
        size_label(&stat("/w/big", PathKind::Dir, 0, 10_000, true)),
        "10000+ items"
    );
    assert_eq!(
        FileCard::from_stat(&stat("/w/out/", PathKind::Dir, 0, 0, false), None).name,
        "out"
    );
}
