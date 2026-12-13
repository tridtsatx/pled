use super::*;
use crate::transcript::tools::ansi::strip_ansi;
use crate::transcript::tools::parsers::GitPathStatus;

#[test]
fn parses_git_status_long_and_short_with_ansi_and_truncation() {
    let raw = "\
\x1b[1mOn branch dev\x1b[0m
Your branch is ahead of 'origin/dev' by 2 commits.
  (use \"git push\" to publish your local commits)

Changes to be committed:
  (use \"git restore --staged <file>...\" to unstage)
\t\x1b[32mmodified:   crates/pled-harness-render/src/palettes.rs\x1b[0m
\t\x1b[32mnew file:   crates/pled-harness-tui/src/model_picker.rs\x1b[0m

Changes not staged for commit:
\t\x1b[31mmodified:   crates/pled-harness-tui/src/composer.rs\x1b[0m

Untracked files:
\t\x1b[31mcrates/pled-harness-tui/src/model_picker_tests.rs\x1b[0m
";

    let view = parse_git_status(&strip_ansi(raw)).expect("parses git status");
    assert_eq!(view.branch, "dev");
    assert_eq!(view.upstream.as_deref(), Some("origin/dev"));
    assert_eq!(view.ahead, 2);
    assert_eq!(view.behind, 0);
    assert_eq!(view.staged.len(), 2);
    assert_eq!(view.staged[0].status, GitPathStatus::Modified);
    assert_eq!(view.staged[1].status, GitPathStatus::Added);
    assert_eq!(view.unstaged.len(), 1);
    assert_eq!(view.untracked.len(), 1);

    let short = "\
## feat/gui...origin/feat/gui [ahead 1, behind 3]
 M crates/pled-harness-gui/src/lib.rs
A  crates/pled-harness-gui/src/transcript/tools/mod.rs
?? scratch.txt
...[120 characters truncated ...]";
    let short_view = parse_git_status(short).expect("parses short status");
    assert_eq!(short_view.branch, "feat/gui");
    assert_eq!(short_view.upstream.as_deref(), Some("origin/feat/gui"));
    assert_eq!(short_view.ahead, 1);
    assert_eq!(short_view.behind, 3);
    assert_eq!(short_view.staged.len(), 1);
    assert_eq!(short_view.unstaged.len(), 1);
    assert_eq!(short_view.untracked.len(), 1);
    assert!(short_view.truncated);
}

#[test]
fn parses_git_log_oneline_and_default_formats() {
    let oneline = "\
\x1b[33m8e41c2a\x1b[0m (\x1b[36mHEAD -> dev\x1b[0m, \x1b[31morigin/dev\x1b[0m) feat(tui): graphite palette
\x1b[33m979a998\x1b[0m chore: sync workspace
";
    let view_one = parse_git_log(&strip_ansi(oneline)).expect("parses oneline");
    assert_eq!(view_one.commits.len(), 2);
    assert_eq!(view_one.commits[0].hash, "8e41c2a");
    assert_eq!(view_one.commits[0].refs, vec!["HEAD -> dev", "origin/dev"]);
    assert_eq!(view_one.commits[0].subject, "feat(tui): graphite palette");

    let default_log = "\
commit 8e41c2a9b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6 (HEAD -> dev)
Author: Ada Lovelace <ada@example.com>
Date:   Mon Dec 7 12:44:00 2026 +0000

    feat(tui): graphite palette and model picker

commit 979a998000000000000000000000000000000000
Author: Grace Hopper <grace@example.com>";
    let view_def = parse_git_log(default_log).expect("parses default log + truncated tail");
    assert_eq!(view_def.commits.len(), 2);
    assert!(view_def.truncated);
    assert_eq!(view_def.commits[0].hash, "8e41c2a");
    assert_eq!(view_def.commits[0].author.as_deref(), Some("Ada Lovelace"));
    assert_eq!(
        view_def.commits[0].date.as_deref(),
        Some("Mon Dec 7 12:44:00 2026 +0000")
    );
    assert_eq!(
        view_def.commits[0].subject,
        "feat(tui): graphite palette and model picker"
    );
    assert_eq!(view_def.commits[1].hash, "979a998");
    assert_eq!(view_def.commits[1].author.as_deref(), Some("Grace Hopper"));
}

#[test]
fn parses_git_diff_multi_file_and_rejects_stat_only() {
    let diff = "\
\x1b[1mdiff --git a/crates/a.rs b/crates/a.rs\x1b[0m
index 111..222 100644
--- a/crates/a.rs
+++ b/crates/a.rs
@@ -1,3 +1,3 @@
 fn one() {
-    let x = 1;
+    let x = 2;
 }
diff --git a/assets/logo.png b/assets/logo.png
new file mode 100644
Binary files /dev/null and b/assets/logo.png differ
";

    let view = parse_git_diff(&strip_ansi(diff)).expect("parses git diff");
    assert_eq!(view.files.len(), 2);
    assert_eq!(view.files[0].path, "crates/a.rs");
    assert!(!view.files[0].is_binary);
    assert!(view.files[1].is_new);
    assert!(view.files[1].is_binary);

    let stat_only = " crates/a.rs | 2 +-\n 1 file changed, 1 insertion(+), 1 deletion(-)\n";
    assert!(parse_git_diff(stat_only).is_none());
}
