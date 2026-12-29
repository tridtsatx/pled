//! Tests for file borrow ownership (`&`/`&mut`, symbol scopes via `pled-harness-outline`,
//! glob conflicts, `bash` write-target guard, delta reads, `release_agent`, `clear`,
//! and `take_metrics`).

use std::path::{Path, PathBuf};

use pled_harness_tools::host::BorrowMode;
use pled_harness_types::AgentId;

use super::{FileLedger, LedgerMetricsDelta};

const MESSAGE_PATH: &str = "f.txt";

fn main_id() -> AgentId {
    AgentId::main()
}

fn sub_id() -> AgentId {
    AgentId::new("agt_reviewer")
}

fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

fn replace_line(text: &str, line: usize, with: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(i, l)| {
            if i + 1 == line {
                format!("{with}\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect()
}

async fn setup(n: usize) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(MESSAGE_PATH);
    tokio::fs::write(&path, numbered(n)).await.unwrap();
    (dir, path)
}

async fn read_all(ledger: &FileLedger, agent: &AgentId, path: &Path) -> String {
    let text = tokio::fs::read_to_string(path).await.unwrap();
    let n = text.lines().count();
    ledger.record_read(agent, path, &text, 0..n).await;
    text
}

#[tokio::test]
async fn shared_and_exclusive_borrow_compatibility_and_metrics_drain() {
    let (_dir, path) = setup(10).await;
    let ledger = FileLedger::new();
    let other = AgentId::new("agt_other");

    ledger
        .acquire_borrow(
            &main_id(),
            "main",
            &path,
            MESSAGE_PATH,
            BorrowMode::Shared,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    // `&` + `&` passes concurrently and bumps `disjoint_passes`.
    ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &path,
            MESSAGE_PATH,
            BorrowMode::Shared,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    // `&` + `&mut` from a third agent conflicts and names a holder.
    let err = ledger
        .acquire_borrow(
            &other,
            "writer",
            &path,
            MESSAGE_PATH,
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(err.contains("borrow conflict"), "{err}");
    assert!(err.contains("Retry after"), "{err}");
    assert!(err.contains("main") || err.contains("reviewer"), "{err}");

    let metrics = ledger.take_metrics();
    assert_eq!(metrics.disjoint_passes, 1);
    assert_eq!(metrics.conflict_retries, 1);
    assert_eq!(metrics.delta_tokens_saved, 0);
    assert_eq!(ledger.take_metrics(), LedgerMetricsDelta::default());

    // RAII guard releases automatically on drop.
    ledger.clear();
    let guard = ledger
        .borrow_guard(
            &main_id(),
            "main",
            &path,
            MESSAGE_PATH,
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(ledger.borrow_count(), 1);
    assert!(
        ledger
            .acquire_borrow(
                &sub_id(),
                "reviewer",
                &path,
                MESSAGE_PATH,
                BorrowMode::Exclusive,
                None,
                None,
                None,
                None,
            )
            .await
            .is_err()
    );
    drop(guard);
    assert_eq!(ledger.borrow_count(), 0);
    ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &path,
            MESSAGE_PATH,
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn symbol_level_disjoint_mut_borrows_use_outline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    let src = "\
pub fn alpha() -> i32 {
    let x = 1;
    x + 1
}

pub fn beta() -> i32 {
    let y = 2;
    y + 2
}
";
    tokio::fs::write(&path, src).await.unwrap();
    let ledger = FileLedger::new();

    ledger
        .acquire_borrow(
            &main_id(),
            "main",
            &path,
            "lib.rs",
            BorrowMode::Exclusive,
            None,
            Some("alpha"),
            Some(src),
            None,
        )
        .await
        .unwrap();
    // Disjoint symbol `&mut` passes concurrently.
    ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &path,
            "lib.rs",
            BorrowMode::Exclusive,
            None,
            Some("beta"),
            Some(src),
            None,
        )
        .await
        .unwrap();
    // Same symbol conflicts and names holder and symbol.
    let third = AgentId::new("agt_third");
    let err = ledger
        .acquire_borrow(
            &third,
            "third",
            &path,
            "lib.rs",
            BorrowMode::Exclusive,
            None,
            Some("alpha"),
            Some(src),
            None,
        )
        .await
        .unwrap_err();
    assert!(err.contains("agent main"), "{err}");
    assert!(err.contains("alpha"), "{err}");

    // Line-range edit strictly inside `beta` conflicts with reviewer, not main.
    let beta_edit = src.replace("let y = 2;", "let y = 20;");
    let err = ledger
        .acquire_borrow(
            &third,
            "third",
            &path,
            "lib.rs",
            BorrowMode::Exclusive,
            None,
            None,
            Some(src),
            Some(&beta_edit),
        )
        .await
        .unwrap_err();
    assert!(err.contains("agent reviewer"), "{err}");
    assert!(err.contains("beta"), "{err}");

    let metrics = ledger.take_metrics();
    assert_eq!(metrics.disjoint_passes, 1);
    assert_eq!(metrics.conflict_retries, 2);
}

#[tokio::test]
async fn glob_borrow_conflicts_with_matching_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let src_file = dir.path().join("src").join("lib.rs");
    let doc_file = dir.path().join("docs").join("readme.md");
    tokio::fs::create_dir_all(src_file.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::create_dir_all(doc_file.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::write(&src_file, "fn f() {}\n").await.unwrap();
    tokio::fs::write(&doc_file, "# readme\n").await.unwrap();
    let ledger = FileLedger::new();

    ledger
        .acquire_borrow(
            &main_id(),
            "main",
            &src_file,
            "src/*.rs",
            BorrowMode::Exclusive,
            Some("src/*.rs"),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    let err = ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &src_file,
            "src/lib.rs",
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(err.contains("glob `src/*.rs`"), "{err}");
    assert!(err.contains("agent main"), "{err}");

    ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &doc_file,
            "docs/readme.md",
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn bash_write_target_paths_guard_blocks_conflicting_mut_borrow() {
    let (dir, path) = setup(10).await;
    let ledger = FileLedger::new();
    ledger
        .acquire_borrow(
            &main_id(),
            "main",
            &path,
            MESSAGE_PATH,
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();

    // Conflicting write commands are rejected with holder guidance.
    for cmd in ["sed -i 's/line 1/ONE/' f.txt", "echo hi > f.txt"] {
        let err = ledger
            .check_bash_command(&sub_id(), cmd, dir.path())
            .await
            .unwrap_err();
        assert!(err.contains("agent main"), "{cmd}: {err}");
        assert!(err.contains("f.txt"), "{cmd}: {err}");
    }
    // Read-only or disjoint target commands pass cleanly.
    ledger
        .check_bash_command(&sub_id(), "cat f.txt", dir.path())
        .await
        .unwrap();
    ledger
        .check_bash_command(&sub_id(), "echo hi > other.txt", dir.path())
        .await
        .unwrap();
    // Holder may run commands targeting its own borrowed file.
    ledger
        .check_bash_command(&main_id(), "echo hi > f.txt", dir.path())
        .await
        .unwrap();
    assert_eq!(ledger.take_metrics().conflict_retries, 2);
}

#[tokio::test]
async fn delta_read_reports_token_savings_for_small_edit_only() {
    let (_dir, path) = setup(60).await;
    let ledger = FileLedger::new();
    let original = read_all(&ledger, &main_id(), &path).await;

    // Unchanged file yields no delta.
    assert!(
        ledger
            .delta_read(&main_id(), &path, &original, true)
            .await
            .is_none()
    );

    // Small 1-line edit produces a compact delta with token savings.
    let edited = replace_line(&original, 25, "line 25 edited");
    let delta = ledger
        .delta_read(&main_id(), &path, &edited, true)
        .await
        .expect("small edit should return delta");
    assert_eq!(delta.changed_lines, 1);
    assert!(delta.saved_tokens > 0, "{delta:?}");
    assert!(delta.ranges.iter().any(|r| r.contains(&24)), "{delta:?}");
    assert_eq!(ledger.take_metrics().delta_tokens_saved, delta.saved_tokens);

    // Large rewrite (> 50% of file) falls back to full read.
    let rewritten: String = (1..=60)
        .map(|i| format!("completely new line {i}\n"))
        .collect();
    assert!(
        ledger
            .delta_read(&main_id(), &path, &rewritten, true)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn release_agent_and_clear_free_borrows_and_state() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    tokio::fs::write(&a, "a\n").await.unwrap();
    tokio::fs::write(&b, "b\n").await.unwrap();
    let ledger = FileLedger::new();
    read_all(&ledger, &main_id(), &a).await;
    ledger
        .acquire_borrow(
            &main_id(),
            "main",
            &a,
            "a.txt",
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    ledger
        .acquire_borrow(
            &sub_id(),
            "reviewer",
            &b,
            "b.txt",
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();

    ledger.release_agent(&sub_id());
    assert_eq!(ledger.borrow_count(), 1);
    // Another agent can now borrow `b.txt`, while `a.txt` stays held by `main`.
    let third = AgentId::new("agt_third");
    ledger
        .acquire_borrow(
            &third,
            "third",
            &b,
            "b.txt",
            BorrowMode::Exclusive,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    assert!(
        ledger
            .acquire_borrow(
                &third,
                "third",
                &a,
                "a.txt",
                BorrowMode::Exclusive,
                None,
                None,
                None,
                None,
            )
            .await
            .is_err()
    );

    ledger.clear();
    assert_eq!(ledger.borrow_count(), 0);
    assert_eq!(ledger.tracked_count(), 0);
    assert_eq!(ledger.take_metrics(), LedgerMetricsDelta::default());
}
