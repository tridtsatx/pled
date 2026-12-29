use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use pled_harness_image::store::hash_hex;
use pled_harness_types::{
    MAX_UPLOAD_MESSAGE_BYTES, MAX_UPLOAD_STORE_BYTES, MAX_UPLOADS_IN_FLIGHT, MAX_UPLOADS_PER_OWNER,
    UPLOAD_NAME_MAX_BYTES,
};
use tempfile::TempDir;

use super::*;

fn store() -> (TempDir, UploadStore, UploadScope) {
    let dir = tempfile::tempdir().unwrap();
    let store = UploadStore::new(dir.path().join("uploads"));
    let scope = store.scope("device-a");
    (dir, store, scope)
}

fn chunk<'a>(
    hash: &'a str,
    name: &'a str,
    bytes: &'a [u8],
    offset: usize,
    len: usize,
    upload: Option<&'a str>,
) -> Chunk<'a> {
    Chunk {
        sha256: hash,
        name,
        size: bytes.len() as u64,
        offset: offset as u64,
        upload,
        data: &bytes[offset..offset + len],
    }
}

fn age(path: &Path, secs: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(secs))
        .unwrap();
}

fn partial_files(store: &UploadStore) -> usize {
    fs::read_dir(store.partial_dir()).map_or(0, |entries| entries.flatten().count())
}

/// Uploads `bytes` whole under `name` in one piece; the hash it is stored under.
fn put(store: &UploadStore, scope: &UploadScope, name: &str, bytes: &[u8]) -> String {
    let hash = hash_hex(bytes);
    let progress = store
        .put_chunk(scope, chunk(&hash, name, bytes, 0, bytes.len(), None))
        .unwrap();
    assert!(progress.done);
    hash
}

/// Starts an upload of `bytes` with its first `len` bytes; the id the host named it with.
fn start(store: &UploadStore, scope: &UploadScope, bytes: &[u8], len: usize) -> String {
    let hash = hash_hex(bytes);
    let progress = store
        .put_chunk(scope, chunk(&hash, "p", bytes, 0, len, None))
        .unwrap();
    assert!(!progress.done);
    progress
        .upload
        .expect("the host names an unfinished upload")
}

