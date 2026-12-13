use std::path::Path;
use std::process::Command;
use std::time::Duration;

use pled_harness_types::Event;

use super::*;
use crate::rpc::harness::Harness;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git binary required for this test");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

async fn wait_dirty(session: &Session, want: Option<bool>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while session.git_mark.flight.lock().unwrap().running || session.meta().git_dirty != want {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("git_dirty never became {want:?}"));
}

#[test]
fn probes_coalesce_into_one_follow_up() {
    let mark = GitMark::default();
    assert!(mark.begin());
    assert!(!mark.begin(), "a probe is running");
    assert!(!mark.begin());
    assert!(mark.finish(), "asked again while running: one more probe");
    assert!(!mark.finish(), "then idle");
    assert!(mark.begin(), "idle again: a new request starts a probe");
}

#[test]
fn only_writing_and_running_tools_make_the_mark_stale() {
    let mark = GitMark::default();
    for kind in [ToolKind::ReadOnly, ToolKind::Network, ToolKind::Control] {
        mark.note_tool(kind);
        assert!(!mark.stale.load(Ordering::Relaxed), "{kind:?}");
    }
    for kind in [ToolKind::Edit, ToolKind::Exec] {
        mark.note_tool(kind);
        assert!(mark.stale.swap(false, Ordering::Relaxed), "{kind:?}");
    }
}

#[tokio::test]
async fn the_mark_follows_the_worktree_after_attach_and_writing_turns() {
    let h = Harness::new().await;
    let session = &h.session;
    let cwd = session.meta().cwd;
    assert_eq!(session.meta().git_dirty, None);

    git(&cwd, &["init", "-b", "main", "."]);
    git(&cwd, &["config", "user.email", "t@t"]);
    git(&cwd, &["config", "user.name", "T"]);
    std::fs::write(cwd.join("a.txt"), "a\n").unwrap();
    git(&cwd, &["add", "a.txt"]);
    git(&cwd, &["commit", "-m", "root"]);

    // Attach probes; the branch read at open is refreshed too.
    h.core.attach_lease(&session.id).await.unwrap();
    wait_dirty(session, Some(false)).await;
    assert_eq!(session.meta().git_branch.as_deref(), Some("main"));

    // A turn that only read leaves the mark alone.
    std::fs::write(cwd.join("a.txt"), "b\n").unwrap();
    session.git_mark.note_tool(ToolKind::ReadOnly);
    refresh_after_turn(session);
    assert!(!session.git_mark.flight.lock().unwrap().running);
    assert_eq!(session.meta().git_dirty, Some(false));

    // A writing turn probes and publishes.
    session.git_mark.note_tool(ToolKind::Edit);
    refresh_after_turn(session);
    wait_dirty(session, Some(true)).await;
    let published = || {
        h.events()
            .iter()
            .filter(|e| matches!(e, Event::SessionUpdated(m) if m.git_dirty == Some(true)))
            .count()
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        while published() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the dirty mark is published");
    assert_eq!(published(), 1);
    // Live state only: the stored row has no flag.
    let stored = session.store.get_session(&session.id).await.unwrap();
    assert_eq!(stored.unwrap().git_dirty, None);
}

#[tokio::test]
async fn a_branch_persist_touches_only_the_branch_of_an_existing_row() {
    let h = Harness::new().await;
    let session = &h.session;
    let store = &session.store;

    // Another writer changed the row after this session's meta was read.
    let mut other = store.get_session(&session.id).await.unwrap().unwrap();
    other.name = Some("renamed elsewhere".into());
    store.upsert_session(&other).await.unwrap();

    apply(session, Some("main".into()), Some(false)).await;
    let stored = store.get_session(&session.id).await.unwrap().unwrap();
    assert_eq!(stored.git_branch.as_deref(), Some("main"));
    assert_eq!(
        stored.name.as_deref(),
        Some("renamed elsewhere"),
        "not reverted"
    );

    // Deleted meanwhile: the persist does not bring the row back.
    store.delete_session(&session.id).await.unwrap();
    apply(session, Some("side".into()), Some(true)).await;
    assert_eq!(store.get_session(&session.id).await.unwrap(), None);
    assert_eq!(session.meta().git_branch.as_deref(), Some("side"));
}
