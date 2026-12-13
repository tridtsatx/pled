//! Exercise the shipped entry point, not a test-process replacement of the worker.

#[path = "../../pled-harness-shell/tests/corpus/support.rs"]
mod support;

use std::path::Path;

#[test]
fn corpus_shell_worker() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pled-harness-shell/tests/corpus"
    ));
    let exe = Path::new(env!("CARGO_BIN_EXE_pled"));
    support::check(root, true, false, |case, cwd, out| {
        let mut command = support::command(exe, cwd);
        command.args(["shell-worker", "-c", &case.script]);
        support::run_process(command, out, true)
    });
}

#[test]
fn shell_worker_preserves_environment_and_cwd_without_app_startup() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let config = home.path().join("config.toml");
    std::fs::write(&config, "not valid TOML = [").expect("broken config");
    let out = tempfile::NamedTempFile::new().expect("stdout");
    let mut command = support::command(Path::new(env!("CARGO_BIN_EXE_pled")), cwd.path());
    command
        .env("PLED_HOME", home.path())
        .env("PLED_WORKER_SENTINEL", "inherited")
        .env("SHELL", "/no-login-shell")
        .env("DISPLAY", ":unreachable")
        .env("WAYLAND_DISPLAY", "unreachable")
        .args([
            "shell-worker",
            "-c",
            "before=$PWD; cd \"$HOME\" || exit 90; \
             [ \"$PWD\" = \"$before\" ] || exit 91; \
             [ \"$PLED_WORKER_SENTINEL\" = inherited ] || exit 92; \
             [ -z \"${PLED_LOGIN_ENV+x}\" ] || exit 93; \
             printf 'worker-only\\n'; exit 23",
        ]);
    let run = support::run_process(command, out.path(), true).expect("worker");
    assert_eq!(run.code, 23);
    assert_eq!(run.stdout, "worker-only\n");
    assert_eq!(
        std::fs::read_to_string(config).expect("config unchanged"),
        "not valid TOML = ["
    );
    assert_eq!(std::fs::read_dir(home.path()).expect("home").count(), 1);
}