#[test]
fn a_file_in_pieces_lands_under_its_hash_and_a_safe_name() {
    let (_dir, store, scope) = store();
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let hash = hash_hex(&bytes);

    let first = store
        .put_chunk(
            &scope,
            chunk(&hash, "quarterly report.pdf", &bytes, 0, 400, None),
        )
        .unwrap();
    assert_eq!((first.received, first.done), (400, false));
    let id = first.upload.expect("named by the first reply");
    assert!(
        store.path_of(&hash, "quarterly report.pdf").is_none(),
        "not yet stored"
    );
    let second = store
        .put_chunk(
            &scope,
            chunk(&hash, "quarterly report.pdf", &bytes, 400, 400, Some(&id)),
        )
        .unwrap();
    assert_eq!((second.received, second.done), (800, false));
    assert_eq!(second.upload.as_deref(), Some(id.as_str()));
    let last = store
        .put_chunk(
            &scope,
            chunk(&hash, "quarterly report.pdf", &bytes, 800, 200, Some(&id)),
        )
        .unwrap();
    assert_eq!(
        last,
        UploadProgress {
            received: 1000,
            done: true,
            upload: None
        }
    );

    let path = store
        .path_of(&hash, "quarterly report.pdf")
        .expect("stored");
    assert_eq!(
        path,
        store.root().join(&hash).join("quarterly_report.pdf"),
        "the name on disk is the safe one"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(partial_files(&store), 0);
    assert_eq!(store.in_flight(), 0);
}

#[test]
fn a_file_the_host_holds_is_done_at_once_and_refreshed() {
    let (_dir, store, scope) = store();
    let hash = put(&store, &scope, "a.txt", b"hello");
    let path = store.path_of(&hash, "a.txt").unwrap();
    age(&path, 3600);
    let before = fs::metadata(&path).unwrap().modified().unwrap();

    let again = store
        .put_chunk(&scope, chunk(&hash, "a.txt", b"hello", 0, 5, None))
        .unwrap();
    assert_eq!(
        again,
        UploadProgress {
            received: 5,
            done: true,
            upload: None
        }
    );
    assert!(fs::metadata(&path).unwrap().modified().unwrap() > before);
    assert_eq!(store.in_flight(), 0, "no slot is spent on a stored file");
}

#[test]
fn a_wrong_hash_is_refused_and_leaves_nothing() {
    let (_dir, store, scope) = store();
    let bytes = b"the real content".to_vec();
    let lie = hash_hex(b"something else");
    let err = store
        .put_chunk(&scope, chunk(&lie, "x.bin", &bytes, 0, bytes.len(), None))
        .unwrap_err();
    assert!(matches!(err, UploadError::HashMismatch { .. }), "{err}");
    assert!(store.path_of(&lie, "x.bin").is_none());
    assert_eq!(partial_files(&store), 0);
    assert_eq!(store.in_flight(), 0);
}

#[test]
fn a_wrong_hash_after_several_pieces_is_caught_by_the_running_hash() {
    let (_dir, store, scope) = store();
    let bytes = vec![5u8; 300];
    let lie = hash_hex(b"not these bytes");
    let first = store
        .put_chunk(&scope, chunk(&lie, "n", &bytes, 0, 150, None))
        .unwrap();
    let id = first.upload.unwrap();
    let err = store
        .put_chunk(&scope, chunk(&lie, "n", &bytes, 150, 150, Some(&id)))
        .unwrap_err();
    assert!(matches!(err, UploadError::HashMismatch { .. }), "{err}");
    assert_eq!(partial_files(&store), 0);
    assert_eq!(store.in_flight(), 0);
}

#[test]
fn oversize_and_malformed_chunks_are_refused() {
    let (_dir, store, scope) = store();
    let hash = hash_hex(b"x");
    let big = Chunk {
        sha256: &hash,
        name: "huge.bin",
        size: MAX_UPLOAD_BYTES + 1,
        offset: 0,
        upload: None,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(&scope, big),
        Err(UploadError::TooLarge { .. })
    ));

    let past_end = Chunk {
        sha256: &hash,
        name: "a",
        size: 1,
        offset: 1,
        upload: None,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(&scope, past_end),
        Err(UploadError::OutOfRange { .. })
    ));

    let oversized_piece = vec![0u8; UPLOAD_CHUNK_BYTES + 1];
    let long = Chunk {
        sha256: &hash,
        name: "a",
        size: oversized_piece.len() as u64,
        offset: 0,
        upload: None,
        data: &oversized_piece,
    };
    assert!(matches!(
        store.put_chunk(&scope, long),
        Err(UploadError::ChunkTooLarge { .. })
    ));

    let bad_hash = Chunk {
        sha256: "ABC",
        name: "a",
        size: 1,
        offset: 0,
        upload: None,
        data: b"x",
    };
    assert!(matches!(
        store.put_chunk(&scope, bad_hash),
        Err(UploadError::InvalidHash)
    ));
}

#[test]
fn a_piece_must_continue_what_is_held_and_the_upload_survives_the_refusal() {
    let (_dir, store, scope) = store();
    let bytes = vec![7u8; 300];
    let hash = hash_hex(&bytes);
    let id = store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 0, 100, None))
        .unwrap()
        .upload
        .unwrap();
    let err = store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 200, 100, Some(&id)))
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
    // The same piece again (a lost reply) is refused with what the host holds, and the
    // client continues from there.
    let again = store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 0, 100, Some(&id)))
        .unwrap_err();
    assert!(
        matches!(
            again,
            UploadError::Offset {
                held: 100,
                offset: 0
            }
        ),
        "{again}"
    );
    store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 100, 100, Some(&id)))
        .unwrap();
    let done = store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 200, 100, Some(&id)))
        .unwrap();
    assert!(done.done);
}

