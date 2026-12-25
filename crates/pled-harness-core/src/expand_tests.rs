use std::fs;
use tempfile::tempdir;

use super::*;

#[test]
fn test_expand_resolves_real_file() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("hello.txt");
    fs::write(&file_path, "Hello, world!").unwrap();

    let text = "Please read @hello.txt for me";
    let expanded = expand_user_message(text, dir.path(), 16_000);

    assert!(expanded.starts_with("Please read @hello.txt for me"));
    assert!(expanded.contains("<attachment path=\"hello.txt\">"));
    assert!(expanded.contains("Hello, world!"));
    assert!(expanded.contains("</attachment>"));
}

#[test]
fn test_expand_bounds_oversized_file() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("big.txt");
    let large_content = "A".repeat(10_000);
    fs::write(&file_path, &large_content).unwrap();

    let cap = 500;
    let text = "Check @big.txt";
    let expanded = expand_user_message(text, dir.path(), cap);

    assert!(expanded.contains("<attachment path=\"big.txt\">"));
    assert!(expanded.contains("characters truncated"));
    assert!(expanded.len() < 2_000);
}

#[test]
fn test_expand_non_existent_reference_left_plain() {
    let dir = tempdir().unwrap();
    let text = "Check @does_not_exist.txt please";
    let expanded = expand_user_message(text, dir.path(), 16_000);

    assert_eq!(expanded, text);
    assert!(!expanded.contains("<attachment"));
}

#[test]
fn test_expand_escaping_email_left_plain() {
    let dir = tempdir().unwrap();
    let text = "Contact dev@example.com for info";
    let expanded = expand_user_message(text, dir.path(), 16_000);

    assert_eq!(expanded, text);
}

#[test]
fn test_expand_path_traversal_outside_cwd_left_plain() {
    let dir = tempdir().unwrap();
    let sub = dir.path().join("subdir");
    fs::create_dir_all(&sub).unwrap();
    let outside = dir.path().join("secret.txt");
    fs::write(&outside, "secret").unwrap();

    // Try to access outside file via ../
    let text = "Look at @../secret.txt";
    let expanded = expand_user_message(text, &sub, 16_000);

    assert_eq!(expanded, text);
    assert!(!expanded.contains("<attachment"));
}

#[test]
fn test_read_bounded_matches_whole_file_truncation() {
    let dir = tempdir().unwrap();
    // Multi-byte chars and stray invalid bytes, a few MiB, so cuts land mid-char.
    let mut bytes = Vec::new();
    let mut i = 0u32;
    while bytes.len() < 3 * 1024 * 1024 {
        bytes.extend_from_slice(
            format!("line {i} \u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{1f600} x\n").as_bytes(),
        );
        if i.is_multiple_of(997) {
            bytes.extend_from_slice(&[0xFF, 0xE2, 0x82]);
        }
        i += 1;
    }
    let path = dir.path().join("big.log");
    fs::write(&path, &bytes).unwrap();
    let whole = String::from_utf8_lossy(&bytes);
    for cap in [0, 1, 10, 63, 64, 1000, 16_000, 70_001] {
        let expected = pled_harness_types::truncate_head_tail(&whole, cap);
        assert_eq!(
            read_bounded(&path, cap).unwrap().unwrap(),
            expected,
            "cap {cap}"
        );
    }
}

#[test]
fn test_read_bounded_small_file_unchanged() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("s.txt");
    fs::write(&path, "tiny \u{43f}").unwrap();
    assert_eq!(read_bounded(&path, 100).unwrap().unwrap(), "tiny \u{43f}");
}

#[test]
fn test_read_bounded_large_binary_is_none() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("b.bin");
    let mut bytes = vec![b'a'; 1024 * 1024];
    bytes[100] = 0;
    fs::write(&path, &bytes).unwrap();
    assert!(read_bounded(&path, 500).unwrap().is_none());
}

#[test]
fn test_expand_escapes_path_attribute() {
    assert_eq!(escape_attr("a&b\"<c>"), "a&amp;b&quot;&lt;c&gt;");
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a&b.txt"), "hi").unwrap();
    let expanded = expand_user_message("see @a&b.txt", dir.path(), 100);
    assert!(
        expanded.contains("<attachment path=\"a&amp;b.txt\">"),
        "{expanded}"
    );
}

#[test]
fn test_expand_binary_file_left_plain() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("binary.dat");
    fs::write(&file_path, [0u8, 1u8, 2u8, 0u8, 4u8]).unwrap();

    let text = "Check @binary.dat";
    let expanded = expand_user_message(text, dir.path(), 16_000);

    assert_eq!(expanded, text);
    assert!(!expanded.contains("<attachment"));
}

#[test]
fn test_expand_skips_protected_secret_files_and_symlinks() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".env"), "API_KEY=supersecret").unwrap();
    fs::write(dir.path().join("host.key"), "privatekey").unwrap();
    fs::write(dir.path().join("remote-device.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join(".env"), dir.path().join("alias.txt")).unwrap();

    let text = "see @.env @host.key @remote-device.json @alias.txt";
    let expanded = expand_user_message(text, dir.path(), 16_000);
    assert_eq!(expanded, text);
    assert!(!expanded.contains("<attachment"));
    assert!(!expanded.contains("supersecret"));
    assert!(!expanded.contains("privatekey"));
}
