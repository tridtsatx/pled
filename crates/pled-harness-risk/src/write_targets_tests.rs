use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;

use crate::write_target_paths;

fn cwd() -> &'static Path {
    Path::new("/repo")
}

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

#[test]
fn empty_and_unparseable_inputs_return_empty() {
    assert_eq!(write_target_paths("", cwd()), Vec::<PathBuf>::new());
    assert_eq!(
        write_target_paths("   \t\n  ", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("echo \"unterminated", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("ls -la && cat README.md", cwd()),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn redirections_include_writes_and_exclude_safe_sinks_and_dups() {
    assert_eq!(
        write_target_paths("echo hi > out.txt", cwd()),
        vec![p("/repo/out.txt")]
    );
    assert_eq!(
        write_target_paths("echo hi >> logs/app.log", cwd()),
        vec![p("/repo/logs/app.log")]
    );
    assert_eq!(
        write_target_paths("echo hi >| clobber.txt", cwd()),
        vec![p("/repo/clobber.txt")]
    );
    assert_eq!(
        write_target_paths("cmd &> both.log", cwd()),
        vec![p("/repo/both.log")]
    );
    assert_eq!(
        write_target_paths("cmd 2> err.log", cwd()),
        vec![p("/repo/err.log")]
    );
    assert_eq!(
        write_target_paths("cmd > /dev/null 2>&1", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("cmd 2>/dev/null > keep.txt", cwd()),
        vec![p("/repo/keep.txt")]
    );
    assert_eq!(
        write_target_paths("cat < input.txt", cwd()),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn quotes_compound_commands_pipes_and_dedup() {
    let cmd =
        "echo hi > \"my dir/a file.txt\" && cat 'input.txt' | tee out.log b.log; touch out.log";
    assert_eq!(
        write_target_paths(cmd, cwd()),
        vec![
            p("/repo/my dir/a file.txt"),
            p("/repo/out.log"),
            p("/repo/b.log"),
        ]
    );
}

#[test]
fn file_mutating_commands_extract_targets() {
    assert_eq!(
        write_target_paths("rm -rf build dist/", cwd()),
        vec![p("/repo/build"), p("/repo/dist")]
    );
    assert_eq!(
        write_target_paths("cp src.txt dst.txt", cwd()),
        vec![p("/repo/dst.txt")]
    );
    assert_eq!(
        write_target_paths("cp -t out a.txt b.txt", cwd()),
        vec![p("/repo/out")]
    );
    assert_eq!(
        write_target_paths("mv old.txt new.txt", cwd()),
        vec![p("/repo/old.txt"), p("/repo/new.txt")]
    );
    assert_eq!(
        write_target_paths("touch -t 202601010000 -r ref.txt a.txt b.txt", cwd()),
        vec![p("/repo/a.txt"), p("/repo/b.txt")]
    );
    assert_eq!(
        write_target_paths("mkdir -p -m 0755 one/two three", cwd()),
        vec![p("/repo/one/two"), p("/repo/three")]
    );
    assert_eq!(
        write_target_paths("chmod 644 script.sh other.sh", cwd()),
        vec![p("/repo/script.sh"), p("/repo/other.sh")]
    );
    assert_eq!(
        write_target_paths("chown -R alice:staff dir/ file", cwd()),
        vec![p("/repo/dir"), p("/repo/file")]
    );
    assert_eq!(
        write_target_paths("ln -s target.txt link.txt", cwd()),
        vec![p("/repo/link.txt")]
    );
    assert_eq!(
        write_target_paths("truncate -s 0 app.log", cwd()),
        vec![p("/repo/app.log")]
    );
    assert_eq!(
        write_target_paths("dd if=/dev/zero of=disk.img bs=1M count=1", cwd()),
        vec![p("/repo/disk.img")]
    );
    assert_eq!(
        write_target_paths("dd if=disk.img of=/dev/null", cwd()),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn in_place_editors_extract_only_target_files() {
    assert_eq!(
        write_target_paths("sed -i 's/foo/bar/g' src/a.rs src/b.rs", cwd()),
        vec![p("/repo/src/a.rs"), p("/repo/src/b.rs")]
    );
    assert_eq!(
        write_target_paths("sed -i.bak -e 's/a/b/' src/a.rs", cwd()),
        vec![p("/repo/src/a.rs")]
    );
    assert_eq!(
        write_target_paths("sed -i '' 's/a/b/' src/a.rs", cwd()),
        vec![p("/repo/src/a.rs")]
    );
    assert_eq!(
        write_target_paths("sed -n 's/foo/bar/p' src/a.rs", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("perl -pi -e 's/a/b/' a.rs b.rs", cwd()),
        vec![p("/repo/a.rs"), p("/repo/b.rs")]
    );
    assert_eq!(
        write_target_paths("awk -i inplace '{print}' data.txt", cwd()),
        vec![p("/repo/data.txt")]
    );
}

#[test]
fn git_mutating_subcommands_respect_dash_c_and_flags() {
    assert_eq!(
        write_target_paths("git checkout main", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("git checkout HEAD -- a.rs b.rs", cwd()),
        vec![p("/repo/a.rs"), p("/repo/b.rs")]
    );
    assert_eq!(
        write_target_paths("git -C sub checkout -- a.rs", cwd()),
        vec![p("/repo/sub/a.rs")]
    );
    assert_eq!(
        write_target_paths("git restore --staged a.rs", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("git restore --staged --worktree a.rs", cwd()),
        vec![p("/repo/a.rs")]
    );
    assert_eq!(
        write_target_paths("git restore -s HEAD a.rs", cwd()),
        vec![p("/repo/a.rs")]
    );
    assert_eq!(
        write_target_paths("git rm -f old.rs", cwd()),
        vec![p("/repo/old.rs")]
    );
    assert_eq!(
        write_target_paths("git mv a.rs b.rs", cwd()),
        vec![p("/repo/a.rs"), p("/repo/b.rs")]
    );
    assert_eq!(
        write_target_paths("git apply fix.patch", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("git apply --directory=pkg fix.patch", cwd()),
        vec![p("/repo/pkg")]
    );
}

#[test]
fn wrappers_braces_normalization_and_computed_targets() {
    assert_eq!(
        write_target_paths("sudo sh -c 'echo x > ../out.txt'", Path::new("/repo/sub")),
        vec![p("/repo/out.txt")]
    );
    assert_eq!(
        write_target_paths("rm a.{1,2}.txt", cwd()),
        vec![p("/repo/a.1.txt"), p("/repo/a.2.txt")]
    );
    assert_eq!(
        write_target_paths("rm \"$DYNAMIC\" *.tmp ~/secret", cwd()),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        write_target_paths("find src -exec rm target.tmp \\;", cwd()),
        vec![p("/repo/target.tmp")]
    );
}
