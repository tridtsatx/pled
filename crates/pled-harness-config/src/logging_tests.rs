use std::fs;

use log::Log;
use tempfile::tempdir;

use super::{FileLogger, rotated_path};
#[cfg(unix)]
use super::{Rotation, Sink};

fn log_line(logger: &FileLogger, message: &str) {
    logger.log(
        &log::Record::builder()
            .args(format_args!("{message}"))
            .level(log::Level::Info)
            .target("pled_harness_test")
            .build(),
    );
}

fn len(path: &std::path::Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

#[test]
fn rotates_to_dot_one_when_the_cap_is_crossed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("logs").join("client.log");
    let logger = FileLogger::rotating(&path, log::LevelFilter::Info, 200).unwrap();

    for i in 0..20 {
        log_line(&logger, &format!("record number {i}"));
    }
    logger.flush();

    let rotated = rotated_path(&path);
    assert!(rotated.exists());
    assert!(len(&path) < 200, "current log stays under the cap");
    assert!(len(&rotated) >= 200 && len(&rotated) < 300);
    assert!(!dir.path().join("logs").join("client.log.2").exists());
    let both = fs::read_to_string(&path).unwrap() + &fs::read_to_string(&rotated).unwrap();
    assert!(both.contains("record number 19"));
}

#[test]
fn an_oversized_file_is_rotated_at_open() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("daemon.log");
    fs::write(&path, vec![b'x'; 500]).unwrap();
    fs::write(rotated_path(&path), b"older").unwrap();

    let logger = FileLogger::rotating(&path, log::LevelFilter::Info, 100).unwrap();
    log_line(&logger, "fresh");

    assert_eq!(len(&rotated_path(&path)), 500, "previous .1 is replaced");
    assert!(fs::read_to_string(&path).unwrap().contains("fresh"));
    assert!(len(&path) < 100);
}

#[test]
fn a_file_under_the_cap_is_appended_to() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("client.log");
    fs::write(&path, b"kept\n").unwrap();

    let logger = FileLogger::rotating(&path, log::LevelFilter::Info, 1_000).unwrap();
    log_line(&logger, "appended");

    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("kept\n") && text.contains("appended"));
    assert!(!rotated_path(&path).exists());
}

#[cfg(unix)]
#[test]
fn a_second_writer_reopens_after_another_rotated() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("client.log");
    let first = FileLogger::rotating(&path, log::LevelFilter::Info, 120).unwrap();
    let second = FileLogger::rotating(&path, log::LevelFilter::Info, 120).unwrap();

    // `first` crosses the cap and rotates; `second` still holds the renamed file.
    for i in 0..4 {
        log_line(&first, &format!("first {i}"));
    }
    assert!(rotated_path(&path).exists());
    let rotated_before = fs::read_to_string(rotated_path(&path)).unwrap();

    // `second` crosses its own cap: it must reopen the path, not rotate again
    // (which would replace `first`'s rotated file with the live one).
    for i in 0..4 {
        log_line(&second, &format!("second {i}"));
    }
    let rotated_after = fs::read_to_string(rotated_path(&path)).unwrap();
    assert!(rotated_after.starts_with(&rotated_before));
    // After the reopen `second` writes to the live file, next to `first`.
    let live = fs::read_to_string(&path).unwrap();
    assert!(live.contains("first 3") && live.contains("second 3"));
}

/// Two processes start on one oversized log: the winner rotates it and opens a
/// fresh file; the loser opened the old file before that rename. The loser
/// must neither fail nor rotate the winner's fresh file over `.1`.
#[cfg(unix)]
#[test]
fn losing_the_startup_rotation_race_reopens_without_rotating_again() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("client.log");
    fs::write(&path, vec![b'x'; 500]).unwrap();
    let stale = fs::OpenOptions::new().append(true).open(&path).unwrap();

    let winner = FileLogger::rotating(&path, log::LevelFilter::Info, 200).unwrap();
    log_line(&winner, "winner");
    assert_eq!(len(&rotated_path(&path)), 500);

    // The loser's state right after its own open: the stale handle and its length.
    let mut loser = Sink {
        file: stale,
        written: 500,
        rotation: Some(Rotation {
            path: path.clone(),
            max_bytes: 200,
        }),
    };
    loser.rotate_if_full();

    assert_eq!(len(&rotated_path(&path)), 500, "winner's .1 survives");
    let loser = FileLogger {
        sink: std::sync::Mutex::new(loser),
        level: log::LevelFilter::Info,
    };
    log_line(&loser, "loser");
    let live = fs::read_to_string(&path).unwrap();
    assert!(live.contains("winner") && live.contains("loser"));
}

#[test]
fn a_failed_rotation_at_open_keeps_logging() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("client.log");
    fs::write(&path, vec![b'x'; 500]).unwrap();
    // A non-empty directory at `.1` makes the rename fail.
    fs::create_dir(rotated_path(&path)).unwrap();
    fs::write(rotated_path(&path).join("keep"), b"k").unwrap();

    let logger = FileLogger::rotating(&path, log::LevelFilter::Info, 100).unwrap();
    log_line(&logger, "still logging");
    assert!(fs::read_to_string(&path).unwrap().contains("still logging"));
}
