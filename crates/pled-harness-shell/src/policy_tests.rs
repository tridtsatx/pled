// Judged as lines, never run: a wrong verdict here must not delete anything.

use super::*;

fn ceiling(level: RiskLevel, home: &Path) -> Ceiling {
    Ceiling {
        level,
        home: home.to_path_buf(),
    }
}

fn line(words: &[&str]) -> String {
    words
        .iter()
        .map(|w| shell_word(w))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn an_expanded_target_is_judged_by_its_value() {
    let home = tempfile::tempdir().unwrap();
    let cwd = home.path().join("project");
    let low = ceiling(RiskLevel::Low, home.path());

    let home_text = home.path().to_string_lossy().into_owned();
    let denial = low
        .judge(&line(&["rm", "-rf", &home_text]), &cwd)
        .unwrap_err();
    assert!(denial.reason.contains(&home_text), "{}", denial.reason);

    let build = cwd.join("build").to_string_lossy().into_owned();
    assert_eq!(low.judge(&line(&["rm", "-rf", &build]), &cwd), Ok(()));
    // Words are words: a command line as an argument is not run.
    assert_eq!(low.judge(&line(&["echo", "rm -rf /"]), &cwd), Ok(()));
}

#[test]
fn the_ceiling_is_the_highest_level_that_runs() {
    let home = tempfile::tempdir().unwrap();
    let cwd = home.path().join("project");
    let home_text = home.path().to_string_lossy().into_owned();
    let wipe_home = line(&["rm", "-rf", &home_text]);

    assert!(
        ceiling(RiskLevel::Confirm, home.path())
            .judge(&wipe_home, &cwd)
            .is_err()
    );
    assert_eq!(
        ceiling(RiskLevel::Catastrophic, home.path()).judge(&wipe_home, &cwd),
        Ok(())
    );
}

#[test]
fn words_are_bare_unless_the_shell_would_read_them_differently() {
    assert_eq!(shell_word("rm"), "rm");
    assert_eq!(shell_word("-rf"), "-rf");
    assert_eq!(shell_word("a b"), "'a b'");
    assert_eq!(shell_word("~"), "'~'");
    assert_eq!(shell_word("$HOME"), "'$HOME'");
    assert_eq!(shell_word(""), "''");
}

#[test]
fn without_a_ceiling_everything_is_allowed() {
    assert!(RiskPolicy::default().0.is_none());
}
