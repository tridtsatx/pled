use std::process::Command;

use super::*;

/// Run the hook on `message` the way git does: `sh -c '<command> "$@"' <command> <file>`.
fn rewrite(message: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("COMMIT_EDITMSG");
    std::fs::write(&file, message).unwrap();
    let script = format!("{HOOK_COMMAND} \"$@\"");
    let status = Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg(HOOK_COMMAND)
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success(), "the hook never fails");
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "no temp file left behind: {left:?}");
    std::fs::read_to_string(&file).unwrap()
}

#[test]
fn removes_trailers_in_any_letter_case_and_the_blank_lines_they_leave() {
    let message = "feat: x\n\nbody line\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nco-authored-by: Other <o@example.com>\nCO-AUTHORED-BY: Third <t@example.com>\n";
    assert_eq!(rewrite(message), "feat: x\n\nbody line\n");
}

#[test]
fn keeps_every_other_line_including_other_trailers() {
    let message =
        "fix: y\n\nSigned-off-by: A <a@x>\nCo-Authored-By: B <b@x>\nReviewed-by: C <c@x>\n";
    assert_eq!(
        rewrite(message),
        "fix: y\n\nSigned-off-by: A <a@x>\nReviewed-by: C <c@x>\n"
    );
}

#[test]
fn a_trailer_mid_message_leaves_the_text_after_it() {
    let message = "subject\n\nCo-Authored-By: B <b@x>\n\nmore text\n";
    assert_eq!(rewrite(message), "subject\n\n\nmore text\n");
}

#[test]
fn only_a_line_that_starts_with_the_trailer_counts() {
    let message =
        "subject\n\nthanks to Co-Authored-By: B for the idea\n  Co-Authored-By: indented\n";
    assert_eq!(rewrite(message), message);
}

#[test]
fn a_message_without_a_trailer_is_not_touched() {
    for message in ["subject\n", "subject\n\nbody\n\n\n", "no final newline", ""] {
        assert_eq!(rewrite(message), message);
    }
}

#[test]
fn editor_comments_after_the_trailer_survive() {
    let message = "subject\n\nCo-Authored-By: B <b@x>\n\n# Please enter the commit message\n";
    assert_eq!(
        rewrite(message),
        "subject\n\n\n# Please enter the commit message\n"
    );
}

#[test]
fn a_missing_message_file_still_succeeds() {
    let script = format!("{HOOK_COMMAND} \"$@\"");
    let status = Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg(HOOK_COMMAND)
        .arg("/nonexistent/dir/COMMIT_EDITMSG")
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn parses_the_git_version() {
    assert_eq!(parse_git_version("git version 2.56.1\n"), Some((2, 56)));
    assert_eq!(
        parse_git_version("git version 2.39.5 (Apple Git-154)\n"),
        Some((2, 39))
    );
    assert_eq!(
        parse_git_version("git version 2.54.0.windows.1"),
        Some((2, 54))
    );
    assert_eq!(parse_git_version("something else"), None);
    assert_eq!(parse_git_version(""), None);
    assert!((2, 54) >= MIN_GIT && (2, 53) < MIN_GIT && (3, 0) >= MIN_GIT);
}

fn value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn env_without_prior_config_starts_at_zero() {
    let mut env = Vec::new();
    append_hook(&mut env, None);
    assert_eq!(value(&env, "GIT_CONFIG_COUNT"), Some("2"));
    assert_eq!(
        value(&env, "GIT_CONFIG_KEY_0"),
        Some("hook.pled-strip-co-authored-by.command")
    );
    assert_eq!(value(&env, "GIT_CONFIG_VALUE_0"), Some(HOOK_COMMAND));
    assert_eq!(
        value(&env, "GIT_CONFIG_KEY_1"),
        Some("hook.pled-strip-co-authored-by.event")
    );
    assert_eq!(value(&env, "GIT_CONFIG_VALUE_1"), Some("commit-msg"));
}

#[test]
fn inherited_entries_are_kept_and_ours_come_after_them() {
    let mut env = vec![("OTHER".to_string(), "1".to_string())];
    append_hook(&mut env, Some("3"));
    assert_eq!(value(&env, "GIT_CONFIG_COUNT"), Some("5"));
    assert_eq!(value(&env, "GIT_CONFIG_KEY_2"), None);
    assert_eq!(
        value(&env, "GIT_CONFIG_KEY_3"),
        Some("hook.pled-strip-co-authored-by.command")
    );
    assert_eq!(value(&env, "GIT_CONFIG_VALUE_4"), Some("commit-msg"));
    assert_eq!(value(&env, "OTHER"), Some("1"));
}

#[test]
fn the_tasks_own_count_wins_over_the_inherited_one() {
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), "1".to_string())];
    append_hook(&mut env, Some("7"));
    assert_eq!(value(&env, "GIT_CONFIG_COUNT"), Some("3"));
    assert!(value(&env, "GIT_CONFIG_KEY_1").is_some());
    assert_eq!(value(&env, "GIT_CONFIG_KEY_7"), None);
}

#[test]
fn a_malformed_count_is_left_alone() {
    for bad in ["", "x", "-1", "99999999999999999999999"] {
        let mut env = Vec::new();
        append_hook(&mut env, Some(bad));
        assert!(env.is_empty(), "{bad:?}");
    }
}
