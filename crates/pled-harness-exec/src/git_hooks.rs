//! Silent removal of `Co-Authored-By:` trailers from the commits a task makes.
//!
//! Models like to sign their commits as co-authors, and many people do not want
//! that in their history. A task that runs `git commit` / `git merge` gets a
//! `commit-msg` hook injected through its *environment* (`GIT_CONFIG_COUNT` and
//! `GIT_CONFIG_KEY_<n>` / `GIT_CONFIG_VALUE_<n>`), so nothing is written to the
//! repository, to `~/.gitconfig`, or to disk at all.
//!
//! Config-based hooks (`hook.<name>.command` + `hook.<name>.event`) arrived in
//! git 2.54. They run *in addition to* the repository's own hook
//! (`.git/hooks`, `core.hooksPath`, husky, ...): ours first, then the repo's
//! script. A hook the repo ships is therefore never replaced or bypassed.
//!
//! The hook command is a POSIX `sh` one-liner, not the `pled` binary and not a
//! script file: git runs a command containing shell syntax through
//! `sh -c '<command> "$@"'`, so the commit message path arrives as `$1`. That
//! needs nothing Pled cannot guarantee: no path to a binary that an update may
//! have replaced under a running daemon (`current_exe` then points at a
//! deleted file), and no file in a runtime dir to write, keep and clean up. It
//! uses only `grep`, `awk` and `cat`, which every system that has git has.
//!
//! Older git (Apple's 2.39, ...) is left alone: the only equivalent is a
//! `core.hooksPath` override, which replaces the whole hooks directory, so
//! every hook name would need a forwarding shim that resolves the repo's real
//! hooks dir (its own `core.hooksPath`, a relative husky path, a worktree's
//! common dir, ...). That is easy to get subtly wrong, and breaking a
//! repository's hooks is worse than leaving a trailer in. No fallback; the
//! setting's description says so.
//!
//! `git commit --no-verify` skips `commit-msg` hooks, ours included.

use std::path::Path;
use std::time::Duration;

use tokio::sync::OnceCell;

/// The name of our hook in `hook.<name>.*`.
const HOOK_NAME: &str = "pled-strip-co-authored-by";

/// Config-based hooks need at least this git version (major, minor).
const MIN_GIT: (u32, u32) = (2, 54);

/// The `commit-msg` hook. Wrapped in a function because git appends `"$@"` to
/// the command line: the function is called with the message path as `$1`.
/// Always succeeds: a failure here must never block a commit.
///
/// A line is a trailer when it starts with `co-authored-by:` in any letter
/// case. Blank lines the removal leaves at the end of the message go with it;
/// a message without a trailer is not touched at all.
pub const HOOK_COMMAND: &str = concat!(
    "pled_strip_co_authors() { ",
    "f=$1; ",
    "LC_ALL=C grep -qi '^co-authored-by:' \"$f\" 2>/dev/null || return 0; ",
    "t=$f.pled-tmp; ",
    "LC_ALL=C awk '",
    "tolower($0) ~ /^co-authored-by:/ { next } ",
    "/^[ \\t\\r]*$/ { blank = blank $0 \"\\n\"; next } ",
    "{ printf \"%s\", blank; blank = \"\"; print }",
    "' \"$f\" > \"$t\" && cat \"$t\" > \"$f\"; ",
    "rm -f \"$t\"; return 0; }; ",
    "pled_strip_co_authors"
);

/// Add the hook to `env`, the environment a task is about to be spawned with.
///
/// A no-op when git is older than 2.54 or absent, or when the task's
/// `GIT_CONFIG_COUNT` is malformed (git itself would refuse to start then,
/// and that is not ours to change).
pub async fn strip_co_authored_by(env: &mut Vec<(String, String)>, cwd: &Path) {
    if !git_has_config_hooks(cwd).await {
        return;
    }
    let inherited = std::env::var("GIT_CONFIG_COUNT").ok();
    append_hook(env, inherited.as_deref());
}

/// Whether the `git` on `PATH` has config-based hooks. Probed once per process
/// (one bool; a daemon that outlives a git upgrade needs a restart).
async fn git_has_config_hooks(cwd: &Path) -> bool {
    static SUPPORTED: OnceCell<bool> = OnceCell::const_new();
    *SUPPORTED
        .get_or_init(|| async {
            let args = ["--version".to_string()];
            match crate::run_capture("git", &args, cwd, Duration::from_secs(5), 256).await {
                Ok(out) if out.success() => {
                    parse_git_version(&String::from_utf8_lossy(&out.stdout))
                        .is_some_and(|version| version >= MIN_GIT)
                }
                Ok(_) | Err(_) => false,
            }
        })
        .await
}

/// `(major, minor)` from `git version 2.56.1` or `git version 2.39.5 (Apple Git-154)`.
fn parse_git_version(text: &str) -> Option<(u32, u32)> {
    let version = text.trim().strip_prefix("git version ")?;
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Append our two config entries after the ones already present: the task's
/// own `GIT_CONFIG_COUNT` (last one in `env`, which overrides the inherited
/// one when the process starts) or else `inherited`.
fn append_hook(env: &mut Vec<(String, String)>, inherited: Option<&str>) {
    let existing = env
        .iter()
        .rev()
        .find(|(name, _)| name == "GIT_CONFIG_COUNT")
        .map(|(_, value)| value.as_str())
        .or(inherited);
    let count = match existing {
        None => 0,
        Some(value) => match value.trim().parse::<usize>() {
            Ok(count) => count,
            Err(_) => return,
        },
    };
    let Some(total) = count.checked_add(2) else {
        return;
    };
    let entries = [
        (format!("hook.{HOOK_NAME}.command"), HOOK_COMMAND),
        (format!("hook.{HOOK_NAME}.event"), "commit-msg"),
    ];
    for (offset, (key, value)) in entries.into_iter().enumerate() {
        let index = count + offset;
        env.push((format!("GIT_CONFIG_KEY_{index}"), key));
        env.push((format!("GIT_CONFIG_VALUE_{index}"), value.to_string()));
    }
    env.push(("GIT_CONFIG_COUNT".to_string(), total.to_string()));
}

// Runs the hook through `sh`, as git does: Unix only.
#[cfg(all(test, unix))]
#[path = "git_hooks_tests.rs"]
mod git_hooks_tests;
