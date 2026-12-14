use std::time::Duration;

use pled_harness_image::store::hash_hex;
use tempfile::TempDir;

use super::*;

fn store() -> (TempDir, UploadStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = UploadStore::new(dir.path().join("uploads"));
    (dir, store)
}

fn chunk<'a>(
    hash: &'a str,
    name: &'a str,
    bytes: &'a [u8],
    offset: usize,
    len: usize,
) -> Chunk<'a> {
    Chunk {
        sha256: hash,
        name,
        size: bytes.len() as u64,
        offset: offset as u64,
        data: &bytes[offset..offset + len],
    }
}

fn age(path: &Path, secs: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(secs))
        .unwrap();
}

/// Uploads `bytes` whole under `name`; the hash it is stored under.
fn put(store: &UploadStore, name: &str, bytes: &[u8]) -> String {
    let hash = hash_hex(bytes);
    let progress = store
        .put_chunk(chunk(&hash, name, bytes, 0, bytes.len()))
        .unwrap();
    assert!(progress.done);
    hash
}

#[test]
fn a_file_in_pieces_lands_under_its_hash_and_name() {
    let (_dir, store) = store();
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let hash = hash_hex(&bytes);

    let first = store
        .put_chunk(chunk(&hash, "report.pdf", &bytes, 0, 400))
        .unwrap();
    assert_eq!(
        first,
        UploadProgress {
            received: 400,
            done: false
        }
    );
    assert!(
        store.path_of(&hash, "report.pdf").is_none(),
        "not yet stored"
    );
    let second = store
        .put_chunk(chunk(&hash, "report.pdf", &bytes, 400, 400))
        .unwrap();
    assert_eq!(
        second,
        UploadProgress {
            received: 800,
            done: false
        }
    );
    let last = store
        .put_chunk(chunk(&hash, "report.pdf", &bytes, 800, 200))
        .unwrap();
    assert_eq!(
        last,
        UploadProgress {
            received: 1000,
            done: true
        }
    );

    let path = store.path_of(&hash, "report.pdf").expect("stored");
    assert_eq!(path, store.root().join(&hash).join("report.pdf"));
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(count_partials(&store.root().join(".partial")), 0);
}

#[test]
fn a_file_the_host_holds_is_done_at_once_and_refreshed() {
    let (_dir, store) = store();
    let hash = put(&store, "a.txt", b"hello");
    let path = store.path_of(&hash, "a.txt").unwrap();
    age(&path, 3600);
    let before = fs::metadata(&path).unwrap().modified().unwrap();

    let again = store
        .put_chunk(chunk(&hash, "a.txt", b"hello", 0, 5))
        .unwrap();
    assert_eq!(
        again,
        UploadProgress {
            received: 5,
            done: true
        }
    );
    assert!(fs::metadata(&path).unwrap().modified().unwrap() > before);
}

#[test]
fn a_wrong_hash_is_refused_and_leaves_nothing() {
    let (_dir, store) = store();
    let bytes = b"the real content".to_vec();
    let lie = hash_hex(b"something else");
    let err = store
        .put_chunk(chunk(&lie, "x.bin", &bytes, 0, bytes.len()))
        .unwrap_err();
    assert!(matches!(err, UploadError::HashMismatch { .. }), "{err}");
    assert!(store.path_of(&lie, "x.bin").is_none());
    assert_eq!(count_partials(&store.root().join(".partial")), 0);
}

#[test]
fn oversize_and_malformed_chunks_are_refused() {
    let (_dir, store) = store();
    let hash = hash_hex(b"x");
    let big = Chunk {
        sha256: &hash,
        name: "huge.bin",
        size: MAX_UPLOAD_BYTES + 1,
        offset: 0,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(big),
        Err(UploadError::TooLarge { .. })
    ));

    let past_end = Chunk {
        sha256: &hash,
        name: "a",
        size: 1,
        offset: 1,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(past_end),
        Err(UploadError::OutOfRange { .. })
    ));

    let oversized_piece = vec![0u8; UPLOAD_CHUNK_BYTES + 1];
    let long = Chunk {
        sha256: &hash,
        name: "a",
        size: oversized_piece.len() as u64,
        offset: 0,
        data: &oversized_piece,
    };
    assert!(matches!(
        store.put_chunk(long),
        Err(UploadError::ChunkTooLarge { .. })
    ));

    let bad_hash = Chunk {
        sha256: "ABC",
        name: "a",
        size: 1,
        offset: 0,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(bad_hash),
        Err(UploadError::InvalidHash)
    ));
}

#[test]
fn a_piece_must_continue_what_is_held() {
    let (_dir, store) = store();
    let bytes = vec![7u8; 300];
    let hash = hash_hex(&bytes);
    store.put_chunk(chunk(&hash, "n", &bytes, 0, 100)).unwrap();
    let err = store
        .put_chunk(chunk(&hash, "n", &bytes, 200, 100))
        .unwrap_err();
    assert!(
        matches!(
            err,
            UploadError::Offset {
                held: 100,
                offset: 200
            }
        ),
        "{err}"
    );
    // Starting over from 0 is always allowed.
    store.put_chunk(chunk(&hash, "n", &bytes, 0, 100)).unwrap();
    store
        .put_chunk(chunk(&hash, "n", &bytes, 100, 100))
        .unwrap();
    let done = store
        .put_chunk(chunk(&hash, "n", &bytes, 200, 100))
        .unwrap();
    assert!(done.done);
}

