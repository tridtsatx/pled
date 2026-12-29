use pled_harness_types::DirEntry;

use super::*;

fn page(offset: u64, text: &str, next: Option<u64>, total: u64) -> PathPage {
    PathPage {
        asked: "src/main.rs".into(),
        path: "/work/src/main.rs".into(),
        kind: PathKind::File,
        offset,
        next,
        total_bytes: total,
        text: text.to_owned(),
        binary: false,
        image_base64: None,
        entries: Vec::new(),
        more_entries: false,
    }
}

#[test]
fn pages_a_file_like_the_output_viewer() {
    let mut viewer = FileViewer::new("src/main.rs".into());
    assert_eq!(viewer.status(), "Nothing loaded.");
    assert_eq!(viewer.open(), Some(0));
    assert_eq!(viewer.status(), "Loading…");
    assert!(viewer.apply(page(0, "a\n", Some(2), 4096)));
    assert_eq!(viewer.path(), "/work/src/main.rs");
    assert_eq!(viewer.status(), "0 B – 2 B of 4.0 KiB");
    assert_eq!(viewer.go(PageNav::Next), Some(2));
    assert!(viewer.apply(page(2, "b\n", None, 4096)));
    assert!(viewer.pager().can(PageNav::Prev));
    assert_eq!(viewer.go(PageNav::Last), None, "already at the end");
    assert_eq!(viewer.go(PageNav::First), Some(0));
}

#[test]
fn drops_pages_of_another_path_or_not_asked_for() {
    let mut viewer = FileViewer::new("other.rs".into());
    viewer.open();
    assert!(!viewer.apply(page(0, "a\n", None, 2)), "another path");
    let mut viewer = FileViewer::new("src/main.rs".into());
    assert!(!viewer.apply(page(0, "a\n", None, 2)), "nothing asked");
}

#[test]
fn a_whole_file_and_a_folder_have_short_status_lines() {
    let mut viewer = FileViewer::new("src/main.rs".into());
    viewer.open();
    viewer.apply(page(0, "fn main() {}\n", None, 13));
    assert_eq!(viewer.status(), "13 B");
    assert!(!viewer.pager().can(PageNav::Last));

    let mut viewer = FileViewer::new("src".into());
    viewer.open();
    let mut dir = page(0, "", None, 0);
    dir.asked = "src".into();
    dir.kind = PathKind::Dir;
    dir.entries = vec![DirEntry {
        name: "main.rs".into(),
        dir: false,
        bytes: 13,
    }];
    dir.more_entries = true;
    assert!(viewer.apply(dir));
    assert_eq!(viewer.status(), "1+ items");
}

#[test]
fn reload_preserves_back_stack_and_bumps_generation() {
    let mut viewer = FileViewer::new("src/main.rs".into());
    assert_eq!(viewer.open(), Some(0));
    assert!(viewer.apply(page(0, "a\n", Some(2), 4096)));
    assert!(!viewer.pager().can(PageNav::Prev));
    assert!(viewer.pager().is_multi_page());
    let gen1 = viewer.generation();

    assert_eq!(viewer.go(PageNav::Next), Some(2));
    assert!(viewer.apply(page(2, "b\n", None, 4096)));
    assert!(viewer.pager().can(PageNav::Prev));
    let gen2 = viewer.generation();
    assert!(gen2 > gen1);

    assert_eq!(viewer.reload(), Some(2));
    assert!(viewer.apply(page(2, "c\n", None, 4096)));
    assert!(viewer.pager().can(PageNav::Prev));
    assert!(viewer.generation() > gen2);
}

#[test]
fn markdown_view_mode_applies_only_to_first_page_of_text_markdown() {
    let mut viewer = FileViewer::new("docs/README.md".into());
    assert!(!viewer.can_render_markdown());
    assert_eq!(viewer.effective_view_mode(), FileViewMode::Source);

    viewer.open();
    let mut md_page = page(0, "# Hello\n", None, 8);
    md_page.asked = "docs/README.md".into();
    md_page.path = "/work/docs/README.md".into();
    assert!(viewer.apply(md_page));
    assert!(!viewer.pager().is_multi_page());
    assert!(viewer.can_render_markdown());
    assert_eq!(viewer.effective_view_mode(), FileViewMode::Rendered);

    let gen_before = viewer.generation();
    assert!(viewer.set_view_mode(FileViewMode::Source));
    assert!(!viewer.set_view_mode(FileViewMode::Source));
    assert!(viewer.generation() > gen_before);
    assert_eq!(viewer.effective_view_mode(), FileViewMode::Source);

    // Later page forces Source even when Rendered was requested.
    assert!(viewer.set_view_mode(FileViewMode::Rendered));
    assert_eq!(viewer.reload(), Some(0));
    let mut later = page(100, "tail", None, 104);
    later.asked = "docs/README.md".into();
    later.path = "/work/docs/README.md".into();
    assert!(viewer.apply(later));
    assert!(!viewer.can_render_markdown());
    assert_eq!(viewer.effective_view_mode(), FileViewMode::Source);
}