#[test]
fn a_piece_of_an_upload_the_host_does_not_know_is_refused() {
    let (_dir, store, scope) = store();
    let bytes = vec![3u8; 200];
    let hash = hash_hex(&bytes);
    // Past the start without an id, or with an invented one.
    assert!(matches!(
        store.put_chunk(&scope, chunk(&hash, "n", &bytes, 100, 100, None)),
        Err(UploadError::UnknownUpload)
    ));
    assert!(matches!(
        store.put_chunk(
            &scope,
            chunk(&hash, "n", &bytes, 100, 100, Some("0123456789abcdef"))
        ),
        Err(UploadError::UnknownUpload)
    ));

    // Another connection's id, and the id of another file, do not work either.
    let id = start(&store, &scope, &bytes, 100);
    let stranger = store.scope("device-b");
    assert!(matches!(
        store.put_chunk(&stranger, chunk(&hash, "n", &bytes, 100, 100, Some(&id))),
        Err(UploadError::UnknownUpload)
    ));
    let other = vec![4u8; 200];
    let other_hash = hash_hex(&other);
    assert!(matches!(
        store.put_chunk(&scope, chunk(&other_hash, "n", &other, 100, 100, Some(&id))),
        Err(UploadError::UnknownUpload)
    ));
    // The owner can still finish.
    let done = store
        .put_chunk(&scope, chunk(&hash, "n", &bytes, 100, 100, Some(&id)))
        .unwrap();
    assert!(done.done);
}

#[test]
fn two_uploads_of_the_same_file_do_not_start_each_other_over() {
    let dir = tempfile::tempdir().unwrap();
    let store = UploadStore::new(dir.path().join("uploads"));
    let (a, b) = (store.scope("window-a"), store.scope("window-b"));
    let bytes: Vec<u8> = (0..900u32).map(|i| (i % 249) as u8).collect();
    let hash = hash_hex(&bytes);

    // Interleaved: each window's first piece comes before the other's second.
    let id_a = store
        .put_chunk(&a, chunk(&hash, "same.bin", &bytes, 0, 300, None))
        .unwrap()
        .upload
        .unwrap();
    let id_b = store
        .put_chunk(&b, chunk(&hash, "same.bin", &bytes, 0, 300, None))
        .unwrap()
        .upload
        .unwrap();
    assert_ne!(id_a, id_b, "each upload has its own id and its own partial");
    assert_eq!(partial_files(&store), 2);
    for (scope, id) in [(&a, &id_a), (&b, &id_b)] {
        let mid = store
            .put_chunk(scope, chunk(&hash, "same.bin", &bytes, 300, 300, Some(id)))
            .unwrap();
        assert_eq!(mid.received, 600);
    }
    let done_a = store
        .put_chunk(&a, chunk(&hash, "same.bin", &bytes, 600, 300, Some(&id_a)))
        .unwrap();
    let done_b = store
        .put_chunk(&b, chunk(&hash, "same.bin", &bytes, 600, 300, Some(&id_b)))
        .unwrap();
    assert!(done_a.done && done_b.done, "both complete");
    assert_eq!(
        fs::read(store.path_of(&hash, "same.bin").unwrap()).unwrap(),
        bytes
    );
    assert_eq!(partial_files(&store), 0);
    assert_eq!(store.in_flight(), 0);
}

#[test]
fn the_same_file_from_many_threads_ends_up_stored_once_and_whole() {
    let dir = tempfile::tempdir().unwrap();
    let store = UploadStore::new(dir.path().join("uploads"));
    let bytes: Vec<u8> = (0..4000u32).map(|i| (i % 247) as u8).collect();
    let hash = hash_hex(&bytes);
    std::thread::scope(|threads| {
        for window in 0..MAX_UPLOADS_IN_FLIGHT {
            let (store, bytes, hash) = (&store, &bytes, &hash);
            threads.spawn(move || {
                let scope = store.scope(format!("window-{window}"));
                let mut id: Option<String> = None;
                let mut finished = false;
                for offset in (0..bytes.len()).step_by(500) {
                    let progress = store
                        .put_chunk(
                            &scope,
                            chunk(hash, "race.bin", bytes, offset, 500, id.as_deref()),
                        )
                        .unwrap();
                    // A window that comes second may be told `done` early: the file is
                    // stored already.
                    if progress.done {
                        finished = true;
                        break;
                    }
                    id = progress.upload;
                }
                assert!(finished, "every window ends with the file stored");
            });
        }
    });
    assert_eq!(
        fs::read(store.path_of(&hash, "race.bin").unwrap()).unwrap(),
        bytes
    );
    assert_eq!(fs::read_dir(store.root().join(&hash)).unwrap().count(), 1);
    assert_eq!(partial_files(&store), 0);
    assert_eq!(store.in_flight(), 0);
}

