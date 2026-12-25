use std::io;

use pled_harness_telemetry_wire::{Report, SCHEMA};

use super::Store;
use crate::product::Product;

const ID1: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const ID2: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn sample() -> Report {
    Report {
        schema: SCHEMA,
        period_start: 1,
        period_end: 2,
        ..Report::default()
    }
}

#[tokio::test]
async fn global_file_and_byte_caps_return_storage_full() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::with_caps(dir.path().to_path_buf(), 1, 1024 * 1024);
    store
        .append(ID1, 100, Product::Harness, &sample())
        .await
        .unwrap();
    let err = store
        .append(ID2, 100, Product::Harness, &sample())
        .await
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);

    // Deleting frees capacity for another id.
    store.delete(ID1).await.unwrap();
    store
        .append(ID2, 100, Product::Harness, &sample())
        .await
        .unwrap();

    // Global byte cap rejects inserts past the configured limit.
    let small_dir = tempfile::tempdir().unwrap();
    let small = Store::with_caps(small_dir.path().to_path_buf(), 10, 16);
    let err = small
        .append(ID1, 100, Product::Harness, &sample())
        .await
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
}
