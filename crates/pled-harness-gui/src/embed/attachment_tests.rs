use super::*;

#[test]
fn a_selection_is_headed_by_its_place_and_fenced_with_its_language() {
    let block = selection_block(
        Some(Path::new("src/main.rs")),
        Some(&(10..=12)),
        "fn main() {}\n",
    );
    assert_eq!(block, "src/main.rs:10-12\n```rs\nfn main() {}\n```\n\n");
}

#[test]
fn one_line_and_no_path_variants() {
    let one = selection_block(Some(Path::new("a.py")), Some(&(7..=7)), "x = 1");
    assert_eq!(one, "a.py:7\n```py\nx = 1\n```\n\n");
    let bare = selection_block(None, None, "echo hi");
    assert_eq!(bare, "```\necho hi\n```\n\n");
}

#[test]
fn the_fence_outgrows_backticks_inside_the_text() {
    let block = selection_block(None, None, "a ``` b ```` c");
    assert!(block.starts_with("`````\n"), "{block}");
    assert!(block.ends_with("\n`````\n\n"), "{block}");
}

#[test]
fn long_selections_are_cut_on_a_char_boundary() {
    let text = "é".repeat(MAX_SELECTION_BYTES);
    let (kept, cut) = cap(&text);
    assert!(cut);
    assert!(kept.len() <= MAX_SELECTION_BYTES);
    assert!(text.starts_with(kept));
    assert!(selection_block(None, None, &text).contains("… (selection cut)"));
    assert_eq!(cap("short"), ("short", false));
}

#[test]
fn a_selection_submission_is_the_message_then_the_block() {
    let cwd = Path::new("/work");
    let selection = Attachment::Selection {
        path: Some(PathBuf::from("/work/src/lib.rs")),
        lines: Some(1..=2),
        text: "a\nb".to_owned(),
    };
    let (text, images, files) = submission(&selection, "  review this  ", cwd).expect("selection");
    assert_eq!(text, "review this\n\nsrc/lib.rs:1-2\n```rs\na\nb\n```");
    assert!(images.is_empty());
    assert!(files.is_empty());

    let bare = Attachment::Selection {
        path: None,
        lines: None,
        text: "x".to_owned(),
    };
    let (text, _, _) = submission(&bare, "", cwd).expect("selection");
    assert_eq!(text, "```\nx\n```");
}

#[test]
fn a_path_submission_attaches_the_file_and_leaves_the_message_alone() {
    let dir = tempfile::tempdir().expect("scratch dir");
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "hi").expect("file");
    let (text, images, files) =
        submission(&Attachment::Path(file.clone()), "summarise", dir.path()).expect("path");
    assert_eq!(text, "summarise");
    assert!(images.is_empty());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path.as_deref(), Some(file.as_path()));
    assert_eq!(files[0].name, "notes.txt");
    assert!(!files[0].is_dir);

    let (text, _, files) =
        submission(&Attachment::Path(dir.path().to_path_buf()), "", dir.path()).expect("folder");
    assert_eq!(text, "");
    assert!(files[0].is_dir);
}