#[test]
fn an_empty_file_is_a_complete_upload() {
    let (_dir, store, scope) = store();
    let hash = put(&store, &scope, "empty.txt", b"");
    assert_eq!(
        fs::metadata(store.path_of(&hash, "empty.txt").unwrap())
            .unwrap()
            .len(),
        0
    );
}

/// `MAX_UPLOADS_IN_FLIGHT` uploads held by enough devices to stay under the quota.
fn fill_in_flight(store: &UploadStore) -> Vec<UploadScope> {
    let mut scopes = Vec::new();
    for slot in 0..MAX_UPLOADS_IN_FLIGHT {
        if slot % MAX_UPLOADS_PER_OWNER == 0 {
            scopes.push(store.scope(format!("device-{slot}")));
        }
        let bytes = vec![slot as u8; 10];
        start(store, scopes.last().unwrap(), &bytes, 5);
    }
    scopes
}

#[test]
fn only_a_few_uploads_may_be_in_flight() {
    let (_dir, store, _scope) = store();
    let scopes = fill_in_flight(&store);
    assert_eq!(store.in_flight(), MAX_UPLOADS_IN_FLIGHT);
    let latecomer = store.scope("device-late");
    let extra = vec![200u8; 10];
    let hash = hash_hex(&extra);
    let err = store
        .put_chunk(&latecomer, chunk(&hash, "p", &extra, 0, 5, None))
        .unwrap_err();
    assert!(matches!(err, UploadError::TooManyInFlight), "{err}");
    drop(scopes);
}

#[test]
fn one_device_cannot_hold_every_slot() {
    let (_dir, store, scope) = store();
    for slot in 0..MAX_UPLOADS_PER_OWNER {
        start(&store, &scope, &[slot as u8; 10], 5);
    }
    // A second connection of the same device shares the quota.
    let second_connection = store.scope("device-a");
    let hostage = vec![99u8; 10];
    let hash = hash_hex(&hostage);
    let err = store
        .put_chunk(&second_connection, chunk(&hash, "p", &hostage, 0, 5, None))
        .unwrap_err();
    assert!(matches!(err, UploadError::OwnerQuota { .. }), "{err}");
    // Another device still has room.
    let other = store.scope("device-b");
    start(&store, &other, &hostage, 5);
}

#[test]
fn a_connection_that_ends_takes_its_half_sent_files_with_it() {
    let (_dir, store, scope) = store();
    let keeper = store.scope("device-b");
    let kept = vec![8u8; 10];
    let kept_id = start(&store, &keeper, &kept, 5);
    for slot in 0..MAX_UPLOADS_PER_OWNER {
        start(&store, &scope, &[slot as u8; 10], 5);
    }
    assert_eq!(store.in_flight(), MAX_UPLOADS_PER_OWNER + 1);
    assert_eq!(partial_files(&store), MAX_UPLOADS_PER_OWNER + 1);

    drop(scope);
    assert_eq!(store.in_flight(), 1, "only the other connection's upload");
    assert_eq!(partial_files(&store), 1);
    // That one is untouched and finishes.
    let hash = hash_hex(&kept);
    let done = store
        .put_chunk(&keeper, chunk(&hash, "p", &kept, 5, 5, Some(&kept_id)))
        .unwrap();
    assert!(done.done);
}

#[test]
fn a_stale_half_sent_upload_makes_room() {
    let dir = tempfile::tempdir().unwrap();
    let store =
        UploadStore::new(dir.path().join("uploads")).with_partial_ttl(Duration::from_millis(20));
    let scopes = fill_in_flight(&store);
    std::thread::sleep(Duration::from_millis(60));
    let newcomer = store.scope("device-new");
    let extra = vec![200u8; 10];
    let hash = hash_hex(&extra);
    store
        .put_chunk(&newcomer, chunk(&hash, "p", &extra, 0, 5, None))
        .unwrap();
    assert_eq!(store.in_flight(), 1, "the idle ones were dropped");
    assert_eq!(partial_files(&store), 1);
    drop(scopes);
}

