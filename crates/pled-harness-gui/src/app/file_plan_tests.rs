use std::path::PathBuf;

use super::*;

fn local(path: &str) -> ComposerFile {
    let path = PathBuf::from(path);
    ComposerFile {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        path: Some(path),
        size_bytes: Some(10),
        is_dir: false,
        uploaded: None,
        inline_bytes: None,
    }
}

fn on_host(name: &str, hash: &str) -> ComposerFile {
    ComposerFile {
        path: None,
        name: name.to_owned(),
        size_bytes: None,
        is_dir: false,
        uploaded: Some(hash.to_owned()),
        inline_bytes: None,
    }
}

#[test]
fn this_computers_daemon_gets_paths_and_nothing_is_uploaded() {
    let plan = plan_files(vec![local("/home/u/a.pdf"), local("/home/u/inbox")], false);
    assert_eq!(
        plan,
        vec![
            FileSlot::Ready(FileAttachment::Path {
                path: "/home/u/a.pdf".into()
            }),
            FileSlot::Ready(FileAttachment::Path {
                path: "/home/u/inbox".into()
            }),
        ]
    );
    assert_eq!(ready_files(&plan).map(|files| files.len()), Some(2));
}

#[test]
fn a_remote_host_is_sent_what_it_does_not_hold_and_nothing_else() {
    let plan = plan_files(
        vec![local("/home/u/a.pdf"), on_host("b.docx", &"ab".repeat(32))],
        true,
    );
    assert_eq!(
        plan,
        vec![
            FileSlot::Upload(PathBuf::from("/home/u/a.pdf")),
            FileSlot::Ready(FileAttachment::Upload {
                hash: "ab".repeat(32),
                name: "b.docx".into(),
            }),
        ],
        "order is kept"
    );
    assert_eq!(ready_files(&plan), None, "one file still has to go up");

    let all_there = plan_files(vec![on_host("b.docx", &"cd".repeat(32))], true);
    assert_eq!(ready_files(&all_there).map(|files| files.len()), Some(1));
}

#[test]
fn a_chip_with_nothing_to_attach_is_dropped() {
    let ghost = ComposerFile {
        path: None,
        name: "gone".into(),
        size_bytes: None,
        is_dir: false,
        uploaded: None,
        inline_bytes: None,
    };
    assert!(plan_files(vec![ghost], true).is_empty());
}
