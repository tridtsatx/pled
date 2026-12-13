use std::path::Path;

use pled_harness_types::{SessionId, TaskId};

use super::*;

#[test]
fn controllers_are_matched_exactly_not_by_substring() {
    let list = "cpuset cpu io memory hugetlb pids rdma misc dmem";
    assert!(controller_enabled(list, "memory"));
    assert!(!controller_enabled(list, "mem"));
    // `memory_recursive` must not be taken for `memory`: enabling the wrong
    // controller would silently give the scope no limit at all.
    assert!(!controller_enabled("memory_recursive", "memory"));
    assert!(!controller_enabled("", "memory"));
    assert!(!controller_enabled("  \n ", "memory"));
}

#[test]
fn a_group_name_cannot_escape_its_scope() {
    let scope = Path::new("/sys/fs/cgroup/user.slice/pled-exec-1");
    for hostile in ["../../etc", "/etc/passwd", "..", "a/b", ".hidden", ""] {
        let name = group_name(&SessionId::new(hostile));
        let joined = scope.join(&name);
        assert_eq!(
            joined.parent(),
            Some(scope),
            "{hostile:?} produced a name that leaves the scope"
        );
        assert!(!name.contains('/'), "{hostile:?} -> {name}");
        assert!(!name.starts_with('.'), "{hostile:?} -> {name}");
    }
}

#[test]
fn a_task_leaf_is_named_for_its_task_and_cannot_escape() {
    let id = TaskId::generate();
    assert_eq!(task_group_name(&id), format!("t-{}", id.as_str()));
    let session = Path::new("/sys/fs/cgroup/pled-exec-1/s-x");
    for hostile in ["../../etc", "/etc", "..", "a/b", ".hidden", ""] {
        let name = task_group_name(&TaskId::new(hostile));
        assert_eq!(session.join(&name).parent(), Some(session), "{hostile:?}");
        assert!(name.starts_with("t-"), "{hostile:?} -> {name}");
    }
}

#[test]
fn a_generated_session_id_keeps_its_shape() {
    let id = SessionId::generate();
    let name = group_name(&id);
    assert_eq!(name, format!("s-{}", id.as_str()));
    assert!(!name.contains('/'));
}

#[test]
fn two_ids_that_escape_alike_still_get_different_groups() {
    // Both escape to the same sanitised stem, so the tail has to separate them
    // or one session would inherit another's group — and its limit.
    let first = group_name(&SessionId::new("a/b"));
    let second = group_name(&SessionId::new("a:b"));
    assert_ne!(first, second);
    assert!(first.len() <= 57, "{}", first.len());
    assert!(second.len() <= 57, "{}", second.len());
}

#[test]
fn a_granted_raise_cannot_push_past_the_scope_ceiling() {
    const SCOPE_MAX: u64 = 80 * 1024 * 1024 * 1024;
    // One session asking for more may not spend what the others are holding.
    assert_eq!(
        clamp_to_scope(90 * 1024 * 1024 * 1024, SCOPE_MAX),
        SCOPE_MAX
    );
    assert_eq!(clamp_to_scope(1, SCOPE_MAX), 1);
    assert_eq!(
        clamp_to_scope(60 * 1024 * 1024 * 1024, SCOPE_MAX),
        60 * 1024 * 1024 * 1024
    );
}

const GIB: u64 = 1024 * 1024 * 1024;

fn ceiling() -> MemoryCeiling {
    MemoryCeiling {
        bytes: GIB,
        hard_max_bytes: 8 * GIB,
        kind: LimitKind::Cgroup,
        live_sessions: 1,
        percent: 80,
        split_sessions: true,
        machine_ram_bytes: 8 * GIB,
    }
}

/// A plain directory stands in for the cgroup filesystem; where cgroupfs
/// would remove a group holding control files, the test does it by hand.
#[test]
fn a_session_reopened_after_close_is_capped_again() {
    let tmp = tempfile::tempdir().unwrap();
    let cgroup = CgroupV2 {
        scope: tmp.path().to_path_buf(),
        scope_max: 8 * GIB,
        per_session: true,
        written: std::sync::Mutex::new(std::collections::HashMap::new()),
    };
    let session = SessionId::new("pled-reopen");
    let dir = tmp.path().join(group_name(&session));

    let first = cgroup
        .apply_at_spawn(&session, &TaskId::generate(), &ceiling())
        .expect("the first spawn is capped");
    let leaf = first.task_group().expect("a task leaf").to_path_buf();
    assert_eq!(leaf.parent(), Some(dir.as_path()));
    assert!(leaf.is_dir());
    std::fs::remove_dir(&leaf).unwrap();

    cgroup.session_closed(&session);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // The same id again (core reopens sessions by id): its group is made anew
    // rather than assumed from before the close.
    let again = cgroup
        .apply_at_spawn(&session, &TaskId::generate(), &ceiling())
        .expect("a reopened session is capped again");
    assert!(again.task_group().is_some_and(Path::is_dir));
    assert_eq!(
        std::fs::read_to_string(dir.join("memory.max")).unwrap(),
        GIB.to_string()
    );
}
