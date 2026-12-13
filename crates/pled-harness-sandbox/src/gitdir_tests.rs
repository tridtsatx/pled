use super::*;

struct Repo {
    _guard: tempfile::TempDir,
    main: PathBuf,
    wt: PathBuf,
}

/// A main repository `main` with a linked worktree `wt`, links written the way git does.
fn linked() -> Repo {
    let guard = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(guard.path()).unwrap();
    let main = base.join("main");
    let wt = base.join("wt");
    let private = main.join(".git/worktrees/wt");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        private.join("gitdir"),
        format!("{}\n", wt.join(".git").display()),
    )
    .unwrap();
    std::fs::write(private.join("commondir"), "../..\n").unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", private.display())).unwrap();
    Repo {
        _guard: guard,
        main,
        wt,
    }
}

#[test]
fn a_plain_repository_protects_config_hooks_and_worktree_config() {
    let guard = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(guard.path()).unwrap();
    std::fs::create_dir(root.join(".git")).unwrap();
    let layout = git_layout(&root);
    let git = root.join(".git");
    assert_eq!(
        layout.protected,
        [
            git.join("config"),
            git.join("config.worktree"),
            git.join("hooks")
        ]
    );
    assert!(layout.writable.is_empty() && layout.warning.is_none());
}

#[test]
fn a_project_without_git_still_protects_the_paths_git_init_will_create() {
    let guard = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(guard.path()).unwrap();
    assert_eq!(git_layout(&root).protected.len(), 3);
}

#[test]
fn a_verified_linked_worktree_may_write_the_common_dir_but_not_its_config_or_hooks() {
    let repo = linked();
    let layout = git_layout(&repo.wt);
    assert!(layout.warning.is_none(), "{:?}", layout.warning);
    let common = repo.main.join(".git");
    assert_eq!(layout.writable, std::slice::from_ref(&common));
    for protected in [
        common.join("config"),
        common.join("hooks"),
        common.join("worktrees/wt/config.worktree"),
        repo.wt.join(".git"),
    ] {
        assert!(
            layout.protected.contains(&protected),
            "{}",
            protected.display()
        );
    }
}

#[test]
fn a_relative_gitdir_line_is_resolved_against_the_project() {
    let repo = linked();
    std::fs::write(repo.wt.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
    assert_eq!(git_layout(&repo.wt).writable, [repo.main.join(".git")]);
}

#[test]
fn a_backlink_to_another_project_grants_nothing() {
    let repo = linked();
    let other = repo.main.parent().unwrap().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::copy(repo.wt.join(".git"), other.join(".git")).unwrap();
    let layout = git_layout(&other);
    assert!(layout.writable.is_empty());
    assert!(matches!(
        layout.warning,
        Some(ResolveWarning::WorktreeUnverified { .. })
    ));
    assert_eq!(layout.protected, [other.join(".git")]);
}

#[test]
fn a_gitdir_that_is_not_under_worktrees_or_has_no_backlink_grants_nothing() {
    let repo = linked();
    let elsewhere = repo.main.parent().unwrap().join("loose");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(
        repo.wt.join(".git"),
        format!("gitdir: {}\n", elsewhere.display()),
    )
    .unwrap();
    assert!(git_layout(&repo.wt).writable.is_empty());

    std::fs::write(
        repo.wt.join(".git"),
        format!(
            "gitdir: {}\n",
            repo.main.join(".git/worktrees/wt").display()
        ),
    )
    .unwrap();
    std::fs::remove_file(repo.main.join(".git/worktrees/wt/gitdir")).unwrap();
    let layout = git_layout(&repo.wt);
    assert!(layout.writable.is_empty());
    assert!(layout.warning.is_some());
}

#[test]
fn garbage_in_the_git_file_is_a_warning_not_a_panic() {
    let repo = linked();
    for text in ["", "no colon here", "gitdir:", "gitdir: /does/not/exist"] {
        std::fs::write(repo.wt.join(".git"), text).unwrap();
        let layout = git_layout(&repo.wt);
        assert!(layout.writable.is_empty(), "{text:?}");
        assert!(layout.warning.is_some(), "{text:?}");
    }
}