#[test]
fn an_upload_idle_past_the_limit_cannot_be_continued() {
    let dir = tempfile::tempdir().unwrap();
    let store =
        UploadStore::new(dir.path().join("uploads")).with_partial_ttl(Duration::from_millis(20));
    let scope = store.scope("device-a");
    let bytes = vec![5u8; 10];
    let hash = hash_hex(&bytes);
    let id = start(&store, &scope, &bytes, 5);
    std::thread::sleep(Duration::from_millis(60));
    assert!(matches!(
        store.put_chunk(&scope, chunk(&hash, "p", &bytes, 5, 5, Some(&id))),
        Err(UploadError::UnknownUpload)
    ));
    assert_eq!(store.in_flight(), 0);
    assert_eq!(partial_files(&store), 0);
}

#[test]
fn a_piece_that_arrived_keeps_an_upload_from_going_stale() {
    let dir = tempfile::tempdir().unwrap();
    let store =
        UploadStore::new(dir.path().join("uploads")).with_partial_ttl(Duration::from_millis(200));
    let scope = store.scope("device-a");
    let bytes = vec![6u8; 400];
    let hash = hash_hex(&bytes);
    let mut id = None;
    // Longer in total than the idle limit, but never idle for that long.
    for offset in (0..400).step_by(100) {
        std::thread::sleep(Duration::from_millis(60));
        id = store
            .put_chunk(
                &scope,
                chunk(&hash, "slow", &bytes, offset, 100, id.as_deref()),
            )
            .unwrap()
            .upload;
    }
    assert!(store.path_of(&hash, "slow").is_some());
}

#[test]
fn eviction_takes_the_oldest_file_first_by_count() {
    let (_dir, store, scope) = store();
    let store = store.with_caps(u64::MAX, 2);
    let old = put(&store, &scope, "old.txt", b"old");
    age(&store.path_of(&old, "old.txt").unwrap(), 300);
    let mid = put(&store, &scope, "mid.txt", b"mid");
    age(&store.path_of(&mid, "mid.txt").unwrap(), 200);
    // The third upload pushes the count over the cap: the oldest goes at once.
    let new = put(&store, &scope, "new.txt", b"new");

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
    let (_dir, store, scope) = store();
    let store = store.with_caps(10, usize::MAX);
    let a = put(&store, &scope, "a", b"aaaa");
    age(&store.path_of(&a, "a").unwrap(), 300);
    let b = put(&store, &scope, "b", b"bbbb");
    age(&store.path_of(&b, "b").unwrap(), 200);
    // Attaching `a` again makes it the freshest: `b` is the oldest now.
    touch(&store.path_of(&a, "a").unwrap());
    let c = put(&store, &scope, "c", b"cccc");

    assert!(store.path_of(&b, "b").is_none(), "least recently used");
    assert!(store.path_of(&a, "a").is_some());
    assert!(store.path_of(&c, "c").is_some());

    let report = store.evict().unwrap();
    assert_eq!(report.kept_files, 2);
    assert_eq!(report.kept_bytes, 8);
}

#[test]
fn the_bytes_of_uploads_in_flight_count_toward_the_cap() {
    let (_dir, store, scope) = store();
    let store = store.with_caps(100, usize::MAX);
    let finished = put(&store, &scope, "kept.bin", &[1u8; 60]);
    // Alone the finished file fits.
    assert_eq!(store.evict().unwrap().removed_files, 0);

    // A half-sent file holds 50 more bytes of disk: together they are over the cap.
    let other = store.scope("device-b");
    let bytes = vec![2u8; 80];
    let hash = hash_hex(&bytes);
    store
        .put_chunk(&other, chunk(&hash, "half", &bytes, 0, 50, None))
        .unwrap();
    let report = store.evict().unwrap();
    assert_eq!(report.kept_partial_bytes, 50);
    assert_eq!(report.removed_files, 1, "{report:?}");
    assert!(store.path_of(&finished, "kept.bin").is_none());
    assert_eq!(store.in_flight(), 1, "the upload itself is not evicted");
}

