use std::path::PathBuf;

use base64::Engine;
use serde_json::json;

use super::*;

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[test]
fn an_image_block_becomes_a_base64_blob_with_its_mime() {
    let block = json!({"type": "image", "data": b64(b"png!"), "mimeType": "image/png"});
    let blob = blob_of(&block, 0).expect("kept").expect("a blob");
    assert_eq!(blob.kind, "image");
    assert_eq!(blob.mime, "image/png");
    assert_eq!(blob.payload, BlobPayload::Base64(b64(b"png!")));
}

#[test]
fn resources_keep_text_or_binary_and_links_have_nothing_to_store() {
    let text = json!({"type": "resource", "resource": {"uri": "file:///a.md", "text": "hi", "mimeType": "text/markdown"}});
    let blob = blob_of(&text, 0).expect("kept").expect("a blob");
    assert_eq!(blob.payload, BlobPayload::Text("hi".into()));
    assert_eq!(blob.uri.as_deref(), Some("file:///a.md"));

    let bin = json!({"type": "resource", "resource": {"uri": "u", "blob": b64(b"\x00\x01")}});
    let blob = blob_of(&bin, 0).expect("kept").expect("a blob");
    assert_eq!(blob.mime, "application/octet-stream");

    let link = json!({"type": "resource_link", "uri": "file:///x", "name": "x"});
    assert_eq!(blob_of(&link, 0), Ok(None));
}

#[test]
fn an_oversized_or_surplus_block_is_dropped_with_a_note() {
    let huge = json!({"type": "image", "data": "A".repeat(MAX_BLOB_ENCODED_BYTES + 1), "mimeType": "image/png"});
    let note = blob_of(&huge, 0).expect_err("over the cap");
    assert!(note.contains("exceeds"), "{note}");

    let small = json!({"type": "image", "data": b64(b"x"), "mimeType": "image/png"});
    let note = blob_of(&small, MAX_BLOBS_PER_CALL).expect_err("one too many");
    assert!(note.contains("more than"), "{note}");
}

#[test]
fn an_image_is_written_decoded_into_the_dir() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = BlobStore::new(tmp.path().join("mcp"));
    let block = json!({"type": "image", "data": b64(b"PNGDATA"), "mimeType": "image/png"});
    let blob = blob_of(&block, 0).unwrap().unwrap();
    let saved = store.save("gh/shot", &blob).expect("saved");
    assert_eq!(std::fs::read(&saved.path).expect("read"), b"PNGDATA");
    assert_eq!(saved.bytes, 7);
    let name = saved
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("gh_shot-") && name.ends_with(".png"),
        "{name}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&saved.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn invalid_base64_is_an_error_not_a_file() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = BlobStore::new(tmp.path().to_path_buf());
    let blob = McpBlob {
        kind: "image".into(),
        mime: "image/png".into(),
        uri: None,
        payload: BlobPayload::Base64("!!not base64!!".into()),
    };
    assert!(store.save("x", &blob).is_err());
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn the_oldest_files_make_room_past_the_count_cap() {
    let tmp = tempfile::tempdir().expect("tmp");
    let store = BlobStore::new(tmp.path().to_path_buf());
    let mut first = None;
    for i in 0..MAX_STORE_FILES + 5 {
        let saved = store.save_text("out", &format!("n{i}")).expect("saved");
        first.get_or_insert(saved.path);
        // distinct mtimes on coarse filesystems
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let count = std::fs::read_dir(tmp.path()).unwrap().count();
    assert!(count <= MAX_STORE_FILES, "{count} files");
    assert!(!first.unwrap().exists(), "the oldest file was evicted");
}

#[test]
fn extensions_follow_the_mime_type() {
    assert_eq!(extension_for("image/png; charset=x"), "png");
    assert_eq!(extension_for("application/zip"), "bin");
}

#[test]
fn an_empty_dir_never_writes_into_the_working_directory() {
    let store = BlobStore::new(PathBuf::new());
    assert!(store.save_text("x", "t").is_err());
}
