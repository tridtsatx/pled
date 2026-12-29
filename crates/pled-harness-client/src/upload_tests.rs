use std::sync::{Arc, Mutex};

use pled_harness_types::{MAX_UPLOAD_BYTES, Reply, Request, UPLOAD_CHUNK_BYTES, UploadProgress};
use sha2::{Digest, Sha256};

use super::*;

/// What the fake host saw: every chunk, decoded.
#[derive(Default)]
struct Seen {
    chunks: Vec<(u64, Vec<u8>)>,
    /// The upload id each chunk carried.
    ids: Vec<Option<String>>,
    hash: String,
    name: String,
    size: u64,
}

/// The id the fake host names its upload with.
const UPLOAD_ID: &str = "0123456789abcdef0123456789abcdef";

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A host that keeps what it is sent and says `done` when the file is whole.
fn host(
    seen: Arc<Mutex<Seen>>,
) -> impl FnMut(Request) -> std::future::Ready<Result<Reply, ClientError>> {
    move |request| {
        let Request::UploadChunk {
            sha256,
            name,
            size,
            offset,
            upload,
            data,
        } = request
        else {
            panic!("only chunks are sent");
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("base64");
        assert!(bytes.len() <= UPLOAD_CHUNK_BYTES);
        let mut seen = seen.lock().unwrap();
        seen.hash = sha256;
        seen.name = name;
        seen.size = size;
        let received = offset + bytes.len() as u64;
        seen.chunks.push((offset, bytes));
        seen.ids.push(upload);
        let done = received == size;
        std::future::ready(Ok(Reply::Upload(UploadProgress {
            received,
            done,
            upload: (!done).then(|| UPLOAD_ID.to_owned()),
        })))
    }
}

fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[tokio::test]
async fn a_big_file_goes_in_order_and_adds_up() {
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..(2 * UPLOAD_CHUNK_BYTES + 1000) as u32)
        .map(|i| (i % 253) as u8)
        .collect();
    let path = write(&dir, "report.pdf", &bytes);
    let seen = Arc::new(Mutex::new(Seen::default()));

    let uploaded = upload_with(&path, host(seen.clone()))
        .await
        .expect("upload");

    assert_eq!(uploaded.name, "report.pdf");
    assert_eq!(uploaded.size, bytes.len() as u64);
    assert_eq!(uploaded.hash, hex(&bytes));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.chunks.len(), 3);
    let offsets: Vec<u64> = seen.chunks.iter().map(|(offset, _)| *offset).collect();
    assert_eq!(
        offsets,
        vec![0, UPLOAD_CHUNK_BYTES as u64, 2 * UPLOAD_CHUNK_BYTES as u64]
    );
    let joined: Vec<u8> = seen.chunks.iter().flat_map(|(_, c)| c.clone()).collect();
    assert_eq!(joined, bytes);
    assert_eq!(seen.hash, uploaded.hash);
    // The first piece has no id; the host names the upload and every later piece carries it.
    assert_eq!(
        seen.ids,
        vec![None, Some(UPLOAD_ID.to_owned()), Some(UPLOAD_ID.to_owned())]
    );
}

#[tokio::test]
async fn a_file_the_host_holds_is_sent_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "again.bin", &vec![9u8; 3 * UPLOAD_CHUNK_BYTES]);
    let count = Arc::new(Mutex::new(0));
    let counter = count.clone();
    let uploaded = upload_with(&path, move |_| {
        *counter.lock().unwrap() += 1;
        std::future::ready(Ok(Reply::Upload(UploadProgress {
            received: 3 * UPLOAD_CHUNK_BYTES as u64,
            done: true,
            upload: None,
        })))
    })
    .await
    .expect("upload");
    assert_eq!(
        *count.lock().unwrap(),
        1,
        "the host said done to the first chunk"
    );
    assert_eq!(uploaded.size, 3 * UPLOAD_CHUNK_BYTES as u64);
}

#[tokio::test]
async fn an_empty_file_is_one_empty_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "empty.txt", b"");
    let seen = Arc::new(Mutex::new(Seen::default()));
    let uploaded = upload_with(&path, host(seen.clone()))
        .await
        .expect("upload");
    assert_eq!(uploaded.hash, hex(b""));
    assert_eq!(seen.lock().unwrap().chunks, vec![(0, Vec::new())]);
}

#[tokio::test]
async fn the_hosts_refusal_comes_back_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "x.txt", b"data");
    let err = upload_with(&path, |_| {
        std::future::ready(Ok(Reply::Error {
            message: "too many uploads are in progress".into(),
        }))
    })
    .await
    .expect_err("refused");
    assert!(
        matches!(err, ClientError::Daemon(ref m) if m.contains("too many uploads")),
        "{err}"
    );
}