#[test]
fn a_partial_nobody_owns_is_swept_whatever_its_file_time_says() {
    let (_dir, store, scope) = store();
    let live = vec![9u8; 10];
    start(&store, &scope, &live, 5);
    let partials = store.partial_dir();
    // Left by a daemon that stopped mid-upload, its modification time set to the future so
    // that no age-based rule would ever call it stale.
    let orphan = partials.join("deadbeefdeadbeefdeadbeefdeadbeef.part");
    fs::write(&orphan, b"leftover").unwrap();
    let file = fs::OpenOptions::new().write(true).open(&orphan).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(365 * 24 * 3600))
        .unwrap();
    drop(file);
    assert_eq!(partial_files(&store), 2);

    store.evict().unwrap();
    assert!(!orphan.exists(), "the orphan is gone");
    assert_eq!(partial_files(&store), 1, "the live upload keeps its file");
    assert_eq!(store.in_flight(), 1);
}

#[test]
fn explicit_eviction_reports_what_it_removed() {
    let (_dir, store, scope) = store();
    put(&store, &scope, "a", b"aaaa");
    put(&store, &scope, "b", b"bbbb");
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
fn a_hostile_name_cannot_leave_the_hash_directory() {
    let (_dir, store, scope) = store();
    let hash = put(&store, &scope, "../../outside.txt", b"data");
    let path = store.path_of(&hash, "../../outside.txt").unwrap();
    assert_eq!(path, store.root().join(&hash).join("outside.txt"));
    assert!(!store.root().parent().unwrap().join("outside.txt").exists());
}

#[test]
fn hostile_names_are_stored_under_names_a_shell_takes_literally() {
    let (_dir, store, scope) = store();
    for (n, name) in [
        "x; rm -rf ~",
        "$(touch pwned).txt",
        "invoice\u{202E}fdp.exe",
        "-rf",
        "con.txt",
        "line\nbreak.txt",
        "отчёт.pdf",
    ]
    .iter()
    .enumerate()
    {
        let bytes = format!("content {n}");
        let hash = put(&store, &scope, name, bytes.as_bytes());
        let path = store.path_of(&hash, name).expect("stored");
        let stored = path.file_name().unwrap().to_str().unwrap().to_owned();
        assert!(
            stored
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
            "{name:?} -> {stored:?}"
        );
        assert!(!stored.starts_with(['-', '.']) && stored.len() <= UPLOAD_NAME_MAX_BYTES);
        assert_eq!(path.parent().unwrap(), store.root().join(&hash));
    }
}

#[tokio::test]
async fn disk_work_for_uploads_runs_a_few_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = UploadStore::new(dir.path().join("uploads"));
    let running = std::sync::Arc::new(AtomicUsize::new(0));
    let most = std::sync::Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for _ in 0..BLOCKING_WORKERS * 3 {
        let (store, running, most) = (store.clone(), running.clone(), most.clone());
        tasks.push(tokio::spawn(async move {
            store
                .blocking(move || {
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(15));
                    running.fetch_sub(1, Ordering::SeqCst);
                })
                .await
                .unwrap();
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let most = most.load(Ordering::SeqCst);
    assert!((1..=BLOCKING_WORKERS).contains(&most), "{most} ran at once");
}

#[test]
fn a_message_of_uploads_fits_the_store_with_the_uploads_in_flight() {
    // What the composer promises (`MAX_UPLOAD_MESSAGE_BYTES`) leaves room for every slot.
    assert!(
        MAX_UPLOAD_MESSAGE_BYTES + MAX_UPLOADS_IN_FLIGHT as u64 * MAX_UPLOAD_BYTES
            <= MAX_UPLOAD_STORE_BYTES
    );
}

#[test]
fn partial_chunk_dedups_across_different_filename_with_same_hash() {
    let (_dir, store, scope) = store();
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let hash = put(&store, &scope, "a.bin", &bytes);

    let dedup = store
        .put_chunk(&scope, chunk(&hash, "b.bin", &bytes, 0, 200, None))
        .unwrap();
    assert_eq!(dedup.received, bytes.len() as u64);
    assert!(dedup.done);
    assert!(dedup.upload.is_none());
    let path_b = store.path_of(&hash, "b.bin").expect("b.bin materialized");
    assert_eq!(std::fs::read(&path_b).unwrap(), bytes);

    let wrong = store.put_chunk(
        &scope,
        Chunk {
            sha256: &hash,
            name: "c.bin",
            size: bytes.len() as u64 + 10,
            offset: 0,
            upload: None,
            data: &bytes[..10],
        },
    );
    assert!(matches!(wrong, Err(UploadError::SizeMismatch)));
}
