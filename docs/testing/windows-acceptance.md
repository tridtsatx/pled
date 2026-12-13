# Windows acceptance (W01)

Use a clean Windows 11 x64 VM snapshot; repeat on Windows 10 22H2 x64 if available.
Run as a **standard user**, alone in a disposable profile, with NTFS temp space,
Windows PowerShell 5.1 (FullLanguage for automation), Task Scheduler, Rust 1.100
MSVC, VS 2022 Build Tools and Windows SDK. Keep `pgpui` beside `codeapp`.
Record OS build, CPU/AVX2, both revisions, `rustc -Vv`, build host/toolchain,
variant, `pled --version`, SHA256 of each artifact and each test result.

## Candidate and automated pass

Use the release from the same revision. Record **native MSVC** (below) or
**Linux cargo-xwin** (replace `cargo build` with `cargo xwin build`).
Build Setup and the relay without CPU overrides. For `pled` alone set
`PLED_BUILD_VARIANT=v2` and `RUSTFLAGS=-C target-cpu=x86-64-v2`; repeat with
`v3` / `x86-64-v3` on compatible hardware.

```text
cargo build --release --target x86_64-pc-windows-msvc -p pled-harness-installer -p pled-harness-relay
cargo build --release --target x86_64-pc-windows-msvc -p pled-harness
```

Stage `pled.exe`, `pled-installer.exe` (Setup.exe) and `pled-relay.exe` in
`C:\pled\w01\candidate`.
Use a fresh shell for tests. Without `W01_PLED_EXE` the CLI tests use Cargo's binary,
not release evidence. Pre-fetch dependencies before an offline run.

The two opt-in tests temporarily change **real HKCU PATH, URL and uninstall keys
and Start**. No existing Pled registration, shortcut or logon task; no concurrent
installs or PATH edits. Restore the snapshot after interruption. For positive UNC
read/edit set `W01_UNC_SHARE` to an existing writable share **name** on 127.0.0.1;
without one record missing-share coverage only (both UNC spellings).

On the shared VM reserve `C:\pled\slot1` first (`mkdir`; if taken, reserve slot2
and change the last line). Save as `C:\pled\w01\run.bat`, run once via `cmd.exe /c`
from the desktop, not a short-lived SSH job. Use a fresh `run.done` path each run.

```bat
@echo off
cd /d C:\pled\w01\codeapp || goto fail
set CARGO_TARGET_DIR=C:\pled\w01\target
set CARGO_BUILD_JOBS=3
set W01_PLED_EXE=C:\pled\w01\candidate\pled.exe
call :tests > C:\pled\w01\run.log 2>&1 || goto fail
echo PASS > C:\pled\w01\run.done
goto release
:tests
"%W01_PLED_EXE%" --version || exit /b 1
cargo test -p pled-harness-installer --test windows_acceptance || exit /b 1
cargo test -p pled-harness --test windows_acceptance -- --include-ignored --test-threads=1 || exit /b 1
cargo test -p pled-harness-exec --lib job::job_tests:: || exit /b 1
cargo test -p pled-harness-transport --test windows || exit /b 1
exit /b 0
:fail
echo FAIL > C:\pled\w01\run.done
:release
rmdir C:\pled\slot1
```

Require PASS and nonzero passes in all four summaries. Never include ignored
helper processes in the last two commands. Expect v3 selection/v2 fallback,
loopback relay + PowerShell, registration and both removals, verified same-version
swap under a live daemon (not the CLI newer-version gate), console detach and pipe
owner/DACL, mock read/edit/write and brush, Job Object kill-tree and memory cap,
and `claude.cmd` / `agy.cmd`. Check that PATH and Start are back to baseline.

## Interactive pass

Record pass/fail or blocked with reason for each. Use a trusted test feed: put
`pled-harness-<version>-x86_64-windows-v2.exe` and its `.sha256` (hex digest) in
`downloads` under `candidate`. From there run `pled-relay.exe --bind 127.0.0.1:8080 --downloads-dir downloads`.
In the installing shell set `$env:PLED_INSTALL_BASE='http://127.0.0.1:8080'`.

- **Setup.exe:** verify hash first. Unsigned SmartScreen may show *More info → Run anyway*; stop if policy blocks it. Run `./pled-installer.exe` with defaults. No UAC; `%LOCALAPPDATA%\Programs\Pled\pled.exe` matches the feed, a new terminal finds it and Start → Pled Harness opens the GUI.
- **DirectX:** resize, change DPI, minimize/restore, paste and copy Unicode, open and cancel file/folder dialogs. No black frames, clipping or hangs; clipboard and selected paths round-trip. Observe idle for 60 s in Task Manager/WPA: CPU settles, no continuous redraw or periodic wakeup loop.
- **Headless:** with an approved test provider, run `pled run --json "Reply with OK"` in PowerShell. Verify one turn, one JSON event per stdout line, a successful exit and no desktop window.
- **Logon:** `pled service install`; inspect `Pled Harness` in Task Scheduler (current user, least privilege, `serve --detach`). Sign out/in; `pled daemon status` answers before opening a client. `pled service uninstall` removes the task.
- **Remote:** on WSL2 or a test VPS using the approved test relay run `pled remote pair`. With the local daemon stopped, pair the desktop app using `pled --remote`. Close it and run `pled --remote` again. Resume the same session, verify a file read on the host and no local daemon.
- **Real provider:** in a disposable project with approved credentials and no mock variables, ask for a file read and `bash` tool call. Verify actual tool output and final answer, not just a greeting. Do not log secrets.
- **CLM:** remove Setup via Installed apps. In a constrained shell confirm `$ExecutionContext.SessionState.LanguageMode` is `ConstrainedLanguage`, set the feed again and run `irm -UseBasicParsing "$env:PLED_INSTALL_BASE/install.ps1" | iex`. Expect verified v2 without Add-Type/COM errors or elevation. Uninstall, stop the test relay and restore the snapshot.