#[tokio::test]
async fn a_folder_and_an_oversize_file_are_refused_before_anything_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let never = |_: Request| -> std::future::Ready<Result<Reply, ClientError>> {
        panic!("nothing may be sent")
    };
    let err = upload_with(dir.path(), never).await.expect_err("a folder");
    assert!(err.to_string().contains("only files"), "{err}");

    let big = dir.path().join("huge.bin");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(MAX_UPLOAD_BYTES + 1).unwrap();
    drop(file);
    let err = upload_with(&big, never).await.expect_err("too large");
    assert!(err.to_string().contains("upload limit"), "{err}");

    let err = upload_with(&dir.path().join("missing"), never)
        .await
        .expect_err("missing");
    assert!(matches!(err, ClientError::Io(_)), "{err}");
}

#[tokio::test]
async fn a_host_that_loses_count_stops_the_upload() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "n.bin", &vec![1u8; 2 * UPLOAD_CHUNK_BYTES]);
    let err = upload_with(&path, |_| {
        std::future::ready(Ok(Reply::Upload(UploadProgress {
            received: 5,
            done: false,
            upload: Some(UPLOAD_ID.to_owned()),
        })))
    })
    .await
    .expect_err("the host's count does not match");
    assert!(err.to_string().contains("changed while"), "{err}");
}

#[tokio::test]
async fn upload_bytes_chunks_in_order_and_hashes() {
    let bytes: Vec<u8> = (0..(2 * UPLOAD_CHUNK_BYTES + 123) as u32)
        .map(|i| (i % 251) as u8)
        .collect();
    let seen = Arc::new(Mutex::new(Seen::default()));

    let uploaded = upload_bytes_with("clip.png", &bytes, host(seen.clone()))
        .await
        .expect("upload bytes");

    assert_eq!(uploaded.name, "clip.png");
    assert_eq!(uploaded.size, bytes.len() as u64);
    assert_eq!(uploaded.hash, hex(&bytes));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.chunks.len(), 3);
    assert_eq!(seen.name, "clip.png");
    assert_eq!(seen.size, bytes.len() as u64);
    let offsets: Vec<u64> = seen.chunks.iter().map(|(offset, _)| *offset).collect();
    assert_eq!(
        offsets,
        vec![0, UPLOAD_CHUNK_BYTES as u64, 2 * UPLOAD_CHUNK_BYTES as u64]
    );
    let joined: Vec<u8> = seen.chunks.iter().flat_map(|(_, c)| c.clone()).collect();
    assert_eq!(joined, bytes);
    assert_eq!(
        seen.ids,
        vec![None, Some(UPLOAD_ID.to_owned()), Some(UPLOAD_ID.to_owned())]
    );
}

#[tokio::test]
async fn upload_bytes_empty_sends_one_empty_chunk() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let uploaded = upload_bytes_with("empty.bin", b"", host(seen.clone()))
        .await
        .expect("upload empty bytes");
    assert_eq!(uploaded.hash, hex(b""));
    assert_eq!(uploaded.size, 0);
    assert_eq!(seen.lock().unwrap().chunks, vec![(0, Vec::new())]);
}

#[tokio::test]
async fn upload_bytes_deduplicates_when_host_replies_done() {
    let bytes = vec![7u8; 2 * UPLOAD_CHUNK_BYTES];
    let total = bytes.len() as u64;
    let count = Arc::new(Mutex::new(0));
    let counter = count.clone();
    let uploaded = upload_bytes_with("dup.png", &bytes, move |_| {
        *counter.lock().unwrap() += 1;
        std::future::ready(Ok(Reply::Upload(UploadProgress {
            received: total,
            done: true,
            upload: None,
        })))
    })
    .await
    .expect("dedup upload");
    assert_eq!(*count.lock().unwrap(), 1);
    assert_eq!(uploaded.size, total);
}

#[tokio::test]
async fn upload_bytes_refuses_oversize_before_sending() {
    let never = |_: Request| -> std::future::Ready<Result<Reply, ClientError>> {
        panic!("nothing may be sent")
    };
    let err = upload_bytes_with_limit("big.bin", b"12345", 4, never)
        .await
        .expect_err("oversize");
    assert!(err.to_string().contains("upload limit"), "{err}");
    assert!(matches!(err, ClientError::Io(ref e) if e.kind() == std::io::ErrorKind::InvalidInput));
}

#[tokio::test]
async fn upload_bytes_reports_mismatch_and_daemon_refusal() {
    let bytes = vec![3u8; UPLOAD_CHUNK_BYTES + 10];
    let err = upload_bytes_with("bad.bin", &bytes, |_| {
        std::future::ready(Ok(Reply::Upload(UploadProgress {
            received: 4,
            done: false,
            upload: Some(UPLOAD_ID.to_owned()),
        })))
    })
    .await
    .expect_err("mismatch");
    assert!(err.to_string().contains("changed while"), "{err}");

    let err = upload_bytes_with("refused.bin", b"abc", |_| {
        std::future::ready(Ok(Reply::Error {
            message: "quota exceeded".into(),
        }))
    })
    .await
    .expect_err("refused");
    assert!(
        matches!(err, ClientError::Daemon(ref m) if m.contains("quota exceeded")),
        "{err}"
    );
}
