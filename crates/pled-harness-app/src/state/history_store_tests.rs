use std::path::Path;

use super::*;

fn texts(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn append_then_load_round_trips_oldest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/history.jsonl");
    let cwd = Path::new("/proj");
    append(&path, cwd, 1, &texts(&["first", "!ls -la"])).unwrap();
    append(&path, cwd, 2, &texts(&["second\nline"])).unwrap();
    assert_eq!(
        load(&path, cwd, 100),
        texts(&["first", "!ls -la", "second\nline"])
    );
}

#[cfg(unix)]
#[test]
fn history_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    append(&path, Path::new("/p"), 1, &texts(&["x"])).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn missing_file_is_empty_history() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load(&dir.path().join("nope.jsonl"), Path::new("/p"), 10).is_empty());
}

#[test]
fn secrets_and_oversized_entries_are_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let big = "x".repeat(ENTRY_MAX_BYTES + 1);
    append(
        &path,
        Path::new("/p"),
        1,
        &texts(&[
            "export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123",
            &big,
            "  ",
            "keep",
        ]),
    )
    .unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    assert_eq!(raw.lines().count(), 1);
    assert!(raw.contains("keep"));
}

#[test]
fn project_entries_come_last_and_global_fills_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    append(&path, Path::new("/a"), 1, &texts(&["a1", "shared"])).unwrap();
    append(&path, Path::new("/b"), 2, &texts(&["b1", "shared"])).unwrap();
    append(&path, Path::new("/a"), 3, &texts(&["a2"])).unwrap();
    // In /b: other projects' entries first (older for ↑), then /b's own.
    // `shared` is deduplicated, kept in the project half.
    assert_eq!(
        load(&path, Path::new("/b"), 10),
        texts(&["a1", "a2", "b1", "shared"])
    );
    // The cap trims the global fallback before the project's own entries.
    assert_eq!(
        load(&path, Path::new("/b"), 3),
        texts(&["a2", "b1", "shared"])
    );
}

#[test]
fn duplicates_keep_their_newest_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    append(&path, Path::new("/p"), 1, &texts(&["x", "y", "x"])).unwrap();
    assert_eq!(load(&path, Path::new("/p"), 10), texts(&["y", "x"]));
}

#[test]
fn malformed_lines_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    std::fs::write(
        &path,
        "not json\n{\"ts\":1,\"cwd\":\"/p\",\"text\":\"ok\"}\n",
    )
    .unwrap();
    assert_eq!(load(&path, Path::new("/p"), 10), texts(&["ok"]));
}

#[test]
fn load_compacts_a_file_past_its_entry_cap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let all: Vec<String> = (0..FILE_MAX_ENTRIES + 50)
        .map(|i| format!("p{i}"))
        .collect();
    append(&path, Path::new("/p"), 1, &all).unwrap();
    let loaded = load(&path, Path::new("/p"), 10);
    assert_eq!(loaded.last().map(String::as_str), Some("p2049"));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert_eq!(raw.lines().count(), FILE_MAX_ENTRIES);
    // The newest survive the compaction, oldest first.
    assert!(raw.lines().next().unwrap().contains("\"p50\""));
}

#[test]
fn load_reads_only_the_tail_of_a_huge_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let line = "y".repeat(4000);
    let batch: Vec<String> = (0..700).map(|i| format!("{i}{line}")).collect();
    append(&path, Path::new("/p"), 1, &batch).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() > 2 * FILE_MAX_BYTES as u64);
    let loaded = load(&path, Path::new("/p"), 1000);
    assert!(loaded.last().unwrap().starts_with("699"));
    assert!(std::fs::metadata(&path).unwrap().len() <= FILE_MAX_BYTES as u64);
}

#[test]
fn secret_detector_flags_credentials() {
    for text in [
        "use sk-ant-api03-abcdefghijklmnopqrstuvwxyz to call",
        "git clone https://ghp_abcdefghijklmnopqrstuvwxyz0123@github.com/x/y",
        "AWS key AKIAIOSFODNN7EXAMPLE",
        "export OPENAI_API_KEY=abcdef123456",
        "export GITHUB_TOKEN='abcdef'",
        "{\"api_key\": \"zzzzzzzzzz\"}",
        "password: hunter22",
        "mytool --token abc123def",
        "mytool --password=supersecret",
        "curl -H 'Authorization: Bearer abcdefgh12345678' x",
        "psql postgres://admin:s3cr3t@db.local/app",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abc",
        "the key is Zm9vYmFyQmF6UXV4MTIzNDU2Nzg5MEFCQ0RFRkdI",
        "xoxb-1234567890-abcdefghij",
    ] {
        assert!(looks_secret(text), "{text}");
    }
}

#[test]
fn secret_detector_keeps_ordinary_lines() {
    for text in [
        "fix the failing test in crates/pled-harness-app/src/state/input.rs",
        "cargo test -p pled-harness-app history",
        "git show 3f2a9c1d8e7b6a5f4e3d2c1b0a9f8e7d6c5b4a39",
        "du -sh target/debug/incremental/pled_harness_app-1a2b3c4d5e6f7a8b9c0d",
        "uuid 123e4567-e89b-12d3-a456-426614174000",
        "the token is wrong here",
        "why does the password prompt hang?",
        "ssh git@github.com:owner/repo.git",
        "open https://example.com/docs?page=2",
        "basic usage please",
        "rename the secret: no",
        "/model gpt-5",
    ] {
        assert!(!looks_secret(text), "{text}");
    }
}

#[test]
fn load_entries_returns_newest_first_project_first_and_deduped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    append(&path, Path::new("/a"), 1, &texts(&["a1", "shared"])).unwrap();
    append(&path, Path::new("/b"), 2, &texts(&["b1", "shared"])).unwrap();
    append(&path, Path::new("/b"), 3, &texts(&["b2", "b1"])).unwrap();
    append(&path, Path::new("/a"), 4, &texts(&["a2"])).unwrap();

    let got = load_entries(&path, Path::new("/b"), 10);
    assert_eq!(
        got.iter()
            .map(|e| (e.cwd.as_str(), e.text.as_str(), e.ts))
            .collect::<Vec<_>>(),
        vec![
            ("/b", "b1", 3),
            ("/b", "b2", 3),
            ("/b", "shared", 2),
            ("/a", "a2", 4),
            ("/a", "a1", 1),
        ]
    );

    let capped = load_entries(&path, Path::new("/b"), 4);
    assert_eq!(
        capped.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
        vec!["b1", "b2", "shared", "a2"]
    );
    assert!(load_entries(&path, Path::new("/b"), 0).is_empty());
    assert!(load_entries(&dir.path().join("missing.jsonl"), Path::new("/b"), 10).is_empty());
}
