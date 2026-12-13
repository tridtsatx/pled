use std::path::{Path, PathBuf};

use super::{ExecKind, FindExec, command_for, groups, split_find_exec};

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

#[test]
fn the_exec_action_becomes_print0() {
    let got = split_find_exec(&words(&[
        ".", "-name", "*.rs", "-exec", "wc", "-l", "{}", ";",
    ]));
    assert_eq!(
        got,
        Ok(Some(FindExec {
            find_args: words(&[".", "-name", "*.rs", "-print0"]),
            kind: ExecKind::Exec,
            command: words(&["wc", "-l", "{}"]),
            batch: false,
        }))
    );
    let got = split_find_exec(&words(&[
        ".", "-path", "./x", "-prune", "-o", "-type", "f", "-execdir", "f", "{}", "+",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(got.kind, ExecKind::ExecDir);
    assert!(got.batch);
    assert_eq!(
        got.find_args,
        words(&[".", "-path", "./x", "-prune", "-o", "-type", "f", "-print0"])
    );
    assert_eq!(split_find_exec(&words(&[".", "-name", "x"])), Ok(None));
}

#[test]
fn exec_forms_that_need_the_status_mid_walk_are_refused() {
    for args in [
        &[".", "-exec", "test", "-s", "{}", ";", "-print"][..],
        &[".", "-print", "-exec", "x", "{}", ";"],
        &[".", "-exec", "x", "{}"],
        &[".", "-exec", ";"],
        &[".", "-exec", "x", "{}", "y", "+"],
        &[".", "-ok", "rm", "{}", "+"],
    ] {
        assert!(split_find_exec(&words(args)).is_err(), "{args:?}");
    }
}

#[test]
fn commands_get_their_paths() {
    let one = command_for(&words(&["mv", "{}", "{}.bak"]), &words(&["a"]), false);
    assert_eq!(one, words(&["mv", "a", "a.bak"]));
    let many = command_for(&words(&["rm", "-f", "{}"]), &words(&["a", "b"]), true);
    assert_eq!(many, words(&["rm", "-f", "a", "b"]));
}

#[test]
fn execdir_runs_group_by_directory() {
    let cwd = Path::new("/w");
    let got = groups(cwd, words(&["./a/x", "./a/y", "./b/z"]), true, true);
    assert_eq!(
        got,
        vec![
            (Some(PathBuf::from("/w/./a")), words(&["./x", "./y"])),
            (Some(PathBuf::from("/w/./b")), words(&["./z"])),
        ]
    );
    let got = groups(cwd, words(&["a", "b"]), false, false);
    assert_eq!(got, vec![(None, words(&["a"])), (None, words(&["b"]))]);
}
