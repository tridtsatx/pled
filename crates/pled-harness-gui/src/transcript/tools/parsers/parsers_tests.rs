use super::*;

#[test]
fn detects_supported_commands_through_wrappers_and_flags() {
    assert_eq!(
        detect_command("RUST_BACKTRACE=1 cargo test -p pled-harness-gui"),
        CommandKind::CargoTest
    );
    assert_eq!(
        detect_command("cargo +nightly nextest run --workspace"),
        CommandKind::CargoTest
    );
    assert_eq!(
        detect_command("cd /work/codeapp && cargo clippy -p pled-harness-gui -- -D warnings"),
        CommandKind::CargoDiagnostics
    );
    assert_eq!(
        detect_command("cargo check --all-targets"),
        CommandKind::CargoDiagnostics
    );
    assert_eq!(
        detect_command("cargo build --release"),
        CommandKind::CargoDiagnostics
    );
    assert_eq!(
        detect_command("git -C /work/codeapp status -sb"),
        CommandKind::GitStatus
    );
    assert_eq!(
        detect_command("git --no-pager log --oneline -5"),
        CommandKind::GitLog
    );
    assert_eq!(
        detect_command("git diff HEAD~1 -- crates/pled-harness-gui"),
        CommandKind::GitDiff
    );
    assert_eq!(
        detect_command("uv run pytest tests/rules -q"),
        CommandKind::Pytest
    );
    assert_eq!(detect_command("python3 -m pytest -v"), CommandKind::Pytest);
    assert_eq!(detect_command("pnpm --dir web test"), CommandKind::JsTest);
    assert_eq!(
        detect_command("npx jest src/app.test.ts"),
        CommandKind::JsTest
    );
    assert_eq!(detect_command("docker ps -a"), CommandKind::Plain);
    assert_eq!(detect_command("echo 'cargo test'"), CommandKind::Plain);
}

#[test]
fn parse_command_output_dispatches_and_falls_back_on_unknown() {
    assert!(parse_command_output("docker ps", "CONTAINER ID\n").is_none());

    let parsed = parse_command_output(
        "git log --oneline -1",
        "\x1b[33m8e41c2a\x1b[0m (\x1b[36mHEAD -> feat/gui\x1b[0m) feat: add tool rows",
    )
    .expect("dispatches git log");
    match parsed {
        CommandOutput::GitLog(log) => {
            assert_eq!(log.commits.len(), 1);
            assert_eq!(log.commits[0].hash, "8e41c2a");
            assert_eq!(log.commits[0].subject, "feat: add tool rows");
        }
        other => panic!("unexpected command output: {other:?}"),
    }
}