#[test]
fn an_empty_file_is_a_complete_upload() {
    let (_dir, store) = store();
    let hash = put(&store, "empty.txt", b"");
    assert_eq!(
        fs::metadata(store.path_of(&hash, "empty.txt").unwrap())
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn only_a_few_uploads_may_be_in_flight() {
    let (_dir, store) = store();
    for i in 0..MAX_PARTIALS {
        let bytes = vec![i as u8; 10];
        let hash = hash_hex(&bytes);
        store.put_chunk(chunk(&hash, "p", &bytes, 0, 5)).unwrap();
    }
    let extra = vec![200u8; 10];
    let hash = hash_hex(&extra);
    let err = store
        .put_chunk(chunk(&hash, "p", &extra, 0, 5))
        .unwrap_err();
    assert!(matches!(err, UploadError::TooManyInFlight), "{err}");
}

#[test]
fn a_stale_half_sent_upload_makes_room() {
    let (_dir, store) = store();
    for i in 0..MAX_PARTIALS {
        let bytes = vec![i as u8; 10];
        let hash = hash_hex(&bytes);
        store.put_chunk(chunk(&hash, "p", &bytes, 0, 5)).unwrap();
    }
    let partials = store.root().join(".partial");
    for entry in fs::read_dir(&partials).unwrap().flatten() {
        age(&entry.path(), PARTIAL_TTL.as_secs() + 60);
    }
    let extra = vec![200u8; 10];
    let hash = hash_hex(&extra);
    store.put_chunk(chunk(&hash, "p", &extra, 0, 5)).unwrap();
    assert_eq!(count_partials(&partials), 1);
}

#[test]
fn eviction_takes_the_oldest_file_first_by_count() {
    let (_dir, store) = store();
    let store = store.with_caps(u64::MAX, 2);
    let old = put(&store, "old.txt", b"old");
    age(&store.path_of(&old, "old.txt").unwrap(), 300);
    let mid = put(&store, "mid.txt", b"mid");
    age(&store.path_of(&mid, "mid.txt").unwrap(), 200);
    // The third upload pushes the count over the cap: the oldest goes at once.
    let new = put(&store, "new.txt", b"new");

    assert!(store.path_of(&old, "old.txt").is_none(), "evicted");
    assert!(store.path_of(&mid, "mid.txt").is_some());
    assert!(
        store.path_of(&new, "new.txt").is_some(),
        "the new one stays"
    );
    assert!(
        !store.root().join(&old).exists(),
        "its hash directory went too"
    );
}

#[test]
fn eviction_holds_the_byte_cap_and_spares_recently_attached_files() {
    let (_dir, store) = store();
    let store = store.with_caps(10, usize::MAX);
    let a = put(&store, "a", b"aaaa");
    age(&store.path_of(&a, "a").unwrap(), 300);
    let b = put(&store, "b", b"bbbb");
    age(&store.path_of(&b, "b").unwrap(), 200);
    // Attaching `a` again makes it the freshest: `b` is the oldest now.
    touch(&store.path_of(&a, "a").unwrap());
    let c = put(&store, "c", b"cccc");

    assert!(store.path_of(&b, "b").is_none(), "least recently used");
    assert!(store.path_of(&a, "a").is_some());
    assert!(store.path_of(&c, "c").is_some());

    let report = store.evict().unwrap();
    assert_eq!(report.kept_files, 2);
    assert_eq!(report.kept_bytes, 8);
}

#[test]
fn explicit_eviction_reports_what_it_removed() {
    let (_dir, store) = store();
    put(&store, "a", b"aaaa");
    put(&store, "b", b"bbbb");
    let tight = store.clone().with_caps(4, usize::MAX);
    let report = tight.evict().unwrap();
    assert_eq!(report.removed_files, 1);
    assert_eq!(report.removed_bytes, 4);
    assert_eq!(report.kept_files, 1);
    // An empty or missing store is nothing to evict.
    let none = UploadStore::new(store.root().join("missing"));
    assert_eq!(none.evict().unwrap(), EvictReport::default());
}

#[test]
fn names_are_cleaned_to_one_safe_component() {
    assert_eq!(clean_name("report.pdf"), "report.pdf");
    assert_eq!(clean_name("../../etc/passwd"), "passwd");
    assert_eq!(clean_name("C:\\Users\\me\\a.docx"), "a.docx");
    assert_eq!(clean_name("a\nb\tc"), "a_b_c");
    assert_eq!(clean_name("what?*.txt"), "what__.txt");
    assert_eq!(clean_name(".bashrc"), ".bashrc");
    assert_eq!(clean_name("trailing. . "), "trailing");
    assert_eq!(clean_name(".."), "file");
    assert_eq!(clean_name(""), "file");
    assert_eq!(clean_name("dir/"), "file");
    let long = "x".repeat(500);
    assert_eq!(clean_name(&long).len(), UPLOAD_NAME_MAX_BYTES);
}

#[test]
fn a_hostile_name_cannot_leave_the_hash_directory() {
    let (_dir, store) = store();
    let hash = put(&store, "../../outside.txt", b"data");
    let path = store.path_of(&hash, "../../outside.txt").unwrap();
    assert_eq!(path, store.root().join(&hash).join("outside.txt"));
    assert!(!store.root().parent().unwrap().join("outside.txt").exists());
}
